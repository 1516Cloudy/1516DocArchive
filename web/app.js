"use strict";
const $ = (id) => document.getElementById(id);
const $$ = (selector) => [...document.querySelectorAll(selector)];
const esc = (s) =>
  String(s).replace(
    /[&<>"']/g,
    (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c],
  );
const icon = (name) => `<svg aria-hidden="true"><use href="#${name}"/></svg>`;
const parts = (path) => path.split(/[\\/]/);
const base = (path) => parts(path).at(-1);
const pretty = (path) => path.replace(/^\\\\\?\\/, "");
const size = (n) =>
  n < 1024
    ? n + " B"
    : n < 1048576
      ? (n / 1024).toFixed(1) + " KB"
      : (n / 1048576).toFixed(1) + " MB";
const mode = () => document.querySelector("input[name=mode]:checked").value;
const verb = (m) => (m === "copy" ? "复制" : "移动");
const names = {
  start: "整理文档",
  preview: "预览方案",
  history: "归档记录",
  settings: "规则与模型",
  result: "归档结果",
};
const invoke = (cmd, args) => window.__TAURI__.core.invoke(cmd, args);
let sources = [],
  rules = [],
  model = null,
  plan = null,
  selected = new Set(),
  shown = [],
  timer,
  active = "start";
try {
  rules = JSON.parse(localStorage.getItem("rules") || "[]");
} catch {
  notify("无法读取规则，已使用本地默认分类");
}
function notify(text) {
  clearTimeout(timer);
  $("status").textContent = String(text);
  $("status").hidden = false;
  timer = setTimeout(() => ($("status").hidden = true), 4800);
}
async function task(message, action) {
  if (!$("busy").hidden) return;
  $("busy").querySelector("span").textContent = message;
  $("busy").hidden = false;
  document.querySelector("main").inert = document.querySelector("aside").inert = true;
  try {
    await action();
  } catch (error) {
    notify(error);
  } finally {
    $("busy").hidden = true;
    document.querySelector("main").inert = document.querySelector("aside").inert = false;
  }
}
function confirmAction(title, description, button, edit = null) {
  const dialog = $("modal");
  dialog.querySelector("h2").textContent = title;
  dialog.querySelector("p").textContent = description;
  $("agree").textContent = button;
  $("editor").hidden = !edit;
  $("project").value = edit?.[0] || "";
  $("category").value = edit?.[1] || "";
  dialog.returnValue = "cancel";
  dialog.showModal();
  return new Promise((resolve) => (dialog.onclose = () => resolve(dialog.returnValue === "ok")));
}
function display(page) {
  const previous = active;
  active = page;
  const tab = page === "result" || page === "preview" ? "start" : page;
  for (const button of $$("nav button")) {
    if (button.dataset.page === tab) button.setAttribute("aria-current", "page");
    else button.removeAttribute("aria-current");
  }
  for (const section of $$("main > section"))
    section.hidden = section.id !== (page === "result" ? "history" : page);
  $("title").textContent = names[page];
  const step = ["start", "preview", "result"].indexOf(page);
  $("steps").hidden = step < 0;
  $$("#steps b").forEach((b, i) => (b.className = i === step ? "current" : i < step ? "done" : ""));
  window.scrollTo(0, 0);
  window.Mac?.navigation(previous, page);
}
function go(page) {
  if (page === "history")
    return task("读取归档记录…", async () => {
      const batches = await invoke("history");
      records(batches, false);
    });
  if (page === "settings") fillSettings();
  display(page === "start" && plan ? "preview" : page);
}
$$("nav button").forEach((button) => (button.onclick = () => go(button.dataset.page)));
function ready() {
  $("scan").disabled = !sources.length || !$("destination").value.trim();
}
function changeSources(paths) {
  sources = [...new Set(paths)];
  $("sources").hidden = !sources.length;
  $("empty").hidden = !!sources.length;
  $("source-count").textContent = `已添加 ${sources.length} 项`;
  $("source-list").innerHTML = sources
    .map(
      (p, i) =>
        `<div class="between"><span class="truncate" title="${esc(pretty(p))}">${esc(pretty(p))}</span><button class="icon" data-remove="${i}" aria-label="移除 ${esc(base(p))}">${icon("cross")}</button></div>`,
    )
    .join("");
  ready();
}
$("source-list").onclick = (e) => {
  const remove = e.target.closest("[data-remove]");
  if (remove) changeSources(sources.filter((_, i) => i !== Number(remove.dataset.remove)));
};
$("clear").onclick = () => changeSources([]);
$("destination").oninput = ready;
for (const id of ["pick-files", "pick-folder", "pick-dest"]) {
  $(id).onclick = () =>
    task("等待选择…", async () => {
      const paths = await invoke("pick", { files: id === "pick-files" });
      if (!paths.length) return;
      if (id === "pick-dest") {
        $("destination").value = paths[0];
        ready();
      } else changeSources([...sources, ...paths]);
    });
}
window.__TAURI__?.webview
  .getCurrentWebview()
  .onDragDropEvent(({ payload }) => {
    if (active !== "start" || !$("busy").hidden || $("modal").open) return;
    document.body.classList.toggle("drag", ["enter", "over"].includes(payload.type));
    if (payload.type === "drop") changeSources([...sources, ...payload.paths]);
  })
  .catch(() => notify("拖放暂不可用，请点击选择文件夹"));
$("scan").onclick = async () => {
  if (
    model &&
    !(await confirmAction(
      "使用辅助分类模型",
      `将发送文件名、已有项目名${model.include_excerpt ? "和每份支持文档的前 500 个字符" : ""}至 ${model.base_url}。命中自定义规则的文件不发送。`,
      "继续预览",
    ))
  )
    return;
  task("正在扫描并整理归档方案…", async () => {
    plan = await invoke("preview", {
      sources,
      archive: $("destination").value.trim(),
      rules,
      model,
    });
    selected = new Set(plan.entries.map((_, i) => i));
    $("search").value = "";
    display("preview");
    renderPlan();
  });
};
$("back").onclick = () => {
  plan = null;
  display("start");
};
function outsideFilter() {
  const hidden = selected.size - shown.filter((i) => selected.has(i)).length;
  return hidden > 0 ? `含筛选外 ${hidden} 份` : "";
}
function summary() {
  const count = shown.filter((i) => selected.has(i)).length;
  $("all").checked = shown.length > 0 && count === shown.length;
  $("all").indeterminate = count > 0 && count < shown.length;
  $("all").disabled = !shown.length;
  $("summary").textContent =
    `已选 ${selected.size} / ${plan.entries.length} 份 · ${size([...selected].reduce((s, i) => s + plan.entries[i].size, 0))}`;
  if (outsideFilter()) $("summary").textContent += ` · ${outsideFilter()}`;
  $("execute").disabled = !selected.size;
  $("execute").textContent = `确认${verb(mode())} ${selected.size} 份`;
}
function renderPlan() {
  const q = $("search").value.toLowerCase().trim();
  const groups = new Map();
  shown = [];
  plan.entries.forEach((entry, i) => {
    const [project, category] = parts(entry.target).slice(-3);
    if (q && ![base(entry.source), project, category].some((x) => x.toLowerCase().includes(q)))
      return;
    const group = `${project} / ${category}`;
    if (!groups.has(group)) groups.set(group, []);
    groups.get(group).push(i);
    shown.push(i);
  });
  const conflicts = plan.entries.filter((e) => e.conflict).length;
  $("overview").textContent =
    `${plan.entries.length} 份文件 · ${conflicts} 份重名已编号 · 跳过 ${plan.skipped} 项`;
  $("warnings").hidden = !plan.warnings.length;
  $("warnings").textContent = plan.warnings.join("\n");
  $("groups").innerHTML =
    [...groups]
      .map(
        ([name, indices]) =>
          `<details open><summary>${icon("folder")}${esc(name)}<small>${indices.length} 份</small></summary>${indices
            .map((i) => {
              const e = plan.entries[i],
                filename = esc(base(e.source));
              return `<div class="item"><input type="checkbox" data-index="${i}" aria-label="选择 ${filename}" ${selected.has(i) ? "checked" : ""}><div><strong title="${esc(pretty(e.source))}">${filename}</strong>${e.conflict ? ` <span class="tag">→ ${esc(base(e.target))}</span>` : ""}<small>${esc(e.reason)} · ${size(e.size)}</small><small>${esc(pretty(e.source))}</small></div><button class="icon" data-edit="${i}" title="调整分类" aria-label="调整 ${filename} 的分类">${icon("edit")}</button></div>`;
            })
            .join("")}</details>`,
      )
      .join("") || '<p class="blank">没有匹配的文件</p>';
  summary();
}
$("groups").onchange = (e) => {
  const i = Number(e.target.dataset.index);
  if (e.target.checked) selected.add(i);
  else selected.delete(i);
  summary();
};
$("groups").onclick = async (e) => {
  const button = e.target.closest("[data-edit]");
  if (!button) return;
  const index = Number(button.dataset.edit),
    entry = plan.entries[index];
  if (
    await confirmAction(
      "调整归档位置",
      base(entry.source),
      "应用调整",
      parts(entry.target).slice(-3),
    )
  ) {
    task("检查目标位置…", async () => {
      plan = await invoke("revise", {
        id: plan.id,
        index,
        project: $("project").value.trim(),
        category: $("category").value.trim(),
      });
      renderPlan();
    });
  }
};
$("search").oninput = renderPlan;
$("all").onchange = () => {
  for (const box of $$("#groups input")) {
    const i = Number(box.dataset.index);
    if ($("all").checked) selected.add(i);
    else selected.delete(i);
    box.checked = $("all").checked;
  }
  summary();
};
$("execute").onclick = async () => {
  const action = mode(),
    label = verb(action);
  const note =
    action === "copy"
      ? "原件会保留。副本需要手动清理。"
      : "文件会从原位置移走，可在归档记录中撤销。跨盘文件请改用复制。";
  if (
    !(await confirmAction(
      `${label} ${selected.size} 份文件？`,
      `归档库\n${pretty(plan.archive)}\n\n${outsideFilter() ? outsideFilter() + "，也将一并" + label + "。\n" : ""}${note}`,
      `开始${label}`,
    ))
  )
    return;
  task(`正在${label}…`, async () => {
    const id = plan.id;
    plan = null;
    display("start");
    const batch = await invoke("apply", { id, indices: [...selected], mode: action });
    changeSources([]);
    document.querySelector("[name=mode][value=copy]").checked = true;
    records([batch], true);
  });
};
function records(batches, result) {
  display(result ? "result" : "history");
  if (!batches.length) {
    $("records").innerHTML =
      '<div class="blank"><img src="tidy.webp" alt=""><h2>还没有归档记录</h2><p>归档后可在这里查看每个文件的去向。</p><button id="again" class="primary">整理文档</button></div>';
    return;
  }
  $("records").innerHTML = batches
    .map((batch) => {
      const { items, mode: kind, created_at, id, archive } = batch;
      const errors = items.filter((i) => i.error || i.undo_error).length;
      const undone = items.filter((i) => i.undone).length;
      const canUndo = kind === "move" && items.some((i) => !i.undone && !i.error);
      const title = `${verb(kind)} ${items.length} 份 · ${errors ? `${errors} 份需检查` : "无错误"}${undone ? ` · 已撤销 ${undone} 份` : ""}`;
      return `${result ? `<div class="success">${icon(errors ? "info" : "ok")}<div><h2>${errors ? "请检查未完成的文件" : "归档完成"}</h2><p>${title}</p></div><button id="again">继续整理</button></div>` : ""}
      <details ${result || (batches.length === 1 && errors) ? "open" : ""}><summary>${esc(new Date(created_at).toLocaleString("zh-CN"))}<small>${title}</small></summary>
      <div class="record between"><small>归档库 · ${esc(pretty(archive))}</small>${canUndo ? `<button data-undo="${esc(id)}">撤销移动</button>` : ""}</div>
      ${items.map((i) => `<div class="item"><div><strong>${esc(base(i.source))}</strong><small>${esc(pretty(i.source))}</small><small>→ ${esc(pretty(i.target))}</small>${i.error || i.undo_error ? `<span class="tag">${esc(i.error || i.undo_error)}</span>` : ""}</div><span>${i.error ? "未完成" : i.undone ? "已撤销" : i.undo_error ? "撤销失败" : `已${verb(kind)}`}</span></div>`).join("")}</details>`;
    })
    .join("");
}
$("records").onclick = async (e) => {
  if (e.target.closest("#again")) {
    go("start");
    return;
  }
  const undo = e.target.closest("[data-undo]");
  if (
    undo &&
    (await confirmAction(
      "撤销这批移动？",
      "仅将内容未变的文件放回原处。已占用的原路径不会被覆盖。",
      "撤销移动",
    ))
  ) {
    task("正在核对文件并恢复…", async () => {
      const batch = await invoke("undo", { id: undo.dataset.undo });
      const list = await invoke("history");
      records([batch, ...list.filter((b) => b.id !== batch.id)], false);
      $("records").querySelector("details").open = true;
      notify(
        batch.items.some((i) => i.undo_error) ? "部分文件未恢复，请检查记录" : "已撤销可恢复的移动",
      );
    });
  }
};
function addRule(rule = {}) {
  const row = document.createElement("div");
  row.className = "rule";
  for (const [key, label] of [
    ["keyword", "关键词，如“星河”"],
    ["project", "项目"],
    ["category", "分类"],
  ]) {
    const field = document.createElement("input");
    field.value = rule[key] || "";
    field.placeholder = label;
    field.setAttribute("aria-label", label);
    field.maxLength = 48;
    field.name = key;
    row.append(field);
  }
  const remove = document.createElement("button");
  remove.className = "icon";
  remove.innerHTML = icon("cross");
  remove.setAttribute("aria-label", "删除规则");
  remove.onclick = () => row.remove();
  row.append(remove);
  $("rules").append(row);
}
let modelRequest = 0,
  fetchedModels = [],
  savedModels = [];
const modelSelect = $("model-select");
const fetchModels = $("fetch-models");
const modelStatus = $("model-status");
const modelHint = modelStatus.textContent;
function resetModels() {
  // Responses from the previous address, key or settings session are obsolete.
  modelRequest++;
  fetchedModels = [];
  modelSelect.replaceChildren(new Option("请先获取模型列表", ""));
  modelSelect.disabled = true;
  fetchModels.disabled = !$("endpoint").value.trim();
  fetchModels.textContent = "获取可用模型";
  modelStatus.textContent = modelHint;
  modelStatus.className = "";
}
function syncModelSelection() {
  modelSelect.value = $("model-name").value.trim();
  if (modelSelect.selectedIndex < 0) modelSelect.selectedIndex = 0;
}
function showModels(ids) {
  fetchedModels = ids;
  const prompt = new Option("请选择模型", "");
  prompt.disabled = true;
  const options = document.createDocumentFragment();
  options.append(prompt);
  for (const id of ids) options.append(new Option(id, id));
  modelSelect.replaceChildren(options);
  modelSelect.disabled = false;
  syncModelSelection();
  fetchModels.textContent = "刷新列表";
  modelStatus.textContent = `已获取 ${ids.length} 个模型。选择后会自动填入模型名称。`;
  modelStatus.className = "success-text";
}
$("endpoint").oninput = $("key").oninput = resetModels;
$("model-name").oninput = syncModelSelection;
modelSelect.onchange = () => {
  if (modelSelect.value) $("model-name").value = modelSelect.value;
};
fetchModels.onclick = async () => {
  const baseUrl = $("endpoint").value.trim();
  if (!baseUrl || fetchModels.disabled || $("model").disabled) return;
  resetModels();
  const current = modelRequest;
  fetchModels.disabled = true;
  fetchModels.textContent = "正在获取…";
  modelStatus.textContent = "正在向服务查询模型列表…";
  try {
    const ids = await invoke("list_models", { baseUrl, apiKey: $("key").value.trim() });
    if (current !== modelRequest) return;
    showModels(ids);
  } catch (error) {
    if (current !== modelRequest) return;
    fetchModels.textContent = "重新获取";
    modelStatus.textContent = String(error);
    modelStatus.className = "error";
  } finally {
    if (current === modelRequest) fetchModels.disabled = false;
  }
};
function fillSettings() {
  $("rules").replaceChildren();
  rules.forEach(addRule);
  $("use-model").checked = !!model;
  $("model").disabled = !model;
  $("endpoint").value = model?.base_url || "";
  $("model-name").value = model?.model || "";
  $("key").value = model?.api_key || "";
  $("excerpt").checked = !!model?.include_excerpt;
  resetModels();
  if (savedModels.length) showModels(savedModels);
}
$("add-rule").onclick = () => {
  addRule();
  $("rules").lastElementChild.firstElementChild.focus();
};
$("use-model").onchange = () => {
  $("model").disabled = !$("use-model").checked;
  resetModels();
};
$("save").onclick = () => {
  const rows = $$(".rule").map((row) =>
    Object.fromEntries(
      [...row.querySelectorAll("input")].map((input) => [input.name, input.value.trim()]),
    ),
  );
  if (rows.some((row) => Object.values(row).some((value) => !value)))
    return notify("请补全每条规则的关键词、项目和分类");
  const next = $("use-model").checked
    ? {
        base_url: $("endpoint").value.trim(),
        model: $("model-name").value.trim(),
        api_key: $("key").value.trim(),
        include_excerpt: $("excerpt").checked,
      }
    : null;
  if (next && (!next.base_url || !next.model)) return notify("请填写服务地址和模型名称");
  try {
    localStorage.setItem("rules", JSON.stringify(rows));
  } catch {
    return notify("规则保存失败，请检查本机存储空间");
  }
  model = next;
  savedModels = next ? fetchedModels : [];
  rules = rows;
  plan = null;
  $("key").value = "";
  $("privacy-title").textContent = model ? "模型辅助" : "本地模式";
  $("privacy-note").textContent = model ? "预览前将确认发送范围" : "文件在这台电脑上处理";
  go("start");
  notify("设置已保存，下次预览时生效");
};
