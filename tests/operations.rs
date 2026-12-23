use doc_archive::{
    operations::{apply, history, undo},
    Entry, Mode,
};
use std::{fs, path::PathBuf, time::UNIX_EPOCH};
use tempfile::TempDir;

struct Fixture {
    _temp: TempDir,
    root: PathBuf,
    library: PathBuf,
    state: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let library = root.join("归档库");
        let state = root.join("设置");
        fs::create_dir(&library).unwrap();
        Self {
            _temp: temp,
            root,
            library,
            state,
        }
    }

    fn document(&self, name: &str) -> Entry {
        let source = self.root.join(name);
        fs::write(&source, b"private document").unwrap();
        let meta = source.metadata().unwrap();
        Entry {
            source,
            target: self.library.join("项目/合同").join(name),
            size: meta.len(),
            modified_ns: meta
                .modified()
                .unwrap()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos() as u64,
            conflict: false,
            reason: "not stored".into(),
        }
    }
}

#[test]
fn copy_is_independent_never_overwrites_and_has_no_undo() {
    let f = Fixture::new();
    let entries = [f.document("文件.txt")];
    let batch = apply(&entries, Mode::Copy, &f.library, &f.state).unwrap();
    assert!(batch.items[0].error.is_none(), "{batch:?}");
    assert_eq!(fs::read(&entries[0].target).unwrap(), b"private document");
    fs::write(&entries[0].target, "new version").unwrap();
    assert_eq!(fs::read(&entries[0].source).unwrap(), b"private document");
    let again = apply(&entries, Mode::Copy, &f.library, &f.state).unwrap();
    assert!(again.items[0].error.is_some());
    assert_eq!(fs::read(&entries[0].target).unwrap(), b"new version");
    assert!(undo(&batch.id, &f.state).is_err());
    assert_eq!(history(&f.state).unwrap()[0].id, again.id);
    let raw = fs::read_to_string(f.state.join(format!("history/{}.json", batch.id))).unwrap();
    assert!(!raw.contains("private document") && !raw.contains("not stored"));
}

#[test]
fn mixed_batch_preserves_conflicts_and_changed_sources_and_undo_can_be_retried() {
    let f = Fixture::new();
    let entries = [f.document("a"), f.document("b"), f.document("c")];
    fs::create_dir_all(entries[1].target.parent().unwrap()).unwrap();
    fs::write(&entries[1].target, b"existing").unwrap();
    fs::write(&entries[2].source, b"changed").unwrap();
    let batch = apply(&entries, Mode::Move, &f.library, &f.state).unwrap();
    assert!(batch.items[0].error.is_none(), "{batch:?}");
    assert!(!entries[0].source.exists());
    assert!(batch.items[1].error.is_some() && batch.items[2].error.is_some());
    assert_eq!(fs::read(&entries[1].target).unwrap(), b"existing");
    assert_eq!(fs::read(&entries[1].source).unwrap(), b"private document");
    assert!(!entries[2].target.exists());
    fs::write(&entries[0].source, b"occupied").unwrap();
    let blocked = undo(&batch.id, &f.state).unwrap();
    assert!(blocked.items[0].undo_error.is_some());
    assert_eq!(fs::read(&entries[0].source).unwrap(), b"occupied");
    fs::remove_file(&entries[0].source).unwrap();
    let restored = undo(&batch.id, &f.state).unwrap();
    assert!(restored.items[0].undone && restored.items[0].undo_error.is_none());
    assert_eq!(fs::read(&entries[0].source).unwrap(), b"private document");
    assert!(!entries[0].target.exists());
    assert!(history(&f.state).unwrap()[0].items[0].undone);
    assert!(undo("../test", &f.state).is_err());
}

