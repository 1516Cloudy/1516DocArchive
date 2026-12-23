#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use doc_archive::{
    classify::{self, Model, Rule},
    operations::{self, Batch},
    planner::{self, Plan},
    state_dir, Mode,
};
use std::{path::PathBuf, sync::Mutex};
use tauri::{async_runtime, Manager, State};

#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "macos")]
#[tauri::command]
async fn mac_tools(
    action: String,
    args: serde_json::Value,
    archive: Option<PathBuf>,
) -> Result<serde_json::Value, String> {
    async_runtime::spawn_blocking(move || {
        macos::prepare_exclusions(&action, archive.as_deref())?;
        macos::handle(&action, &args)
    })
    .await
    .map_err(|_| "Mac 工具任务中断，请重试".to_string())?
}

type Session = Mutex<Option<Plan>>;

async fn work<T: Send + 'static>(
    job: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    async_runtime::spawn_blocking(job)
        .await
        .map_err(|_| "任务中断，请检查归档记录".to_string())?
}

#[tauri::command]
async fn pick(files: bool) -> Result<Vec<PathBuf>, String> {
    let dialog = rfd::AsyncFileDialog::new();
    let selected = if files {
        dialog.pick_files().await.unwrap_or_default()
    } else {
        dialog.pick_folder().await.into_iter().collect()
    };
    Ok(selected.into_iter().map(|f| f.path().to_owned()).collect())
}

#[tauri::command]
async fn list_models(base_url: String, api_key: String) -> Result<Vec<String>, String> {
    work(move || classify::list_models(&base_url, &api_key).map_err(str::to_owned)).await
}

#[tauri::command]
async fn preview(
    session: State<'_, Session>,
    sources: Vec<PathBuf>,
    archive: PathBuf,
    rules: Vec<Rule>,
    model: Option<Model>,
) -> Result<Plan, String> {
    let plan = work(move || {
        let plan = planner::preview(&sources, &archive, &rules, model.as_ref())?;
        #[cfg(target_os = "macos")]
        macos::protect_archive(&plan.archive);
        Ok(plan)
    })
    .await?;
    *session.lock().map_err(|_| "请重启应用")? = Some(plan.clone());
    Ok(plan)
}

const STALE: &str = "预览已过期，请重新扫描";
#[tauri::command]
fn revise(
    session: State<'_, Session>,
    id: String,
    index: usize,
    project: String,
    category: String,
) -> Result<Plan, String> {
    let mut guard = session.lock().map_err(|_| "请重启应用")?;
    let plan = guard.as_mut().filter(|p| p.id == id).ok_or(STALE)?;
    plan.revise(index, &project, &category)?;
    Ok(plan.clone())
}

// The UI selects indices. Only Rust's current snapshot supplies file paths.
#[tauri::command]
async fn apply(
    session: State<'_, Session>,
    id: String,
    indices: Vec<usize>,
    mode: Mode,
) -> Result<Batch, String> {
    let (entries, archive) = {
        let mut guard = session.lock().map_err(|_| "请重启应用")?;
        let plan = guard.as_ref().filter(|p| p.id == id).ok_or(STALE)?;
        let selected = plan.selected(&indices)?;
        let archive = plan.archive.clone();
        *guard = None;
        (selected, archive)
    };
    work(move || operations::apply(&entries, mode, &archive, &state_dir()?)).await
}

#[tauri::command]
async fn history() -> Result<Vec<Batch>, String> {
    work(|| operations::history(&state_dir()?)).await
}

#[tauri::command]
async fn undo(id: String) -> Result<Batch, String> {
    work(move || operations::undo(&id, &state_dir()?)).await
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .manage(Session::default())
        .invoke_handler(tauri::generate_handler![
            pick,
            list_models,
            preview,
            revise,
            apply,
            history,
            undo,
            #[cfg(target_os = "macos")]
            mac_tools
        ])
        .run(tauri::generate_context!())
        .expect("1516归档助手启动失败");
}
