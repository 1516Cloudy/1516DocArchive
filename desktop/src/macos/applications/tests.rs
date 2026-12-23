use super::*;
use std::os::unix::fs::symlink;

pub(super) fn sample(root: &Path, name: &str, id: &str) -> PathBuf {
    let path = root.join(format!("{name}.app"));
    fs::create_dir_all(path.join("Contents/MacOS")).unwrap();
    fs::write(path.join("Contents/MacOS/Demo"), b"fake binary").unwrap();
    let values = HashMap::from([
        ("CFBundleIdentifier", id),
        ("CFBundleName", name),
        ("CFBundleExecutable", "Demo"),
        ("CFBundlePackageType", "APPL"),
        ("CFBundleShortVersionString", "1.5"),
        ("CFBundleVersion", "20"),
    ]);
    plist::to_file_binary(path.join("Contents/Info.plist"), &values).unwrap();
    path
}
#[test]
fn fixture_inventory_does_not_escape_application_roots() {
    let sandbox = tempfile::tempdir().unwrap();
    let root = sandbox.path().canonicalize().unwrap();
    let folder = root.join("Applications");
    let app = sample(&folder, "Example", "org.example.Example");
    sample(&app.join("Contents"), "Nested", "org.example.Nested");
    sample(&folder, "Copy", "org.example.Example");
    let other = sample(&root, "Outside", "org.example.Other");
    symlink(other, folder.join("Alias.app")).unwrap();
    let (apps, skipped) = inventory(&[(folder, false)], &HashMap::new());
    assert_eq!(skipped, 0);
    assert_eq!(apps.len(), 2);
    assert!(apps
        .iter()
        .all(|app| app.duplicate && app.version == "1.5" && app.source == "独立安装"));
    let current = apps.iter().find(|a| a.path == app).unwrap();
    current.validate().unwrap();
    fs::write(app.join("Contents/MacOS/Demo"), "changed").unwrap();
    assert!(current.validate().is_err());
}
#[test]
fn immutable_and_non_standard_apps_are_protected() {
    let sandbox = tempfile::tempdir().unwrap();
    let root = sandbox.path().canonicalize().unwrap();
    for (name, id, system) in [
        ("Host", SELF, false),
        ("Native", "com.apple.Files", false),
        ("Invalid", "../../Library", false),
        ("OS", "com.example.system", true),
    ] {
        let path = sample(&root, name, id);
        assert!(app_at(&path, system, None).unwrap().mutable().is_err());
    }
    let app = sample(&root, "Special", "org.example.Special");
    fs::create_dir_all(app.join("Contents/Library/SystemExtensions")).unwrap();
    assert!(app_at(&app, false, None).unwrap().removal_note.is_some());
}
#[test]
fn file_size_does_not_follow_symlinks_or_double_count_hard_links() {
    let sandbox = tempfile::tempdir().unwrap();
    let root = sandbox.path().canonicalize().unwrap();
    fs::write(root.join("payload"), "test").unwrap();
    fs::hard_link(root.join("payload"), root.join("link")).unwrap();
    symlink(&root, root.join("loop")).unwrap();
    let stats = measure(&root);
    assert!(stats.complete);
    assert_eq!(stats.bytes, 4);
}
#[test]
fn ipc_never_accepts_paths_as_ids() {
    for action in [
        "applications.verify",
        "applications.install",
        "applications.handoff",
        "applications.preview",
        "applications.check",
    ] {
        assert!(handle(
            action,
            &json!({"id":"/Applications/External.app","ticket":"fake"})
        )
        .is_err());
    }
    assert!(selected("/Applications/External.app").is_err());
    assert!(handle("applications.shell", &json!({"command":"open"})).is_err());
}
