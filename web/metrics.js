"use strict";
(() => {
  const root = $("metrics");
  const cards = [
    ["cpu", "CPU", "M5 5h14v14H5zM9 9h6v6H9zM9 2v3m6-3v3M9 19v3m6-3v3M2 9h3m-3 6h3M19 9h3m-3 6h3"],
    ["ram", "内存", "M2 6h20v11H2zM6 10v3m4-3v3m4-3v3m4-3v3M6 17v3m4-3v3m4-3v3m4-3v3"],
    ["gpu", "GPU", "M2 4h20v13H2zM8 21h8m-4-4v4M6 13l4-4 3 3 5-5"],
    ["net", "网络", "M7 3v17m-5-5 5 5 5-5M17 21V4m-5 5 5-5 5 5"],
    ["battery", "电池", "M2 6h17v12H2zM22 10v4M6 10v4m4-4v4m4-4v4"],
    ["temp", "温度", "M9 14V5a3 3 0 0 1 6 0v9a5 5 0 1 1-6 0Zm3-5v9m6-12h3m-3 4h2"],
  ];
  const fanPath =
    "M10 9C4 3 13 0 17 4c1 3-3 5-3 6m1 2c8-2 9 7 3 9-3 0-4-5-5-6m-3 0c-2 8-10 4-8-2 1-3 5-1 7-2m6 1a3 3 0 1 1-6 0 3 3 0 0 1 6 0Z";
  const glyph = (path) => `<svg viewBox="0 0 24 24" aria-hidden="true"><path d="${path}"/></svg>`;
  root.innerHTML = `
    <div class="met-bar"><span id="met-clock" role="status">正在读取系统状态…</span><span>最近 60 秒 · 每秒更新</span></div>
    <div class="met-grid">${cards
      .map(
        ([id, title, path]) => `
      <article id="met-${id}">
        <div class="met-title"><h3>${glyph(path)}${title}</h3><span></span></div>
        <div class="met-value">—</div>
        <svg class="met-graph" viewBox="0 0 320 62" preserveAspectRatio="none" role="img" aria-label="${title}最近 60 秒走势图">
          <defs><linearGradient id="met-fill-${id}" x1="0%" y1="0%" x2="0%" y2="100%"><stop offset="0" stop-color="currentColor" stop-opacity=".22"/><stop offset="100%" stop-color="currentColor" stop-opacity=".02"/></linearGradient></defs>
          <path class="met-lines" d="M0 6H320 M0 31H320 M0 57H320 M80 6V57 M160 6V57 M240 6V57"/>
          <g></g>
        </svg>
        <div class="met-info"><p>正在采样…</p></div>
      </article>`,
      )
      .join("")}</div>
    <div class="met-vent"><div class="met-title"><h3>${glyph(fanPath)}风扇</h3><span id="met-control"></span></div>
      <div id="met-fans"></div><p id="met-note"></p>
      <div id="met-tools" hidden>
        <button id="met-authorize" hidden>授权调速服务</button>
        <div id="met-manual" hidden>
          <select aria-label="选择风扇" id="met-index"></select>
          <label>目标转速 <input id="met-rpm" type="number" step="1" inputmode="numeric" /> RPM</label>
          <button class="primary" id="met-start">调速 10 分钟</button>
        </div>
        <button id="met-restore" hidden>立即恢复系统控制</button>
      </div>
    </div>`;

  let history = [],
    running = false,
    busy = false,
    pending = false,
    timer,
    session = 0;
  let data = null,
    manual = false,
    controlsKey = "";
  const valid = Number.isFinite;
  const pct = (v) => (valid(v) ? `${v.toFixed(1)}%` : "—");
  const deg = (v) => (valid(v) ? `${v.toFixed(1)} °C` : "—");
  const rate = (v) => (valid(v) ? `${Mac.bytes(v)}/s` : "—");
  const num = (v, digits = 1) => (valid(v) ? v.toFixed(digits) : "—");
  const small = (n, unit) => (n === "—" ? "—" : `${esc(n)}<small>${esc(unit)}</small>`);
  const card = (id, label, value, line1, line2) => {
    const el = $("met-" + id);
    el.querySelector(".met-title span").textContent = label;
    el.querySelector(".met-value").innerHTML = value;
    el.querySelector(".met-info").innerHTML = `<p>${esc(line1)}</p><p>${esc(line2)}</p>`;
  };
  const series = (s) => {
    const t = s.sensors || {},
      battery = t.battery ?? s.battery?.temp;
    return {
      cpu: [s.user + s.system],
      ram: [(100 * s.used) / s.total],
      gpu: [s.gpu?.load],
      net: [s.network?.down, s.network?.up],
      battery: [s.battery?.level],
      temp: [t.cpu, t.gpu, battery],
    };
  };
  function graphs(now) {
    history = history.filter((h) => now - h.at <= 60000 && now >= h.at);
    for (const [id, title] of cards) {
      const values = history.flatMap((h) => h.values[id]).filter(valid);
      const peak = Math.max(0, ...values);
      const ceiling =
        id === "net" ? Math.max(1, peak * 1.1) : Math.max(10, Math.ceil(peak / 10) * 10);
      const layers = [];
      for (let i = 0; i < (history.at(-1)?.values[id].length || 0); i++) {
        let points = [],
          last = 0;
        const segment = () => {
          if (!points.length) return;
          const [firstX] = points[0],
            [x, y] = points.at(-1);
          const path = "M" + points.map((p) => p.join(" ")).join(" L");
          if (!i && points.length > 1)
            layers.push(
              `<path d="${path}L${x} 59L${firstX} 59Z" fill="url(#met-fill-${id})" stroke="none"/>`,
            );
          layers.push(
            `<g class="met-line-${i}">${points.length > 1 ? `<path vector-effect="non-scaling-stroke" d="${path}"/>` : ""}<circle cx="${x}" cy="${y}" r="2.5" fill="currentColor" stroke="none"/></g>`,
          );
          points = [];
        };
        for (const h of history) {
          const value = h.values[id][i];
          if (!valid(value) || h.at - last > 1800) segment();
          if (valid(value))
            points.push([
              (3 + 314 * (1 - (now - h.at) / 60000)).toFixed(1),
              (57 - (51 * value) / ceiling).toFixed(1),
            ]);
          last = h.at;
        }
        segment();
      }
      const graph = $("met-" + id).querySelector(".met-graph");
      graph.querySelector("g").innerHTML = layers.join("");
      graph.setAttribute(
        "aria-label",
        `${title}，最近 60 秒，${values.length ? `最高 ${id === "net" ? rate(peak) : id === "temp" ? deg(peak) : pct(peak)}` : "暂无读数"}`,
      );
    }
  }
  function draw(s) {
    data = s;
    const now = Date.now(),
      values = series(s);
    history.push({ at: now, values });
    const { gpu: g = {}, network: n = {}, battery: b, sensors: t = {} } = s;
    const thermal = ["正常", "温热", "较热", "过热"][s.thermal] || "未知";
    const pressure = { 1: "正常", 2: "偏高", 4: "紧张" }[s.pressure] || "未知";
    const clock = $("met-clock");
    clock.className = "live";
    clock.textContent = `实时采样 · ${new Date().toLocaleTimeString("zh-CN", { hour12: false })}`;
    card(
      "cpu",
      `${s.cores} 核`,
      small(num(values.cpu[0]), "%"),
      `用户 ${pct(s.user)}　系统 ${pct(s.system)}`,
      `系统热状态 ${thermal}`,
    );
    card(
      "ram",
      `压力${pressure}`,
      small(num(values.ram[0]), "%"),
      `已用 ${Mac.bytes(s.used)}　可用 ${Mac.bytes(s.total - s.used)}`,
      `总容量 ${Mac.bytes(s.total)}`,
    );
    card(
      "gpu",
      g.unified ? "统一内存" : "图形处理器",
      valid(g.load) ? small(num(g.load), "%") : small("—", "负载不可用"),
      g.name || "无法读取 GPU 型号",
      valid(g.allocated)
        ? `${g.unified ? "图形内存" : "显存"}占用 ${Mac.bytes(g.allocated)}`
        : "显存占用不可用",
    );
    const [down, unit] = rate(n.down).split(" ");
    card(
      "net",
      "以太网 / Wi-Fi",
      small(`↓ ${down}`, unit || ""),
      `↑ 上传 ${rate(n.up)}`,
      `累计 ↓ ${Mac.bytes(n.rx)}　↑ ${Mac.bytes(n.tx)}`,
    );
    if (b)
      card(
        "battery",
        b.charging ? "充电中" : b.ac ? "已接电源" : "电池供电",
        small(num(b.level, 0), "%"),
        `健康度 ${valid(b.health) ? Math.round(b.health) + "%" : "不可用"}`,
        `循环次数 ${b.cycles ?? "不可用"}`,
      );
    else card("battery", "不可用", "—", "未检测到内置电池", "电池数据不可用");
    const k = values.temp.findIndex(valid);
    card(
      "temp",
      ["CPU 峰值", "GPU 峰值", "电池"][k] || "不可用",
      k < 0 ? "—" : small(num(values.temp[k]), "°C"),
      `CPU ${deg(t.cpu)}　GPU ${deg(t.gpu)}`,
      `电池 ${deg(values.temp[2])}`,
    );
    graphs(now);
    fans(s);
  }
  function range() {
    const fan = data?.sensors?.fans?.[Number($("met-index").value)];
    if (!fan) return;
    const field = $("met-rpm");
    field.min = fan.min;
    field.max = fan.max;
    field.value = Math.max(fan.min, Math.min(fan.max, fan.target || fan.rpm || fan.min));
  }
  $("met-index").onchange = range;
  function fans(s) {
    const list = s.sensors?.fans,
      control = s.control || {},
      state = control.state;
    const mode = (fan) => (fan.mode === 0 ? "系统自动" : fan.mode === 1 ? "手动" : "模式未知");
    $("met-fans").innerHTML =
      list
        ?.map(
          (f) =>
            `<div class="met-fan"><div><span>风扇 ${f.index + 1}</span><b>${valid(f.rpm) ? `${f.rpm} RPM` : "无读数"}</b><small>${mode(f)}</small></div><p>目标 ${f.target ?? "—"}　范围 ${f.min ?? "—"} – ${f.max ?? "—"} RPM</p></div>`,
        )
        .join("") || "";
    const usable =
      list?.filter((f) => f.mode === 0 && f.min > 0 && f.max > f.min && valid(f.rpm)) || [];
    const active = state === "active",
      unknown = state === "unknown";
    manual = active || unknown;
    const options = usable
      .map((f) => `<option value="${f.index}">风扇 ${f.index + 1}</option>`)
      .join("");
    if (controlsKey !== options) {
      controlsKey = options;
      $("met-index").innerHTML = options;
      range();
    }
    const notes = {
      unverified: "此机型与系统版本尚未验证手动调速，仅显示读数。",
      absent: "未包含已签名的调速服务，仅显示读数。",
      disabled: "启用手动调速需要管理员授权。",
      approval: "请在系统设置的「登录项与扩展」中批准调速服务。",
      ready: usable.length
        ? "每次调速最多 10 分钟。离开页面或温度过高时恢复系统控制。"
        : "当前风扇未提供可用的自动模式和安全范围。",
      active: `${Math.ceil(control.seconds / 60)} 分钟内恢复系统控制。离开页面或温度过高时提前恢复。`,
      unknown: control.message || "未能确认系统控制，请检查风扇状态。",
    };
    $("met-note").textContent =
      !manual && !list?.length
        ? list
          ? "这台 Mac 未检测到风扇。"
          : "无法读取风扇传感器。"
        : notes[state] || "调速服务不可用。";
    $("met-note").classList.toggle("caution", unknown);
    $("met-control").textContent = active
      ? "手动调速"
      : unknown
        ? "待确认"
        : state === "ready" && usable.length
          ? "可调速"
          : "只读";
    $("met-authorize").hidden = state !== "disabled" || !usable.length;
    $("met-manual").hidden = state !== "ready" || !usable.length;
    $("met-restore").hidden = !manual;
    $("met-tools").hidden = !manual && $("met-authorize").hidden && $("met-manual").hidden;
  }
  async function operate(action) {
    if (pending) return;
    const token = session;
    pending = true;
    const args = { confirmed: true };
    try {
      if (
        action === "authorize" &&
        !(await confirmAction(
          "授权调速服务？",
          "将向 macOS 注册后台调速服务，需管理员在系统设置中批准。授权不会立即改变风扇转速。",
          "注册服务",
        ))
      )
        return;
      if (action === "setFan") {
        args.index = Number($("met-index").value);
        args.rpm = $("met-rpm").valueAsNumber;
        const f = data.sensors.fans[args.index];
        if (!Number.isInteger(args.rpm) || args.rpm < f.min || args.rpm > f.max)
          return notify(`转速须为 ${f.min} 到 ${f.max} 之间的整数`);
        if (
          !(await confirmAction(
            "确认手动调速？",
            `风扇 ${f.index + 1} 将设为 ${args.rpm} RPM，最长 10 分钟。较低的转速可能导致过热。离开本页、服务失联或休眠时将尝试恢复系统控制。`,
            "开始调速",
          ))
        )
          return;
      }
      if (token !== session || !running) return;
      const response = await Mac.call("metrics." + action, args);
      if (response.state === "active" && (token !== session || !running)) {
        await Mac.call("metrics.restore");
        return;
      }
      if (response.state === "unknown") notify(response.message);
      else if (action === "restore" && response.state === "ready") notify("已回读确认恢复系统控制");
      if (data && token === session) fans({ ...data, control: response });
    } catch (error) {
      notify(error);
    } finally {
      pending = false;
    }
  }
  $("met-authorize").onclick = () => operate("authorize");
  $("met-start").onclick = () => operate("setFan");
  $("met-restore").onclick = () => operate("restore");
  async function sample() {
    if (!running || busy || document.hidden) return;
    const token = session;
    busy = true;
    try {
      const s = await Mac.call("metrics.sample");
      if (running && token === session) draw(s);
    } catch {
      if (token === session) {
        $("met-clock").className = "caution";
        $("met-clock").textContent = "读取失败，保留上次读数";
        $("met-manual").hidden = true;
        graphs(Date.now());
      }
    } finally {
      busy = false;
    }
  }
  function release() {
    if (!manual) return;
    Mac.call("metrics.restore")
      .then((r) => {
        if (r.state === "unknown") notify(r.message);
      })
      .catch(notify);
  }
  document.addEventListener("visibilitychange", () => {
    if (running) document.hidden ? release() : sample();
  });
  Mac.mount("metrics", {
    enter() {
      if (running) return;
      running = true;
      session++;
      $("met-manual").hidden = true;
      sample();
      timer = setInterval(sample, 1000);
    },
    leave() {
      running = false;
      session++;
      clearInterval(timer);
      release();
    },
  });
})();
