"use strict";
// Mac code and page-specific styles never load in the Windows WebView.
if (navigator.platform.startsWith("Mac") && window.__TAURI__) {
  const pages = {
    cleaner: ["智能清理", "M9 11 19 2l3 3-10 10 M5 12l4-1 4 4-1 5-9 2 3-5-4 1Z"],
    applications: ["软件管理", "M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM14 14h7v7h-7z"],
    maintenance: ["系统优化", "m13 2-10 12h8l-1 8 11-13h-9Z"],
    disk: ["磁盘分析", "M3 4h18v16H3zM11 4v16M11 12h10M16 12v8"],
    metrics: ["状态仪表盘", "M2 13h5l3-10 4 18 3-8h5"],
  };
  const hooks = new Map();
  const navigation = document.querySelector("nav"),
    content = document.querySelector("main");
  const needsExclusions = new Set([
    "cleaner.project",
    "cleaner.scan",
    "cleaner.apply",
    "applications.list",
    "applications.preview",
    "applications.install",
    "applications.uninstall",
  ]);
  const writes = new Set(["cleaner.apply", "applications.install", "applications.uninstall"]);
  let activeWrites = 0;
  const call = async (action, args = {}) => {
    const archive = needsExclusions.has(action) ? $("destination").value.trim() : null;
    const request = { action, args, archive };
    if (!writes.has(action)) return invoke("mac_tools", request);
    // Keep the exclusion consistent even if the user navigates back to Start.
    activeWrites++;
    $("destination").disabled = $("pick-dest").disabled = true;
    try {
      return await invoke("mac_tools", request);
    } finally {
      if (--activeWrites === 0) $("destination").disabled = $("pick-dest").disabled = false;
    }
  };
  const bytes = (n) => {
    if (!Number.isFinite(n) || n < 0) return "—";
    const power = Math.min(5, Math.max(0, Math.floor(Math.log(n || 1) / Math.log(1024))));
    return `${(n / 1024 ** power).toFixed(power ? 1 : 0)} ${["B", "KB", "MB", "GB", "TB", "PB"][power]}`;
  };
  const hook = (name, event) => {
    try {
      Promise.resolve(hooks.get(name)?.[event]?.()).catch(notify);
    } catch (error) {
      notify(error);
    }
  };
  window.Mac = {
    call,
    bytes,
    go,
    mount(name, lifecycle) {
      hooks.set(name, lifecycle);
      navigation.querySelector(`[data-page="${name}"]`).disabled = false;
    },
    navigation(previous, page) {
      if (previous === page) return;
      hook(previous, "leave");
      hook(page, "enter");
    },
  };
  document.body.classList.add("mac");
  const stylesheet = (name) => {
    const link = document.createElement("link");
    link.rel = "stylesheet";
    link.href = `${name}.css`;
    document.head.append(link);
  };
  stylesheet("mac");
  navigation.insertAdjacentHTML("beforeend", '<span class="mac-section-label">Mac 工具</span>');
  for (const [name, [label, path]] of Object.entries(pages)) {
    names[name] = label;
    const section = document.createElement("section");
    section.id = name;
    section.hidden = true;
    section.className = "mac-page";
    content.append(section);
    const button = document.createElement("button");
    button.dataset.page = name;
    button.disabled = true;
    button.innerHTML = `<svg viewBox="0 0 24 24" aria-hidden="true"><path d="${path}" /></svg>${label}`;
    button.onclick = () => go(name);
    navigation.append(button);
    if (name !== "maintenance") stylesheet(name);
    const script = document.createElement("script");
    script.src = `${name}.js`;
    script.onerror = () => notify(`${label}组件加载失败，请重新打开应用`);
    document.head.append(script);
  }
}
