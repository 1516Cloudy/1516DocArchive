"use strict";
(() => {
  const root = $("applications");
  const call = (method, args = {}) => Mac.call(`applications.${method}`, args);
  let apps = [],
    activeId,
    loaded = false,
    visible = false,
    busy = "",
    skipped = 0,
    preview,
    generation = 0,
    measuring = false,
    queue = [],
    partial = 0;
  const current = () => apps.find((app) => app.id === activeId);
  root.innerHTML = `
  <div class="between app-summary">
   <div><h2 id="app-count">已安装的软件</h2><p id="app-caption">仅读取应用目录。检查更新前会征求你的同意。</p></div>
   <button id="app-refresh"><svg aria-hidden="true" viewBox="0 0 24 24"><path d="M20 11a8 8 0 1 0-2 6M20 4v7h-7"/></svg>刷新列表</button>
  </div>
  <div class="app-tools">
   <input type="search" id="app-search" aria-label="搜索应用" placeholder="搜索应用名称或标识符" />
   <select id="app-filter" aria-label="筛选来源"></select>
   <select id="app-sort" aria-label="排列方式"><option value="name">按名称排序</option><option value="size">从大到小</option><option value="updates">有更新优先</option></select>
  </div>
  <p id="app-progress" role="status" hidden></p>
  <div class="app-columns"><div id="app-list" aria-label="已安装的软件"></div><div id="app-detail" aria-label="应用详情"></div></div>
  <p id="app-scope">范围包括系统、全局及个人的应用程序目录，容量按文件逻辑大小估算。更新状态只针对本次检查。</p>`;
  const list = $("app-list"),
    detail = $("app-detail"),
    filter = $("app-filter"),
    order = $("app-sort"),
    search = $("app-search"),
    progress = $("app-progress");
  const version = (app) => app.version || (app.build ? `构建 ${app.build}` : "版本未知");
  const capacity = (app) =>
    Number.isFinite(app.bytes)
      ? `${app.partial ? "≥ " : ""}${Mac.bytes(app.bytes)}`
      : app.unreadable
        ? "未知"
        : "计算中";
  const badge = (app) =>
    app.icon
      ? `<img src="data:image/png;base64,${esc(app.icon)}" alt="" />`
      : `<span class="app-fallback" aria-hidden="true">${esc(Array.from(app.name)[0] || "?")}</span>`;
  const update = (app) => ["available", "hint"].includes(app.check?.status);
  const button = (action, text, kind = "") =>
    `<button data-do="${action}" class="${kind}" ${busy ? "disabled" : ""}>${text}</button>`;
  function summary() {
    $("app-count").textContent = loaded ? `已安装 ${apps.length} 款应用` : "已安装的软件";
    const processed = apps.filter((app) => app.unreadable || Number.isFinite(app.bytes));
    const count = apps.filter(update).length;
    const problems = skipped + partial;
    $("app-caption").textContent = loaded
      ? [
          processed.length === apps.length
            ? `约 ${Mac.bytes(apps.reduce((sum, a) => sum + (a.bytes || 0), 0))}`
            : `正在计算容量 ${processed.length}/${apps.length}`,
          count ? `${count} 款有更新提示` : "检查更新前会征求你的同意",
          problems ? `${problems} 项未完整读取` : "",
        ]
          .filter(Boolean)
          .join(" · ")
      : "仅读取应用目录，不会自动联网检查更新。";
  }
  function getRows() {
    const q = search.value.trim().toLowerCase();
    const rows = apps.filter(
      (app) =>
        (!filter.value || app.source === filter.value) &&
        [app.name, app.bundle].some((value) => value.toLowerCase().includes(q)),
    );
    if (order.value === "size") rows.sort((a, b) => (b.bytes ?? -1) - (a.bytes ?? -1));
    if (order.value === "updates") rows.sort((a, b) => Number(update(b)) - Number(update(a)));
    return rows;
  }
  function renderList() {
    const rows = getRows();
    if (!rows.some((app) => app.id === activeId)) {
      activeId = rows[0]?.id;
      preview = null;
    }
    list.innerHTML = rows.length
      ? rows
          .map(
            (app) => `<button data-app="${esc(app.id)}" aria-pressed="${app.id === activeId}">
      <span class="app-thumb">${badge(app)}</span><span><strong>${esc(app.name)}</strong><small>${esc(app.source)} · <span data-size>${capacity(app)}</span></small></span>
      ${update(app) ? '<span class="app-dot" aria-label="有更新提示"></span>' : ""}</button>`,
          )
          .join("")
      : `<p>${loaded ? "没有匹配的应用" : "暂无列表"}</p>`;
  }
  function appPanel(app) {
    const id = esc(app.id),
      store = app.source === "App Store";
    const wording = {
      Homebrew: "使用 Homebrew 查询此应用，自动更新或固定版本可能被跳过。",
      Sparkle: "使用独立的 Sparkle 辅助工具检查此应用，不会在检查时安装。",
      Electron: "只查询可识别的 GitHub 正式版，是否适配请通过应用确认。",
      "App Store": "公开版本仅供参考。更新资格和安装由 App Store 确认。",
    };
    const handoff =
      app.source === "Homebrew" ? "" : button("handoff", store ? "打开 App Store" : "打开原应用");
    const check = app.check;
    return `<div class="app-heading" data-selected="${id}"><span class="app-thumb">${badge(app)}</span><div><h2>${esc(app.name)}</h2><p>${esc(version(app))}${app.version && app.build && app.version !== app.build ? ` (${esc(app.build)})` : ""}</p></div></div>
      <dl><dt>管理来源</dt><dd>${esc(app.source)}</dd><dt>应用大小</dt><dd data-size>${capacity(app)}</dd>
       <dt>标识符</dt><dd>${esc(app.bundle || "无法读取")}</dd>
       <dt>安装位置</dt><dd>${esc(app.path)} ${button("reveal", "访达中显示", "link")}</dd></dl>
      ${
        app.blocked
          ? `<p class="app-note">${esc(app.blocked)}</p>`
          : `
      <div class="app-group"><h3>检查更新</h3><p>${app.checkable ? wording[app.source] : "此来源无法可靠查询版本，请通过原应用检查。"}</p>
       ${store ? `<label>商店地区<select id="app-country" ${busy ? "disabled" : ""}><option value="CN">中国大陆</option><option value="US" ${app.country === "US" ? "selected" : ""}>美国</option></select></label>` : ""}
       ${check ? `<p class="app-note ${update(app) ? "app-new" : ""}">${esc(check.message)}</p>` : ""}
       <div class="app-actions">${check?.ticket ? button("install", "安装更新", "primary") : ""}${app.checkable ? button("check", check ? "重新检查" : "检查更新", check || app.handed ? "" : "primary") : ""}${handoff}${app.handed ? button("verify", "重新核验版本", "primary") : ""}</div>
      </div><div class="app-group"><h3>卸载应用</h3><p>${esc(app.removal_note || "先查看应用本体和可能的残留文件。默认保留所有个人数据。")}</p>
      ${!app.removal_note ? button("preview", "查看卸载清单") : ""}</div>`
      }`;
  }
  function removePanel(app) {
    return `<div class="between"><h2>卸载 ${esc(app.name)}</h2>${button("back", "返回详情", "link")}</div>
      <p class="app-note">只移入废纸篓，不会清空它。下方列出与应用标识符完全匹配的项目，仍可能被其他程序共用。</p>
      ${!preview.eligible ? "<p>签名无法核实或有重复标识，已跳过个人目录。</p>" : preview.items.length === 1 ? "<p>未发现可选的残留项目。</p>" : ""}
      ${preview.skipped ? `<p>已跳过 ${preview.skipped} 项受保护或无法完整读取的文件。</p>` : ""}
      <div class="app-removal">${preview.items.map((entry, i) => `<label><input type="checkbox" value="${esc(entry.id)}" ${i === 0 ? "disabled checked" : ""}/><span><strong>${esc(entry.kind)}</strong> · ${Mac.bytes(entry.bytes)}<small>${esc(entry.path)}</small><small class="${i > 0 ? "app-risk" : ""}">${esc(entry.risk)}</small></span></label>`).join("")}</div>
      <div class="app-actions">${button("uninstall", "移入废纸篓", "app-danger")}<span id="app-total"></span></div>`;
  }
  function selection() {
    return [...detail.querySelectorAll(".app-removal input:checked")].map((input) => input.value);
  }
  function removalSize() {
    const chosen = selection();
    const n = preview.items.reduce(
      (sum, item) => sum + (chosen.includes(item.id) ? item.bytes : 0),
      0,
    );
    $("app-total").textContent = `${chosen.length} 项 · ${Mac.bytes(n)}`;
  }
  function panel() {
    const app = current();
    detail.innerHTML = !app
      ? "<p>选择一款应用以查看详情。</p>"
      : preview
        ? removePanel(app)
        : appPanel(app);
    if (preview && app) removalSize();
    detail.scrollTop = 0;
  }
  function paint() {
    summary();
    renderList();
    panel();
  }
  function pending(text, failed = false) {
    progress.textContent = text;
    progress.hidden = !text;
    progress.classList.toggle("app-error", failed);
  }
  function lock(text) {
    busy = text;
    pending(text);
    for (const el of [$("app-refresh"), search, filter, order]) el.disabled = !!text;
    list.inert = detail.inert = !!text;
    root.setAttribute("aria-busy", String(!!text));
  }
  async function run(text, action) {
    if (busy) return;
    lock(text);
    let message = "",
      failure = false;
    try {
      message = (await action()) || "";
    } catch (e) {
      message = String(e);
      failure = true;
    } finally {
      lock("");
      paint();
      pending(message, failure);
    }
  }
  async function readDetails() {
    if (measuring) return;
    measuring = true;
    try {
      while (visible && queue.length) {
        const batch = queue.splice(0, 4),
          gen = generation;
        const results = await call("details", { ids: batch.map((app) => app.id) }).catch(() => []);
        if (gen !== generation) continue;
        for (const app of batch) {
          const item = results.find((value) => value.id === app.id);
          if (item) Object.assign(app, item);
          else app.unreadable = true;
          if (app.partial || app.unreadable) partial++;
          const row = list.querySelector(`[data-app="${app.id}"]`);
          for (const view of [row, app.id === activeId && !preview ? detail : null]) {
            if (!view?.querySelector(".app-thumb")) continue;
            view.querySelector(".app-thumb").innerHTML = badge(app);
            view.querySelector("[data-size]").textContent = capacity(app);
          }
        }
        summary();
        if (order.value === "size" && !queue.length) renderList();
      }
    } finally {
      measuring = false;
    }
  }
  async function load() {
    generation++;
    queue = [];
    const data = await call("list");
    const path = current()?.path;
    apps = data.apps;
    loaded = true;
    skipped = data.skipped;
    partial = 0;
    preview = null;
    activeId = apps.find((app) => app.path === path)?.id;
    const prior = filter.value;
    filter.innerHTML =
      '<option value="">全部来源</option>' +
      [...new Set(apps.map((a) => a.source))]
        .map((name) => `<option>${esc(name)}</option>`)
        .join("");
    if (apps.some((a) => a.source === prior)) filter.value = prior;
    queue = apps.slice();
    void readDetails();
  }
  const refresh = () => run("正在读取应用程序目录…", load);
  $("app-refresh").onclick = refresh;
  search.oninput =
    filter.onchange =
    order.onchange =
      () => {
        pending("");
        paint();
        list.scrollTop = 0;
      };
  list.onclick = (event) => {
    const row = event.target.closest("[data-app]");
    if (!row || busy) return;
    pending("");
    preview = null;
    activeId = row.dataset.app;
    list.querySelector('[aria-pressed="true"]')?.setAttribute("aria-pressed", "false");
    row.setAttribute("aria-pressed", "true");
    panel();
  };
  detail.onchange = (event) => {
    if (event.target.id === "app-country") {
      current().country = event.target.value;
      current().check = null;
      panel();
    } else if (preview) removalSize();
  };
  detail.onclick = async (event) => {
    const action = event.target.closest("[data-do]")?.dataset.do,
      app = current();
    if (!action || !app || busy) return;
    const id = app.id;
    if (action === "back") {
      preview = null;
      panel();
      return;
    }
    if (action === "reveal") {
      await call("reveal", { id }).catch(notify);
      return;
    }
    if (action === "handoff") {
      if (
        app.source !== "App Store" &&
        !(await confirmAction(
          `打开 ${app.name}？`,
          `将启动 ${app.path}。请只打开你信任的应用。`,
          "打开应用",
        ))
      )
        return;
      return run("正在打开原渠道…", async () => {
        const result = await call("handoff", { id });
        app.handed = true;
        app.check = null;
        return result.message;
      });
    }
    if (action === "verify") {
      return run("正在重新读取版本并核验签名…", async () => {
        const result = await call("verify", { id });
        if (!result.changed) return result.message;
        await load();
        return `${app.name} 已验证版本变化 ${version(app)} (${app.build || "—"}) → ${version(result)} (${result.build || "—"})`;
      });
    }
    if (action === "check") {
      const provider = {
        "App Store": "将向 Apple 发送应用标识符和商店地区，查询公开版本。",
        Homebrew: "将运行 Homebrew 的版本检查，可能从 Homebrew 获取软件目录。",
        Sparkle: "将使用 Sparkle 查询开发者配置的更新地址。",
        Electron: "将向 GitHub 查询开发者配置的公开发布仓库。",
      }[app.source];
      if (
        !(await confirmAction(
          `检查 ${app.name} 的更新？`,
          `${provider} 本次不会安装更新。`,
          "检查更新",
        ))
      )
        return;
      return run(`正在检查 ${app.name}…`, async () => {
        app.check = null;
        try {
          app.check = await call("check", { id, country: app.country || "CN" });
        } catch (error) {
          app.check = { status: "unknown", message: String(error) };
        }
      });
    }
    if (action === "install") {
      if (
        !app.check?.ticket ||
        !(await confirmAction(
          `更新 ${app.name}？`,
          `${app.check.message}。请先保存工作并退出应用。将通过 ${app.source} 下载和安装，安装器可能请求授权或重新启动应用。`,
          "安装更新",
        ))
      )
        return;
      return run(`正在更新 ${app.name}，可以切换到其他页面…`, async () => {
        const ticket = app.check.ticket;
        app.check = null;
        const result = await call("install", { id, ticket });
        await load();
        return `${app.name} 已更新并验证版本 ${result.version || result.build}`;
      });
    }
    if (action === "preview")
      return run("正在核实应用和可选残留…", async () => {
        preview = await call("preview", { id });
      });
    if (action === "uninstall" && preview) {
      const ids = selection();
      const chosen = preview.items.filter((item) => ids.includes(item.id));
      const warning =
        chosen.length > 1
          ? "包含所选个人数据，其他应用也可能依赖这些文件。"
          : "其余应用数据将保留。";
      if (
        !(await confirmAction(
          `将 ${app.name} 移入废纸篓？`,
          `${warning}\n\n${chosen.map((item) => item.path).join("\n")}`,
          `移入废纸篓 (${ids.length})`,
        ))
      )
        return;
      return run("正在重新核实所选项目并移入废纸篓…", async () => {
        const ticket = preview.ticket;
        preview = null;
        const result = await call("uninstall", { id, ticket, ids });
        apps = apps.filter((other) => other !== app);
        queue = queue.filter((other) => other !== app);
        const kept = result.kept.map((k) => `${k.path}（${k.reason}）`).join("、");
        return `${app.name} 等 ${result.moved.length} 项已移入废纸篓。${kept ? `已保留 ${kept}` : ""}`;
      });
    }
  };
  Mac.mount("applications", {
    enter() {
      visible = true;
      if (!loaded && !busy) void refresh();
      else void readDetails();
    },
    leave() {
      visible = false;
    },
  });
})();
