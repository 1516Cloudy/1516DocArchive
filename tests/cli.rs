//! Run the CLI in an isolated home, including its persistent history.
#![cfg(unix)]

use serde_json::Value;
use std::{fs, process::Command};
use tempfile::tempdir;

#[test]
fn commands_require_confirmation_and_share_history_across_processes() {
    let home = tempdir().unwrap();
    let root = home.path().canonicalize().unwrap();
    fs::create_dir(root.join("收件箱")).unwrap();
    fs::create_dir(root.join("归档库")).unwrap();
    let source = root.join("收件箱/【青禾】例会.txt");
    let target = root.join("归档库/青禾/会议纪要/【青禾】例会.txt");
    fs::write(&source, "本周事项").unwrap();
    let run = |args: &[&str], success: bool| {
        let out = Command::new(env!("CARGO_BIN_EXE_doc-archive"))
            .current_dir(&root)
            .env("HOME", &root)
            .env("XDG_DATA_HOME", root.join("data"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.success(), success, "{out:?}");
        if success {
            serde_json::from_slice::<Value>(&out.stdout).unwrap()
        } else {
            Value::Null
        }
    };
    let plan = run(&["preview", "收件箱", "归档库"], true);
    assert_eq!(plan["entries"][0]["target"], target.to_str().unwrap());
    run(&["move", "收件箱", "归档库"], false);
    run(&["copy", "收件箱", "归档库", "--force"], false);
    assert!(source.exists() && !target.exists());
    let batch = run(&["move", "收件箱", "归档库", "--confirm"], true);
    let id = batch["id"].as_str().unwrap();
    assert_eq!(run(&["history"], true)[0]["id"], id);
    run(&["undo", id], false);
    assert!(!source.exists() && target.exists());
    run(&["undo", id, "--confirm"], true);
    assert_eq!(fs::read_to_string(source).unwrap(), "本周事项");
    assert!(!target.exists());
    assert_eq!(run(&["history"], true)[0]["items"][0]["undone"], true);
}
