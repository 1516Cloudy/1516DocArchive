use doc_archive::{operations, planner, state_dir, Mode};
use std::{env, path::PathBuf, process::ExitCode};

const HELP: &str = "1516归档助手 · 命令行（仅本地规则）
  doc-archive preview <来源> <归档库>
  doc-archive copy <来源> <归档库> --confirm
  doc-archive move <来源> <归档库> --confirm
  doc-archive history
  doc-archive undo <批次编号> --confirm

归档库须已存在。copy 和 move 会重新扫描。要执行逐项确认的方案，请使用桌面版。";

fn output(value: &impl serde::Serialize) -> Result<(), String> {
    println!(
        "{}",
        serde_json::to_string_pretty(value).map_err(|e| e.to_string())?
    );
    Ok(())
}

fn report(batch: operations::Batch) -> Result<(), String> {
    output(&batch)?;
    if batch
        .items
        .iter()
        .any(|i| i.error.is_some() || i.undo_error.is_some())
    {
        return Err("批次含未完成项目，请查看每项结果".into());
    }
    Ok(())
}

fn run() -> Result<(), String> {
    let a: Vec<_> = env::args().skip(1).collect();
    let cmd = a.first().map(String::as_str).unwrap_or("--help");
    match (cmd, a.len()) {
        ("--help" | "-h", _) => {
            println!("{HELP}");
            Ok(())
        }
        ("history", 1) => output(&operations::history(&state_dir()?)?),
        ("undo", 3) if a[2] == "--confirm" => report(operations::undo(&a[1], &state_dir()?)?),
        ("preview", 3) | ("copy" | "move", 4) if cmd == "preview" || a[3] == "--confirm" => {
            let plan = planner::preview(&[PathBuf::from(&a[1])], a[2].as_ref(), &[], None)?;
            if cmd == "preview" {
                return output(&plan);
            }
            for warning in &plan.warnings {
                eprintln!("{warning}");
            }
            let mode = if cmd == "copy" {
                Mode::Copy
            } else {
                Mode::Move
            };
            report(operations::apply(
                &plan.entries,
                mode,
                &plan.archive,
                &state_dir()?,
            )?)
        }
        _ => Err(HELP.into()),
    }
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
