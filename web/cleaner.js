"use strict";
(() => {
  const root = $("cleaner"),
    el = (id) => $("clean-" + id);
  const call = (action, args) => Mac.call(`cleaner.${action}`, args);
  const { bytes } = Mac;
  const groups = {
    cache: [
      "应用缓存",
      "pip、VS Code、系统帮助和 Xcode 的临时缓存",
      "m12 3 10 5-10 5L2 8zM2 12l10 5 10-5M2 16l10 5 10-5",
    ],
    logs: [
      "大型日志",
      "超过 10 MB 且至少 7 天未修改的应用日志",
      "M5 3h10l4 4v14H5zm9 0v5h5M9 12h6m-6 4h5",
    ],
    browser: [
      "浏览器缓存",
      "Safari、Chrome、Edge 和 Firefox 的网页缓存",
      "M2 12a10 10 0 1 1 20 0 10 10 0 0 1-20 0M2 12h20M12 2c-6 6-6 14 0 20 6-6 6-14 0-20",
    ],
    ai: [
      "AI 工具",
      "Codex 和 Claude 的缓存与旧日志，保留会话、配置和模型",
      "m10 3 2.3 6.7L19 12l-6.7 2.3L10 21l-2.3-6.7L1 12l6.7-2.3ZM19 2v5m-2.5-2.5h5",
    ],
    xcode: [
      "Xcode 构建缓存",
      "模块缓存和编译中间文件，保留归档和工程",
      "m8 6-6 6 6 6m8-12 6 6-6 6m-3-14-2 16",
    ],
    devices: [
      "旧设备调试文件",
      "至少 180 天未修改的调试符号，保留最新版本和设备备份",
      "M6 5q0-3 3-3h6q3 0 3 3v14q0 3-3 3H9q-3 0-3-3zM10 18h4",
    ],
    projects: [
      "项目构建缓存",
      "仅检查主动添加的 Rust、Node、Swift 或 Python 项目",
      "M2 5h7l2 3h11v12H2zm0 6h20",
    ],
  };
  const symbol = (d) => `<svg viewBox="0 0 24 24" aria-hidden="true"><path d="${d}"/></svg>`;
  const selected = new Map();
  let projects = [],
    summary,
    page,
    job,
    group = "",
    scope = "",
    request = 0,
    debounce,
    visible = false;
  const disk = (space) =>
    space ? `磁盘可用 ${bytes(space[1])} / ${bytes(space[0])}` : "磁盘可用空间未知";
  const date = (time) => new Date(time * 1000).toLocaleString("zh-CN", { hour12: false });
  const fmt = (n) => n.toLocaleString("zh-CN");
  root.innerHTML = `
    <div class="cl-banner">
      <div class="cl-glyph">${symbol("M9 11 19 2l3 3-10 10M5 12l4-1 4 4-1 5-9 2 3-5-4 1ZM3 4h5M5.5 1.5v5")}</div>
      <div><h2 id="clean-heading">检查可清理文件</h2><p id="clean-sub">只读扫描，逐项确认后才会移入废纸篓。</p></div>
      <button id="clean-scan" class="primary">开始扫描</button>
      <button id="clean-cancel" hidden>取消扫描</button>
      <progress id="clean-progress" aria-label="任务进度" hidden></progress>
    </div>
    <div id="clean-scope" class="between" hidden><span class="truncate"></span><button class="link">清除路径筛选</button></div>
    <div id="clean-report" role="status" hidden></div>
    <div class="between cl-projects">
      <div><h3>扫描范围</h3><p>跳过正在使用的项目、链接和归档库。项目文件夹只在本次会话保留。</p></div>
      <button id="clean-add">${icon("plus")} 添加项目</button>
    </div>
    <div id="clean-projects"></div>
    <div id="clean-default" class="cl-catalog">${Object.entries(groups)
      .map(
        ([key, [name, description, path]]) =>
          `<div data-cl-type="${key}"><span>${symbol(path)}</span><div><strong>${name}</strong><small>${description}</small></div></div>`,
      )
      .join("")}</div>
    <p class="cl-note" id="clean-note">缓存和构建中间文件至少 7 天未修改才会列出。失效模拟器请在 Xcode 中管理。</p>
    <div id="clean-results" hidden>
      <div id="clean-groups" role="group" aria-label="按类别筛选"></div>
      <details id="clean-excluded"><summary></summary><p></p></details>
      <div class="cl-tools">
        <input id="clean-query" type="search" maxlength="180" autocomplete="off" placeholder="搜索文件名、应用或路径" aria-label="搜索清理结果"/>
        <select id="clean-order" aria-label="排列顺序"><option value="largest">从大到小</option><option value="smallest">从小到大</option><option value="oldest">最早修改</option><option value="newest">最近修改</option><option value="name">按文件名</option></select>
      </div>
      <div class="between cl-total"><label><input id="clean-all" type="checkbox"/>全选本页</label><span id="clean-matches"></span><button class="link" id="clean-bulk">全选筛选结果</button></div>
      <div id="clean-list"></div>
      <div class="between cl-pages" id="clean-pages"><button id="clean-prev">上一页</button><span id="clean-number"></span><button id="clean-next">下一页</button></div>
      <div class="foot sticky cl-footer"><div><strong id="clean-sum"></strong><p>移入废纸篓后可在访达中放回。不会自动清空废纸篓。</p></div><button class="primary" id="clean-apply" disabled>移入废纸篓</button></div>
    </div>
    <dialog id="clean-preview"><form method="dialog"><div class="between"><h2>文件详情</h2><button class="icon" aria-label="关闭">${icon("cross")}</button></div><div id="clean-details"></div><div class="row end"><button id="clean-reveal" type="button">在访达中显示</button><button class="primary">完成</button></div></form></dialog>`;

  function heading(title, note) {
    el("heading").textContent = title;
    el("sub").textContent = note;
  }
  function initial() {
    request++;
    selected.clear();
    summary = page = null;
    el("query").value = "";
    group = "";
    el("results").hidden = true;
    el("default").hidden = el("note").hidden = false;
    el("scan").textContent = "开始扫描";
    heading("检查可清理文件", "只读扫描，逐项确认后才会移入废纸篓。");
  }
  function renderProjects() {
    el("projects").innerHTML = projects
      .map(
        (path, i) =>
          `<div class="between"><span class="truncate" title="${esc(path)}">${icon("folder")} ${esc(path)}</span><button class="icon" data-remove-cl="${i}" aria-label="移除项目 ${esc(base(path))}">${icon("cross")}</button></div>`,
      )
      .join("");
    el("add").disabled = !!job || projects.length >= 16;
  }
  function changeProjects() {
    initial();
    el("report").hidden = true;
    renderProjects();
    heading("已更新扫描范围", "点击开始扫描，检查应用缓存和所选项目的构建中间文件。");
  }
  el("add").onclick = async () => {
    try {
      const [path] = await invoke("pick", { files: false });
      if (!path || job) return;
      if (projects.includes(path)) return notify("已添加此项目");
      await call("project", { path });
      if (!job) {
        projects.push(path);
        changeProjects();
      }
    } catch (error) {
      notify(error);
    }
  };
  el("projects").onclick = (event) => {
    const button = event.target.closest("[data-remove-cl]");
    if (!button || job) return;
    projects.splice(Number(button.dataset.removeCl), 1);
    changeProjects();
  };
  function toggleBusy(busy) {
    el("add").disabled = busy || projects.length >= 16;
    el("projects").inert = busy;
    el("scan").hidden = busy;
    el("progress").hidden = el("cancel").hidden = !busy;
    el("cancel").disabled = false;
    el("scope").inert = busy;
  }
  async function poll(current) {
    if (current !== job || current.polling || (!visible && !current.stop)) return;
    current.polling = true;
    try {
      const status = await call(current.stop ? "cancel" : "progress", { job: current.id });
      if (current !== job || !status.running) return;
      const { stage, visited, found } = status;
      if (current.apply) el("progress").value = visited;
      const line = current.apply
        ? `已检查 ${fmt(visited)} / ${fmt(current.count)} 项，已移入 ${fmt(found)} 项`
        : `已检查 ${fmt(visited)} 项，找到 ${fmt(found)} 个候选文件`;
      heading(current.stop ? "正在停止…" : stage || "正在准备…", line);
    } catch {
      /* The main request reports errors even if a progress tick fails. */
    } finally {
      current.polling = false;
    }
  }
  function stop() {
    if (!job) return;
    job.stop = true;
    el("cancel").disabled = true;
    el("heading").textContent = "正在停止…";
    poll(job);
  }
  el("cancel").onclick = stop;
  function report(result) {
    const { moved, errors, pending, failures, blocked, cancelled, before, space } = result;
    heading(`已移入废纸篓 ${fmt(moved.count)} 个文件 · ${bytes(moved.bytes)}`, disk(space));
    el("report").hidden = false;
    el("report").innerHTML =
      `<div class="cl-report"><h3>${blocked ? "无法继续检查文件占用，已停止" : cancelled ? "已停止清理" : errors ? "部分文件未处理" : "清理完成"}</h3>
      <p>未移动 ${fmt(errors)} 项，未处理 ${fmt(pending)} 项。${before ? `操作前磁盘可用 ${bytes(before[1])}。` : ""}移入废纸篓的文件仍会占用磁盘空间。</p>
      ${errors ? `<details><summary>查看未移动的原因${errors > 50 ? "（前 50 项）" : ""}</summary>${failures.map((f) => `<p>${esc(f.path)}<br>${esc(f.reason)}</p>`).join("")}</details>` : ""}</div>`;
    el("scan").textContent = "重新扫描";
  }
  async function run(apply = false) {
    if (job) return;
    const current = {
      id: crypto.getRandomValues(new Uint32Array(4)).join("-"),
      apply,
      count: selected.size,
    };
    const args = apply ? { snapshot: summary.snapshot, ids: [...selected.keys()] } : { projects };
    job = current;
    clearTimeout(debounce);
    initial();
    toggleBusy(true);
    el("report").hidden = true;
    el("cancel").textContent = apply ? "停止清理" : "取消扫描";
    el("progress").removeAttribute("value");
    if (apply) el("progress").max = current.count;
    heading(
      apply ? "正在重新核对文件…" : "正在检查应用和文件占用…",
      apply ? "跳过变化、受保护或被占用的文件。" : "只读取文件属性和目录，不上传任何信息。",
    );
    if (visible) window.scrollTo(0, 0);
    const timer = setInterval(() => poll(current), 350);
    try {
      const result = await call(apply ? "apply" : "scan", { ...args, job: current.id });
      clearInterval(timer);
      job = null;
      if (apply) report(result);
      else if (result.cancelled || current.stop) heading("扫描已取消", "本次扫描未更改任何文件。");
      else {
        summary = result;
        heading(
          `${fmt(result.count)} 个候选文件 · ${bytes(result.bytes)}`,
          `${disk(result.space)} · 可按分类或路径逐项检查`,
        );
        el("scan").textContent = "重新扫描";
        el("results").hidden = false;
        el("default").hidden = el("note").hidden = true;
        const { active, links, access, protected: protectedCount } = result.skipped;
        const notes = [];
        if (result.running.length)
          notes.push(
            `已跳过运行中的应用或工具相关目录（${result.running.join("、")}）。退出应用后可重新扫描。`,
          );
        if (access) notes.push(`${access} 项不可访问。`);
        if (result.limited) notes.push("本次扫描达到数量上限，结果不完整。");
        el("excluded").querySelector("summary").textContent =
          `${result.limited ? "仅部分结果 · " : ""}已检查 ${fmt(result.visited)} 项 · 跳过 ${fmt(active)} 个占用文件、${fmt(links)} 个链接、${fmt(protectedCount)} 个保护项${result.running.length ? `、${result.running.length} 类运行中的应用目录` : ""}`;
        el("excluded").querySelector("p").textContent =
          `${notes.join(" ")} 缓存和构建文件至少 7 天、旧版调试符号至少 180 天未修改，日志另须超过 10 MB。失效模拟器请在 Xcode 中管理。扫描结果有效期为 30 分钟。`;
        el("excluded").open = !!(result.limited || access);
        renderGroups();
        await loadPage();
      }
    } catch (error) {
      heading(apply ? "清理未完成" : "扫描未完成", String(error));
      el("scan").textContent = "重新扫描";
    } finally {
      clearInterval(timer);
      job = null;
      toggleBusy(false);
    }
  }
  el("scan").onclick = () => run();
  function renderGroups() {
    const counts = { "": summary, ...summary.groups };
    el("groups").innerHTML = ["", ...Object.keys(groups)]
      .filter((key) => counts[key])
      .map(
        (key) =>
          `<button data-group="${key}" aria-pressed="${group === key}">${key ? groups[key][0] : "全部"}<span>${bytes(counts[key].bytes)}</span></button>`,
      )
      .join("");
  }
  function filters() {
    return {
      snapshot: summary.snapshot,
      group,
      query: el("query").value,
      scope,
      sort: el("order").value,
    };
  }
  function selection() {
    if (!page) return;
    const checked = page.rows.filter((row) => selected.has(row.id)).length;
    el("all").disabled = !page.rows.length;
    el("all").checked = checked > 0 && checked === page.rows.length;
    el("all").indeterminate = checked > 0 && checked < page.rows.length;
    el("bulk").disabled = !page.count;
    el("bulk").textContent =
      selected.size === page.count && page.count ? "取消全选" : "全选筛选结果";
    el("sum").textContent =
      `已选 ${fmt(selected.size)} 个文件 · ${bytes([...selected.values()].reduce((sum, n) => sum + n, 0))}`;
    el("apply").disabled = !selected.size;
    el("list")
      .querySelectorAll("input")
      .forEach((box) => (box.checked = selected.has(Number(box.value))));
  }
  function loading(busy) {
    for (const selector of [".cl-total", "#clean-list", "#clean-pages", ".cl-footer"])
      root.querySelector(selector).inert = busy;
    el("list").setAttribute("aria-busy", String(busy));
  }
  async function loadPage(index = 0, scroll = false) {
    if (!summary) return;
    const token = ++request;
    loading(true);
    try {
      const result = await call("page", { ...filters(), page: index });
      if (request !== token) return;
      page = result;
      el("matches").textContent = `${fmt(page.count)} 个文件 · ${bytes(page.bytes)}`;
      el("list").innerHTML =
        page.rows
          .map(
            (
              row,
            ) => `<div class="cl-file"><input type="checkbox" value="${row.id}" aria-label="选择 ${esc(row.name)}"/>
        <button data-detail="${row.id}" title="${esc(row.path)}"><span><strong class="truncate">${esc(row.name)}</strong><small class="truncate">${esc(row.title)} · ${esc(row.path)}</small></span>
        <span><strong>${bytes(row.size)}</strong><small>${esc(date(row.modified).split(" ")[0])}</small></span>${symbol("m9 6 6 6-6 6")}</button></div>`,
          )
          .join("") ||
        `<div class="cl-empty"><h3>${summary.count || scope ? "此范围内没有符合条件的文件" : "未找到可清理文件"}</h3><p>${scope ? "这里只显示已识别的缓存或日志。项目构建缓存需先添加项目根目录。" : summary.count ? "尝试调整关键词或分类。" : "可退出相关应用后重新扫描，或添加项目根目录。"}</p></div>`;
      el("pages").hidden = page.pages < 2;
      el("number").textContent = `第 ${page.page + 1} / ${page.pages} 页`;
      el("prev").disabled = page.page === 0;
      el("next").disabled = page.page + 1 >= page.pages;
      selection();
      if (scroll && visible) root.querySelector(".cl-tools").scrollIntoView({ block: "start" });
    } catch (error) {
      if (token === request) {
        initial();
        heading("请重新扫描", String(error));
      }
    } finally {
      if (token === request) loading(false);
    }
  }
  function filter(delay = 0) {
    clearTimeout(debounce);
    if (!summary) return;
    request++;
    if (selected.size) {
      selected.clear();
      selection();
      notify("筛选范围已变更，已清除之前的勾选");
    }
    loading(true);
    debounce = setTimeout(() => loadPage(), delay);
  }
  el("groups").onclick = (e) => {
    const button = e.target.closest("[data-group]");
    if (!button || button.dataset.group === group) return;
    group = button.dataset.group;
    renderGroups();
    filter();
  };
  el("query").oninput = () => filter(180);
  el("order").onchange = () => loadPage();
  el("prev").onclick = () => loadPage(page.page - 1, true);
  el("next").onclick = () => loadPage(page.page + 1, true);
  function mark(row, checked) {
    if (checked) selected.set(row.id, row.size);
    else selected.delete(row.id);
  }
  el("all").onchange = () => {
    page.rows.forEach((row) => mark(row, el("all").checked));
    selection();
  };
  el("list").onchange = (event) => {
    const item = page.rows.find((row) => row.id === Number(event.target.value));
    if (item) {
      mark(item, event.target.checked);
      selection();
    }
  };
  el("bulk").onclick = async () => {
    if (selected.size === page.count) {
      selected.clear();
      selection();
      return;
    }
    const token = ++request;
    loading(true);
    try {
      const result = await call("page", { ...filters(), bulk: true });
      if (token !== request) return;
      for (const [id, size] of result.matches) selected.set(id, size);
      selection();
    } catch (error) {
      notify(error);
    } finally {
      if (token === request) loading(false);
    }
  };
  el("list").onclick = (event) => {
    const button = event.target.closest("[data-detail]");
    if (!button) return;
    const row = page.rows.find((r) => r.id === Number(button.dataset.detail));
    el("details").innerHTML = `<h3>${esc(row.name)}</h3><dl>${[
      ["来源", row.title],
      ["文件大小", bytes(row.size)],
      ["修改时间", date(row.modified)],
      ["完整路径", row.path],
    ]
      .map(([name, value]) => `<dt>${name}</dt><dd>${esc(value)}</dd>`)
      .join("")}</dl><p>${esc(row.reason)}</p>`;
    el("reveal").onclick = async () => {
      try {
        await call("reveal", { snapshot: summary.snapshot, id: row.id });
        el("preview").close();
      } catch (error) {
        el("preview").close();
        notify(error);
      }
    };
    el("preview").showModal();
  };
  el("apply").onclick = async () => {
    if (!selected.size || job) return;
    const description = `${el("sum").textContent}，包含当前筛选范围的所有已勾选页面。\n\n缓存可能需要重新下载或构建，旧日志和调试符号可能影响问题排查。\n\n只移动已核对且未被占用的文件。可在访达的废纸篓中放回。`;
    if (await confirmAction("移入废纸篓？", description, "确认移入")) await run(true);
  };
  Mac.focusClean = (path) => {
    scope = path || "";
    el("scope").hidden = !scope;
    const label = el("scope").querySelector("span");
    label.textContent = `路径筛选 · ${scope}`;
    label.title = scope;
    group = "";
    el("query").value = "";
    if (summary) {
      renderGroups();
      filter();
    } else if (!job && scope)
      heading(
        "检查选定位置",
        "扫描后仅显示此路径内符合规则的文件。项目构建缓存需先添加项目根目录。",
      );
    else if (!job && el("report").hidden) initial();
  };
  el("scope").querySelector("button").onclick = () => Mac.focusClean("");
  Mac.mount("cleaner", {
    enter() {
      visible = true;
      if (job) poll(job);
    },
    leave() {
      visible = false;
      if (el("preview").open) el("preview").close();
    },
  });
})();
