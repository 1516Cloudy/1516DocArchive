"use strict";
(() => {
  $("disk").innerHTML = `
    <div class="between disk-head"><div class="row"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M3 15 6 4h12l3 11M3 15h18v5H3zM16 17.5h2"/></svg><div><h3 id="disk-name" class="truncate">启动磁盘</h3><small id="disk-space">正在读取磁盘容量…</small></div></div>
    <div class="row"><button id="disk-pick">选择目录或磁盘</button><button id="disk-root" class="primary">扫描启动磁盘</button><button id="disk-stop" hidden>停止扫描</button></div></div>
    <div id="disk-intro"><svg viewBox="0 0 234 132" aria-hidden="true"><rect width="112" height="132" rx="7" fill="#2877ca"/><rect x="117" width="117" height="70" rx="7" fill="#74b6ed"/><rect x="117" y="75" width="56" height="57" rx="7" fill="#1fa39f"/><rect x="178" y="75" width="56" height="26" rx="6" fill="#dd965c"/><rect x="178" y="106" width="56" height="26" rx="6" fill="#a0c5e8"/></svg>
    <h2>找出最占空间的文件</h2><p>按磁盘占用绘制矩形树图。点击目录逐层深入，或直接查看最大的文件。</p><small>只读取文件信息，索引仅保留在内存中。完整扫描可能需要几分钟。</small></div>
    <div id="disk-view" hidden>
      <div class="between disk-status"><p id="disk-progress" role="status"></p><div class="row"><button class="link" id="disk-retry">重新扫描</button><button class="link" id="disk-clear">清空结果</button></div></div>
      <p class="notice" id="disk-warning" hidden></p>
      <div class="between disk-location"><div class="row" id="disk-trail" aria-label="目录层级"></div><strong id="disk-size"></strong></div>
      <div class="disk-grid">
        <div class="disk-map"><canvas id="disk-map" role="img" aria-label="当前目录占用树图，可通过相邻列表浏览每个项目"></canvas><span id="disk-empty">读取中…</span></div>
        <div class="disk-panel"><div id="disk-tabs" class="row"><button data-mode="children">当前目录</button><button data-mode="files">大文件</button><button data-mode="directories">大目录</button><button data-mode="types">类型</button></div>
        <small id="disk-caption"></small><div id="disk-list"></div><div class="between" id="disk-pages"><button id="disk-prev" class="link">上一页</button><small id="disk-page"></small><button id="disk-next" class="link">下一页</button></div></div>
      </div>
      <div class="between disk-focus"><div><h3 id="disk-focus-name" class="truncate"></h3><small id="disk-path"></small></div><div class="row"><button id="disk-reveal">访达中显示</button><button id="disk-clean">检查清理规则</button></div></div>
      <details id="disk-issues" hidden><summary id="disk-issue-title"></summary><div><p>部分目录可能受系统保护。可在系统设置中自行授予完全磁盘访问权限，重新打开助手后再次扫描。</p><button id="disk-privacy" class="link">打开隐私与安全性 ↗</button><small id="disk-denied"></small></div></details>
      <p id="disk-info"></p>
    </div>`;
  const canvas = $("disk-map"),
    ctx = canvas.getContext("2d");
  const colors = [
    "#2e79c2",
    "#178375",
    "#8655b2",
    "#b84c71",
    "#b06128",
    "#515fa9",
    "#516984",
    "#627b89",
  ];
  const folders = ["#1b62ad", "#287dba", "#237b91", "#365ba6", "#296abd", "#4267a0"];
  const format = Mac.bytes;
  const status = { running: "扫描中", done: "扫描完成", partial: "部分结果", cancelled: "已停止" };
  let id = null,
    path = "/",
    data = null,
    mode = "children",
    focused = null,
    node = 0,
    page = 0;
  let regions = [],
    hover = null,
    revision = 0,
    pollTimer,
    busy = false;
  const current = () => data.trail.at(-1);
  const color = (item) =>
    item.more ? "#586b82" : item.dir ? folders[item.node % folders.length] : colors[item.kind];
  const showSpace = (value) => {
    $("disk-name").textContent = path === "/" ? "启动磁盘" : path;
    $("disk-name").title = path;
    $("disk-space").textContent = value
      ? `可用 ${format(value[1])} · 总计 ${format(value[0])}`
      : "无法读取容量";
  };
  async function showDefault() {
    const space = await Mac.call("disk.space").catch(() => null);
    if (!id) showSpace(space);
  }
  function controls() {
    const running = id && (!data || data.status === "running");
    $("disk-stop").hidden = !running;
    $("disk-retry").hidden = !!running;
    $("disk-root").hidden = !!running;
    for (const button of $$(".disk-head button, .disk-status button")) button.disabled = busy;
    $("disk-pick").disabled = !!running || busy;
    $("disk-intro").hidden = !!id;
    $("disk-view").hidden = !id;
  }
  async function change(action, root) {
    if (busy) return;
    busy = true;
    ++revision;
    clearTimeout(pollTimer);
    controls();
    try {
      if (action === "start") {
        const result = await Mac.call("disk.start", { path: root });
        id = result.id;
        path = root;
        showSpace(result.space);
      } else {
        await Mac.call("disk." + action, { id });
        if (action === "clear") {
          id = null;
          path = "/";
          await showDefault();
        }
      }
      if (action !== "cancel") {
        node = page = 0;
        mode = "children";
        hover = focused = data = null;
        regions = [];
        $("disk-issues").open = false;
        $("disk-progress").textContent = "正在准备扫描…";
        for (const el of $$("#disk-view > :not(.disk-status)")) el.hidden = true;
      }
    } catch (err) {
      notify(err);
    } finally {
      busy = false;
      controls();
      if (id) refresh();
    }
  }
  async function refresh() {
    if (!id || busy || active !== "disk") return;
    clearTimeout(pollTimer);
    const seq = ++revision;
    try {
      const value = await Mac.call("disk.page", { id, node, page });
      if (seq !== revision) return;
      data = value;
      page = data.page;
      render();
      if (data.status === "running") pollTimer = setTimeout(refresh, 800);
    } catch (err) {
      if (seq === revision) {
        notify(err);
        $("disk-progress").textContent = "读取失败，请清空结果后重试";
      }
    }
  }
  function navigate(next, offset = 0) {
    node = next;
    page = offset;
    mode = "children";
    hover = focused = null;
    $("disk-clean").hidden = true;
    $("disk-list").scrollTop = 0;
    refresh();
  }
  function choose(item) {
    if (!item) return;
    if (item.more) navigate(node, page + 1);
    else if (item.dir) navigate(item.node);
    else {
      focused = item;
      renderFocus();
      draw();
      markActive();
    }
  }
  function renderFocus() {
    const item = focused || current();
    $("disk-focus-name").textContent =
      `${item.name === "/" ? "启动磁盘" : item.name} · ${format(item.bytes)}`;
    $("disk-path").textContent = item.path;
    $("disk-clean").hidden = !!item.dir;
  }
  function markActive() {
    for (const el of $$("#disk-list [data-entry]"))
      el.setAttribute("aria-pressed", String(Number(el.dataset.entry) === focused?.node));
  }
  function renderList() {
    const list = $("disk-list");
    const before = list.scrollTop,
      selected = document.activeElement?.dataset.entry;
    for (const tab of $$("#disk-tabs button"))
      tab.setAttribute("aria-pressed", String(mode === tab.dataset.mode));
    $("disk-pages").hidden = mode !== "children" || data.pages <= 1;
    $("disk-page").textContent = `${page + 1} / ${data.pages}`;
    $("disk-next").disabled = page + 1 >= data.pages;
    $("disk-prev").disabled = page === 0;
    $("disk-caption").textContent = {
      children: `共 ${data.total} 项 · 按占用排序`,
      files: "整个扫描范围 · 前 50 个文件",
      directories: "已扫描完的目录 · 前 50 项，含嵌套",
      types: "整个扫描范围 · 按扩展名统计",
    }[mode];
    const dot = (item) =>
      `<svg viewBox="0 0 10 10" aria-hidden="true"><rect width="10" height="10" rx="3" fill="${color(item)}"/></svg>`;
    if (mode === "types") {
      list.innerHTML = data.types
        .map(([name, bytes], kind) => ({ name, bytes, kind }))
        .sort((a, b) => b.bytes - a.bytes)
        .map(
          (item) =>
            `<div class="disk-entry">${dot(item)}<span>${esc(item.name)}</span><span>${format(item.bytes)}</span></div>`,
        )
        .join("");
    } else {
      list.innerHTML =
        data[mode]
          .map(
            (item) =>
              `<button class="disk-entry" title="${esc(item.path)}" data-entry="${item.node}">${dot(item)}<span class="truncate">${esc(item.name)}</span><span>${format(item.bytes)}${item.dir ? " ›" : ""}</span></button>`,
          )
          .join("") || "<small>暂无项目</small>";
      markActive();
      if (selected)
        list.querySelector(`[data-entry="${selected}"]`)?.focus({ preventScroll: true });
    }
    list.scrollTop = before;
  }
  function render() {
    for (const el of $$("#disk-view > *")) el.hidden = false;
    controls();
    $("disk-progress").textContent =
      `${status[data.status]} · ${data.count.toLocaleString()} 个文件 · ${format(data.trail[0].bytes)}`;
    $("disk-warning").hidden = !data.message;
    $("disk-warning").textContent = data.message;
    const trail = $("disk-trail");
    trail.innerHTML = data.trail
      .map(
        (item, i) =>
          `<button class="link truncate" title="${esc(item.path)}" data-dir="${item.node}">${esc(i === 0 ? (item.path === "/" ? "启动磁盘" : base(item.path)) : item.name)}</button>`,
      )
      .join("<span>›</span>");
    trail.scrollLeft = trail.scrollWidth;
    $("disk-size").textContent = format(current().bytes);
    $("disk-issues").hidden = !data.errors;
    $("disk-issue-title").textContent =
      `${data.errors} 项无法读取 · 展开查看前 ${data.denied.length} 项`;
    $("disk-denied").textContent = data.denied.join("\n");
    $("disk-info").textContent =
      `树图${page ? "按本页占比" : "按目录占比"}显示已分配空间。跳过符号链接、${data.links} 个重复硬链接和 ${data.volumes} 个跨卷项目。APFS 共享块、快照及不可读目录可能造成统计差异。`;
    renderList();
    renderFocus();
    draw();
  }
  // Bisect along the longer side, keeping contiguous groups close to half
  // the weight. All hit areas use CSS pixels, including on Retina displays.
  function partition(items, total, x, y, w, h) {
    if (items.length === 1) {
      regions.push({ item: items[0], x, y, w, h });
      return;
    }
    let i = 1,
      first = items[0].bytes;
    while (
      i < items.length - 1 &&
      Math.abs(total / 2 - first - items[i].bytes) < Math.abs(total / 2 - first)
    )
      first += items[i++].bytes;
    const dx = w >= h ? (w * first) / total : 0,
      dy = w >= h ? 0 : (h * first) / total;
    partition(items.slice(0, i), first, x, y, dx || w, dy || h);
    partition(items.slice(i), total - first, x + dx, y + dy, w - dx, h - dy);
  }
  function draw() {
    if (!data || active !== "disk") return;
    const width = canvas.clientWidth,
      height = canvas.clientHeight;
    if (!width || !height) return;
    const scale = window.devicePixelRatio || 1;
    canvas.width = Math.round(width * scale);
    canvas.height = Math.round(height * scale);
    ctx.scale(scale, scale);
    regions = [];
    const items = data.children.filter((item) => item.bytes > 0);
    let total = items.reduce((n, item) => n + item.bytes, 0);
    if (!page && data.pages > 1 && current().bytes > total) {
      items.push({ more: true, name: "其余项目 ›", bytes: current().bytes - total });
      total = current().bytes;
    }
    $("disk-empty").hidden = total > 0;
    $("disk-empty").textContent =
      data.status === "running" ? "正在读取文件信息…" : "本页没有占用空间的文件";
    if (!total) return;
    partition(items, total, 0, 0, width, height);
    for (const { item, x, y, w, h } of regions) {
      if (w <= 2 || h <= 2) continue;
      const selected = focused && focused.node === item.node;
      ctx.fillStyle = color(item);
      ctx.fillRect(x + 1, y + 1, w - 2, h - 2);
      if (selected || hover === item.node) {
        ctx.fillStyle = "#ffffff25";
        ctx.fillRect(x + 1, y + 1, w - 2, h - 2);
        ctx.strokeStyle = "#112f52";
        ctx.lineWidth = 2;
        ctx.strokeRect(x + 1, y + 1, w - 2, h - 2);
      }
      if (w < 50 || h < 26) continue;
      ctx.save();
      ctx.beginPath();
      ctx.rect(x + 5, y + 4, w - 10, h - 8);
      ctx.clip();
      ctx.fillStyle = "#fff";
      const large = w > 145 && h > 88,
        pad = large ? 15 : 8;
      ctx.font = `600 ${large ? 16 : 12}px -apple-system, sans-serif`;
      let label = item.name + (item.dir ? " ›" : "");
      if (ctx.measureText(label).width > w - 2 * pad) {
        const chars = Array.from(label);
        while (chars.length && ctx.measureText(chars.join("") + "…").width > w - 2 * pad)
          chars.pop();
        label = chars.join("") + "…";
      }
      ctx.fillText(label, x + pad, y + (large ? 30 : 18));
      if (h > 44 && w > 68) {
        ctx.font = `${large ? 14 : 12}px -apple-system, sans-serif`;
        ctx.fillText(format(item.bytes), x + pad, y + (large ? 53 : 36));
      }
      ctx.restore();
    }
  }
  const hit = (e) =>
    regions.find(
      (r) => e.offsetX >= r.x && e.offsetX < r.x + r.w && e.offsetY >= r.y && e.offsetY < r.y + r.h,
    )?.item;
  canvas.onclick = (e) => choose(hit(e));
  canvas.onmousemove = (e) => {
    const item = hit(e);
    if (item && item.node !== hover) {
      hover = item.node;
      canvas.title = `${item.path || item.name} · ${format(item.bytes)}`;
      draw();
    }
  };
  canvas.onmouseleave = () => {
    hover = null;
    draw();
  };
  new ResizeObserver(draw).observe(canvas);
  $("disk-list").onclick = (e) => {
    const button = e.target.closest("[data-entry]");
    if (button) choose(data[mode].find((item) => item.node === Number(button.dataset.entry)));
  };
  $("disk-trail").onclick = (e) => {
    const link = e.target.closest("[data-dir]");
    if (link) navigate(Number(link.dataset.dir));
  };
  $("disk-tabs").onclick = (e) => {
    if (e.target.dataset.mode) {
      mode = e.target.dataset.mode;
      $("disk-list").scrollTop = 0;
      renderList();
    }
  };
  $("disk-prev").onclick = () => navigate(node, page - 1);
  $("disk-next").onclick = () => navigate(node, page + 1);
  $("disk-reveal").onclick = () =>
    Mac.call("disk.reveal", { id, node: (focused || current()).node }).catch(notify);
  $("disk-clean").onclick = () => {
    if (!focused || focused.dir) return;
    if (!Mac.focusClean) {
      notify("智能清理尚未加载，请稍后重试");
      return;
    }
    const file = focused.path;
    Mac.go("cleaner");
    Promise.resolve(Mac.focusClean(file)).catch(notify);
  };
  $("disk-privacy").onclick = () => Mac.call("disk.privacy").catch(notify);
  $("disk-root").onclick = () => change("start", "/");
  $("disk-retry").onclick = () => change("start", path);
  $("disk-stop").onclick = () => change("cancel");
  $("disk-clear").onclick = () => change("clear");
  $("disk-pick").onclick = async () => {
    try {
      const [folder] = await invoke("pick", { files: false });
      if (folder) change("start", folder);
    } catch (error) {
      notify(error);
    }
  };
  Mac.mount("disk", {
    enter: () => (id ? refresh() : showDefault()),
    leave() {
      ++revision;
      clearTimeout(pollTimer);
    },
  });
})();