#[test]
fn undo_checks_content_even_if_size_and_mtime_are_identical() {
    let f = Fixture::new();
    let entries = [f.document("修改.txt")];
    let batch = apply(&entries, Mode::Move, &f.library, &f.state).unwrap();
    let path = &entries[0].target;
    let modified = path.metadata().unwrap().modified().unwrap();
    fs::write(path, b"updated document").unwrap();
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    let blocked = undo(&batch.id, &f.state).unwrap();
    assert!(blocked.items[0].undo_error.is_some());
    assert!(!entries[0].source.exists());
    assert_eq!(fs::read(path).unwrap(), b"updated document");
}

#[test]
fn refuses_paths_outside_the_library() {
    let f = Fixture::new();
    let mut entries = [f.document("outside"), f.document("escape")];
    entries[0].target = f.root.join("other");
    entries[1].target = f.library.join("../new/dir/other");
    let batch = apply(&entries, Mode::Move, &f.library, &f.state).unwrap();
    assert!(batch
        .items
        .iter()
        .all(|item| item.error.is_some() && item.source.exists()));
    assert!(!f.root.join("new").exists() && !f.root.join("other").exists());
}

#[cfg(unix)]
#[test]
fn refuses_symlinks_at_source_and_in_target_tree() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new();
    let mut entries = [f.document("regular"), f.document("linked")];
    symlink(&f.root, f.library.join("项目")).unwrap();
    let link = f.root.join("link");
    symlink(&entries[1].source, &link).unwrap();
    entries[1].source = link;
    entries[1].target = f.library.join("direct");
    let batch = apply(&entries, Mode::Move, &f.library, &f.state).unwrap();
    assert!(batch
        .items
        .iter()
        .all(|item| item.error.is_some() && item.source.exists()));
    assert!(!f.root.join("合同").exists() && !entries[1].target.exists());
}

#[test]
fn interrupted_move_reconciles_only_verified_files_without_replaying() {
    let f = Fixture::new();
    let entries = [f.document("done"), f.document("not-started")];
    let batch = apply(&entries, Mode::Move, &f.library, &f.state).unwrap();
    fs::rename(&entries[1].target, &entries[1].source).unwrap();
    let path = f.state.join(format!("history/{}.json", batch.id));
    let mut raw = serde_json::to_value(&batch).unwrap();
    raw["pending"] = "Apply".into();
    fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();
    let batches = history(&f.state).unwrap();
    assert!(batches[0].items[0].error.is_none());
    assert!(batches[0].items[1].error.is_some());
    assert!(entries[1].source.exists() && !entries[1].target.exists());
    let result = undo(&batch.id, &f.state).unwrap();
    assert!(result.items[0].undone && !result.items[1].undone);
}

#[test]
fn cannot_move_without_durable_history_or_into_the_state_directory() {
    let f = Fixture::new();
    let entries = [f.document("safe")];
    fs::write(&f.state, b"unavailable").unwrap();
    assert!(apply(&entries, Mode::Move, &f.library, &f.state).is_err());
    assert!(entries[0].source.exists() && !entries[0].target.exists());
    fs::remove_file(&f.state).unwrap();
    let state = f.library.join("项目");
    let batch = apply(&entries, Mode::Move, &f.library, &state).unwrap();
    assert!(batch.items[0].error.is_some());
    assert!(entries[0].source.exists() && !entries[0].target.exists());
}

#[cfg(unix)]
#[test]
fn undo_refuses_a_replaced_origin_directory() {
    let f = Fixture::new();
    let source_dir = f.root.join("inbox");
    fs::create_dir(&source_dir).unwrap();
    let mut file = f.document("report.txt");
    let moved = source_dir.join("report.txt");
    fs::rename(&file.source, &moved).unwrap();
    file.source = moved;
    let batch = apply(&[file], Mode::Move, &f.library, &f.state).unwrap();
    assert!(batch.items[0].error.is_none());
    fs::remove_dir(&source_dir).unwrap();
    std::os::unix::fs::symlink(&f.root, &source_dir).unwrap();
    let result = undo(&batch.id, &f.state).unwrap();
    assert!(result.items[0].undo_error.is_some() && !result.items[0].undone);
    assert!(batch.items[0].target.exists() && !f.root.join("report.txt").exists());
}
