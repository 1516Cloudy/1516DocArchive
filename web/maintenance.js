"use strict";
(() => {
  const tasks = [
    [
      "quicklook",
      "重建快速查看",
      "重新加载预览生成器，解决按空格后预览异常的问题。",
      "M2 12Q12 -4 22 12Q12 28 2 12ZM15 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0",
    ],
    [
      "thumbnails",
      "修复缩略图缓存",
      "重置快速查看的缩略图缓存，系统将在下次访问时重新生成。",
      "M4 10a8 8 0 1 1 1 7M4 4v6h6",
    ],
    [
      "login",
      "审查登录项与后台项目",
      "读取当前账户的注册状态。更改授权前，请核对开发者和应用名称。",
      "M4 4h16v16H4zM4 9h16M8 13h3M8 16h7",
    ],
  ];
  $("maintenance").innerHTML = `
    <div class="between maint-top"><div><h2>日常维护</h2><p>选择要运行的任务，确认后依次执行。</p></div><label><input type="checkbox" id="maint-all">全选任务</label></div>
    <div class="maint-group">${tasks.map(([id, title, note, path]) => `<label><input type="checkbox" value="${id}"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="${path}"/></svg><span><strong>${title}</strong><small>${note}</small></span><span role="status" class="maint-result" id="maint-${id}"></span></label>`).join("")}</div>
    <div class="foot"><div><p id="maint-state" role="status">尚未选择任务</p><button class="link" id="maint-clean">在智能清理中逐项检查应用缓存 ›</button></div><button class="primary" id="maint-run" disabled>运行维护</button></div>
    <div class="between login-head"><h3 id="login-title">登录项与后台项目</h3><button id="login-settings">打开系统设置 ↗</button></div>
    <p class="login-note">审查只读取状态，列表可能包含同一应用的多个组件。实际授权以系统设置为准。</p><div id="login-list"></div>`;
  const all = $("maint-all"),
    run = $("maint-run"),
    state = $("maint-state");
  const inputs = $$(".maint-group input");
  const checked = () => inputs.filter((el) => el.checked).map((el) => el.value);
  const update = () => {
    const count = checked().length;
    all.checked = count === tasks.length;
    all.indeterminate = count > 0 && !all.checked;
    state.textContent = count ? `已选 ${count} 项` : "尚未选择任务";
    run.disabled = !count;
  };
  inputs.forEach((el) => (el.onchange = update));
  all.onchange = () => {
    inputs.forEach((el) => (el.checked = all.checked));
    update();
  };
  $("login-settings").onclick = () => Mac.call("maintenance.settings").catch(notify);
  $("maint-clean").onclick = () => Mac.go("cleaner");
  run.onclick = async () => {
    const ids = checked();
    const details = tasks
      .filter(([id]) => ids.includes(id))
      .map(([, label]) => `• ${label}`)
      .join("\n");
    const warnings = [];
    if (ids.includes("quicklook")) warnings.push("正在查看的预览可能中断。");
    if (ids.includes("thumbnails")) warnings.push("缓存重置后无法撤销，首次生成缩略图可能变慢。");
    if (ids.includes("login")) warnings.push("登录项仅供审查，不会自动启用或停用。");
    if (
      !ids.length ||
      !(await confirmAction(
        `运行 ${ids.length} 项维护任务`,
        `${details}\n\n${warnings.join("\n")}`,
        "确认运行",
      ))
    )
      return;
    const controls = [...inputs, all, run];
    controls.forEach((el) => (el.disabled = true));
    state.textContent = "正在执行所选任务…";
    for (const id of ids) {
      const el = $("maint-" + id);
      el.classList.remove("failed");
      el.textContent = "处理中…";
    }
    if (ids.includes("login")) {
      $("login-title").textContent = "登录项与后台项目";
      $("login-list").replaceChildren();
    }
    try {
      const results = await Mac.call("maintenance.run", { tasks: ids, confirmed: true });
      for (const { task, items, error } of results) {
        const el = $("maint-" + task);
        el.classList.toggle("failed", !!error);
        el.textContent = error || (task === "login" ? `已读取 ${items.length} 项` : "已完成");
        if (task === "login" && !error) {
          $("login-title").textContent = `登录项与后台项目 · ${items.length}`;
          $("login-list").innerHTML = items
            .map(
              (i) =>
                `<div class="login-row"><div><strong>${esc(i.name || i.identifier)}</strong><small>${esc([i.developer, i.kind, i.identifier].filter(Boolean).join(" · "))}</small></div><span class="muted">${esc(i.state || "状态未知")}</span></div>`,
            )
            .join("");
        }
      }
      const errors = results.filter((r) => r.error).length;
      state.textContent = `完成 ${results.length - errors} 项${errors ? ` · ${errors} 项未完成` : ""}`;
    } catch (error) {
      for (const id of ids) $("maint-" + id).textContent = "未确认结果";
      state.textContent = String(error);
    } finally {
      controls.forEach((el) => (el.disabled = false));
    }
  };
  Mac.mount("maintenance", {});
})();
