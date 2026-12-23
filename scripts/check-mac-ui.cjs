// Optional offline UI smoke test with mocked IPC. No files, network or devices are modified.
const { chromium, webkit } = require("playwright");
const assert = require("node:assert/strict");
const path = require("node:path");
const web = path.resolve(__dirname, "../web");
const config = require("../desktop/tauri.conf.json");
function mock(platform) {
  Object.defineProperty(navigator, "platform", { value: platform });
  window.calls = [];
  let scanning = false;
  const gb = 1024 ** 3,
    space = [512 * gb, 104 * gb];
  const children = [
    "用户文档",
    "应用程序",
    "资源库",
    "照片",
    "下载",
    "素材备份.zip",
    "演示.mov",
    "系统",
    "其他文件",
  ].map((name, i) => ({
    name,
    node: i + 1,
    path: "/" + name,
    bytes: [128, 78, 57, 44, 35, 26, 21, 16, 3][i] * gb,
    dir: i !== 5 && i !== 6,
    kind: i === 5 ? 4 : i === 6 ? 2 : 8,
  }));
  const root = { name: "/", node: 0, dir: true, bytes: 408 * gb, path: "/", kind: 8 };
  const file = {
    name: "示例<2026>.cache",
    path: "/用户文档/示例<2026>.cache",
    node: 15,
    bytes: 128 * gb,
    dir: false,
    kind: 6,
  };
  window.__TAURI__ = {
    webview: { getCurrentWebview: () => ({ onDragDropEvent: async () => {} }) },
    core: {
      invoke: async (cmd, request) => {
        if (cmd === "pick") return ["/示例"];
        const { action, args } = request;
        window.calls.push(action);
        switch (action) {
          case "disk.space":
            return space;
          case "disk.start":
            scanning = args.path !== "/";
            return { space, id: "scan" };
          case "disk.page":
            return {
              status: scanning ? "running" : "done",
              count: 834691,
              message: "",
              links: 0,
              volumes: 0,
              errors: 1,
              denied: ["/无权限"],
              trail: args.node ? [root, children[0]] : [root],
              page: 0,
              pages: 1,
              total: args.node ? 1 : children.length,
              children: args.node ? [file] : children,
              files: [file],
              directories: children.filter((item) => item.dir),
              types: [
                ["文档", 123],
                ["图片", 234],
              ],
            };
          case "disk.cancel":
            scanning = false;
            return;
          case "disk.clear":
            return;
          case "maintenance.run":
            return [
              { task: "quicklook", items: [] },
              { task: "thumbnails", error: "执行失败" },
              {
                task: "login",
                items: [{ name: "示例 <App>", developer: "Example", state: "已启用" }],
              },
            ];
          case "applications.list":
            return {
              apps: [
                {
                  id: "sample",
                  name: "示例应用",
                  path: "/Applications/Example.app",
                  bundle: "com.example.App",
                  source: "Electron",
                  version: "1.0.0",
                  checkable: true,
                },
              ],
              skipped: 0,
            };
          case "applications.details":
            return [{ id: "sample", bytes: gb }];
          case "cleaner.scan":
            return {
              snapshot: "test",
              count: 1,
              visited: 2,
              bytes: file.bytes,
              groups: { cache: { bytes: file.bytes } },
              space,
              running: [],
              skipped: { links: 0, protected: 1, access: 0, active: 0 },
            };
          case "cleaner.page":
            return {
              page: 0,
              pages: 1,
              count: 1,
              bytes: file.bytes,
              rows: [
                {
                  ...file,
                  id: 0,
                  title: "示例缓存",
                  reason: "已超过七天",
                  modified: 1700000000,
                  group: "cache",
                  size: file.bytes,
                },
              ],
            };
          case "metrics.sample":
            return {
              cores: 10,
              thermal: 0,
              pressure: 1,
              total: 16 * gb,
              used: 11 * gb,
              user: 15,
              system: 5,
              network: { rx: 32 * gb, tx: 4 * gb, down: 20000, up: 3456 },
              gpu: { load: 9, unified: true },
              sensors: {
                cpu: 48,
                gpu: 39,
                fans: [{ mode: 0, index: 0, rpm: 2900, min: 1000, max: 6000, target: 2900 }],
              },
              control: { state: "unverified" },
            };
          default:
            throw Error("Unexpected operation " + action);
        }
      },
    },
  };
}
async function check(browser, platform, width, height) {
  const page = await browser.newPage({
    viewport: { width, height },
    locale: "zh-CN",
    deviceScaleFactor: width > 1000 ? 2 : 1,
  });
  page.setDefaultTimeout(5000);
  const errors = [];
  page.on("pageerror", (err) => errors.push(String(err)));
  page.on("console", (msg) => {
    if (msg.type() === "error") errors.push(msg.text());
  });
  await page.route("**/*", (r) => {
    const url = new URL(r.request().url());
    if (
      url.origin !== "http://127.0.0.1:49321" ||
      !/^\/[a-z]+\.(js|css|html|webp)$/.test(url.pathname)
    )
      return r.abort();
    return r.fulfill({
      path: path.join(web, url.pathname),
      headers: { "Content-Security-Policy": config.app.security.csp },
    });
  });
  await page.addInitScript(mock, platform);
  await page.goto("http://127.0.0.1:49321/index.html");
  const $ = (selector) => page.locator(selector),
    click = (selector) => $(selector).click();
  const go = (name) => click(`[data-page=${name}]`);
  const checkLayout = async (name) => {
    const layout = await page.evaluate(() => [
      document.documentElement.scrollWidth,
      document.querySelector("nav").scrollHeight - document.querySelector("nav").clientHeight,
    ]);
    assert(layout[0] <= width && layout[1] <= 1, `${name} overflow at ${width}: ${layout}`);
    // WebKit injects an inline stylesheet during screenshots. Keep the
    // app's strict CSP and console assertions in both engines.
    if (process.env.QA_DIR && browser.browserType() === chromium) {
      await page.mouse.move(width - 2, 1);
      await page.evaluate(() =>
        Promise.all(
          document
            .getAnimations()
            .filter((animation) => animation instanceof CSSTransition)
            .map((animation) => animation.finished.catch(() => {})),
        ),
      );
      await page.screenshot({
        caret: "initial",
        path: path.join(process.env.QA_DIR, `${browser.browserType().name()}-${width}-${name}.png`),
      });
    }
  };
  assert(await $("#start").isVisible());
  if (platform === "Win32") {
    assert.equal(await $("nav button").count(), 3);
    assert.equal(await page.evaluate(() => typeof window.Mac), "undefined");
  } else {
    await page.waitForFunction(() => document.querySelectorAll("nav button:enabled").length === 8);
    await go("maintenance");
    assert(await $("#maint-run").isDisabled());
    await click("#maint-all");
    await click("#maint-run");
    await click("#modal [value=cancel]");
    assert.deepEqual(await page.evaluate(() => window.calls), []);
    await click("#maint-run");
    await click("#agree");
    await $(".login-row").waitFor();
    assert.match(await $(".login-row").innerText(), /<App>/);
    assert.match(await $("#maint-state").innerText(), /1 项未完成/);
    await checkLayout("maintenance");
    await go("disk");
    await click("#disk-root");
    await $("#disk-map").waitFor();
    await checkLayout("disk");
    await $("#disk-map").click({ position: { x: 20, y: 20 } });
    await $('[data-entry="15"]').waitFor();
    await click('[data-dir="0"]');
    await $('[data-entry="1"]').waitFor();
    await click("[data-mode=types]");
    assert.equal(await $("#disk-list .disk-entry").count(), 2);
    await click("[data-mode=files]");
    await click('[data-entry="15"]');
    await click("#disk-clean");
    assert.match(await $("#clean-scope").innerText(), /<2026>/);
    await click("#clean-scan");
    await click('[data-detail="0"]');
    await click("#clean-preview .primary");
    assert(await $("#clean-apply").isDisabled());
    await click("#clean-all");
    await click("#clean-apply");
    await click("#modal [value=cancel]");
    await checkLayout("cleaner");
    await go("disk");
    await click("#disk-pick");
    await click("#disk-stop");
    await click("#disk-clear");
    await $("#disk-intro").waitFor();
    await go("applications");
    await $("[data-do=check]").waitFor();
    await checkLayout("applications");
    await click("[data-do=check]");
    await click("#modal [value=cancel]");
    await go("metrics");
    await $("#met-clock.live").waitFor();
    assert.equal(await $("#met-control").innerText(), "只读");
    assert(await $("#met-manual").isHidden());
    await checkLayout("metrics");
    await go("start");
    const calls = await page.evaluate(() => window.calls);
    assert(
      !calls.some((x) => ["cleaner.apply", "applications.check", "metrics.setFan"].includes(x)),
    );
    assert(calls.includes("disk.cancel") && calls.includes("disk.clear"));
    // The destination is part of the exclusion set even before a preview.
    // Two overlapping writes must keep the input locked until both finish.
    const locks = await page.evaluate(async () => {
      const input = document.getElementById("destination");
      input.value = "/示例/归档库";
      const pick = document.getElementById("pick-dest");
      const original = window.__TAURI__.core.invoke;
      const pending = [];
      window.__TAURI__.core.invoke = (cmd, request) =>
        new Promise((resolve, reject) => pending.push({ request, resolve, reject }));
      try {
        const cleanup = Mac.call("cleaner.apply");
        const remove = Mac.call("applications.uninstall").catch(() => {});
        const state = () => [input.disabled, pick.disabled];
        const results = [pending.map((p) => p.request.archive), state()];
        pending[0].resolve();
        await cleanup;
        results.push(state());
        pending[1].reject("cancelled");
        await remove;
        return [...results, state()];
      } finally {
        window.__TAURI__.core.invoke = original;
      }
    });
    assert.deepEqual(locks, [
      ["/示例/归档库", "/示例/归档库"],
      [true, true],
      [true, true],
      [false, false],
    ]);
  }
  assert.deepEqual(errors, []);
  await page.close();
  console.log("PASS", browser.browserType().name(), platform, width, height);
}
(async () => {
  for (const engine of [chromium, webkit]) {
    const browser = await engine.launch({
      headless: true,
      executablePath: process.env[engine.name().toUpperCase() + "_BINARY"],
    });
    try {
      await check(browser, "Win32", 850, 630);
      for (const [w, h] of [
        [1160, 780],
        [850, 630],
      ])
        await check(browser, "MacIntel", w, h);
    } finally {
      await browser.close();
    }
  }
})().catch((err) => {
  console.error(err);
  process.exitCode = 1;
});
