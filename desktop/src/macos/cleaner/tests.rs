use super::*;
use std::{os::unix::fs::symlink, thread};
const OLD: u64 = 200;
const BIG: u64 = 10 * 1024 * 1024 + 1;
fn fixture() -> (tempfile::TempDir, Context) {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context {
        home: dir.path().canonicalize().unwrap(),
        active: || Ok(Active::default()),
        protected: |p| p.components().any(|c| c.as_os_str() == "protected"),
        trash: |p| {
            if p.ends_with("fail.cache") {
                Err("无法移动".into())
            } else {
                Ok(())
            }
        },
        reveal: |_| Ok(()),
        space: |_| Some((1024, 512)),
    };
    (dir, ctx)
}
fn file(ctx: &Context, rel: &str, len: u64, days: u64) -> PathBuf {
    let path = ctx.home.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let f = fs::File::create(&path).unwrap();
    f.set_len(len).unwrap();
    f.set_modified(SystemTime::now() - Duration::from_secs(days * 86400))
        .unwrap();
    path
}
fn run(s: &Service, c: &Context) -> Value {
    s.run("cleaner.scan", &json!({"job":"test"}), c).unwrap()
}
#[test]
fn scans_known_cache_types_and_preserves_sensitive_data() {
    let (_dir, ctx) = fixture();
    let s = Service::default();
    for path in [
        ".codex/cache/test.cache",
        ".claude/cache/demo.cache",
        "Library/Application Support/Codex/Cache/Cache_Data/f_abcdef",
        "Library/Caches/Google/Chrome/Default/Cache/Cache_Data/0123456789abcdef_1",
        "Library/Caches/Microsoft Edge/Profile 2/Cache/test.cache",
        "Library/Caches/Firefox/Profiles/test/cache2/entries/BADC0FFEE0BADBEAD",
        "Library/Caches/com.apple.Safari/WebKitCache/data.cache",
        "Library/Caches/pip/http-v2/demo.body",
        "Library/Developer/Xcode/DerivedData/sample/Build/Intermediates.noindex/demo.o",
        "Library/Developer/Xcode/iOS DeviceSupport/9.3 (123)/Symbols/usr/lib/old.dylib",
    ] {
        file(&ctx, path, 42, OLD);
    }
    file(&ctx, "Library/Logs/App/old.log", BIG, 8);
    file(&ctx, "Library/Logs/Codex/app.log.2", BIG, 8);
    for path in [
        ".codex/auth.json",
        ".codex/cache/key.cache",
        ".codex/cache/session/tmp.cache",
        ".codex/cache/ai.safetensors",
        ".claude/cache/model.gguf",
        ".claude/projects/entry.cache",
        "Library/Logs/old.txt",
        "Library/Caches/Google/Chrome/Default/Cache/Cookies.cache",
        "Library/Caches/Google/Chrome/Default/Cache/Login Data",
        "Library/Caches/Google/Chrome/Default/Cache/Bookmarks.cache",
        "Library/Application Support/MobileSync/Backup/example.cache",
        "Library/Developer/Xcode/iOS DeviceSupport/10.0 (123)/Symbols/usr/lib/new.dylib",
        "Library/Developer/Xcode/Archives/old.o",
        "Library/Logs/protected/old.log",
        ".codex/cache/.git/source.cache",
        ".codex/cache/main.rs",
        "Library/Logs/App/secret.log",
    ] {
        file(&ctx, path, BIG, OLD);
    }
    file(&ctx, "Library/Logs/App/small.log", BIG - 1, OLD);
    file(&ctx, "Library/Logs/App/current.log", BIG, 6);
    file(&ctx, ".codex/cache/new.cache", 1, 0);
    let result = run(&s, &ctx);
    assert_eq!(result["count"], 12, "{result}");
    assert_eq!(result["groups"]["ai"]["count"], 4);
    assert_eq!(result["groups"]["browser"]["count"], 4);
    assert_eq!(result["groups"]["devices"]["count"], 1);
    assert_eq!(result["groups"]["logs"]["count"], 1);
}
#[test]
fn rejects_project_traversal_and_rechecks_manifest() {
    let (_dir, ctx) = fixture();
    let s = Service::default();
    let manifest = file(&ctx, "project/Cargo.toml", 4, OLD);
    let root = manifest.parent().unwrap();
    file(
        &ctx,
        "project/target/release/incremental/foo/dep-graph.bin",
        5,
        OLD,
    );
    file(&ctx, "project/target/release/main", 6, OLD);
    file(
        &ctx,
        "project/target/release/incremental/foo/source.rs",
        7,
        OLD,
    );
    file(&ctx, "project/.git/target/debug/incremental/foo.o", 8, OLD);
    file(&ctx, "project/.git/Cargo.toml", 2, OLD);
    file(&ctx, "protected/package.json", 32, OLD);
    symlink(root, ctx.home.join("alias")).unwrap();
    for dir in [
        ctx.home.clone(),
        ctx.home.join("project/.."),
        ctx.home.join("alias"),
        root.join("target"),
        root.join(".git"),
        ctx.home.join("protected"),
    ] {
        assert!(s
            .run("cleaner.project", &json!({"path":dir}), &ctx)
            .is_err());
    }
    assert_eq!(run(&s, &ctx)["count"], 0);
    let result = s
        .run(
            "cleaner.scan",
            &json!({"job":"scan","projects":[root,root]}),
            &ctx,
        )
        .unwrap();
    assert_eq!(result["count"], 1);
    fs::rename(&manifest, root.join("other")).unwrap();
    let moved = s
        .run(
            "cleaner.apply",
            &json!({"job":"op","snapshot":result["snapshot"],"ids":[0]}),
            &ctx,
        )
        .unwrap();
    assert_eq!(moved["errors"], 1);
}
#[test]
fn skips_unsafe_parents_even_when_counting_unavailable_roots() {
    let (_dir, ctx) = fixture();
    let s = Service::default();
    file(&ctx, "private/cache/example.cache", 4, OLD);
    symlink(ctx.home.join("private"), ctx.home.join(".codex")).unwrap();
    fs::create_dir(ctx.home.join(".claude")).unwrap();
    symlink(
        ctx.home.join("private/cache"),
        ctx.home.join(".claude/cache"),
    )
    .unwrap();
    let result = run(&s, &ctx);
    assert_eq!(result["count"], 0);
    assert_eq!(result["skipped"]["protected"], 0);
    assert_eq!(result["skipped"]["links"], 1);
}
#[test]
fn links_changed_files_and_trash_errors_are_never_retried_or_deleted() {
    let (_dir, ctx) = fixture();
    let s = Service::default();
    let outside = file(&ctx, "private/sample.cache", 42, OLD);
    let changed = file(&ctx, ".codex/cache/change.cache", 4, OLD);
    let replaced = file(&ctx, ".codex/cache/nested/test.cache", 42, OLD);
    let fail = file(&ctx, ".codex/cache/fail.cache", 12, OLD);
    let success = file(&ctx, ".codex/cache/valid.cache", 100, OLD);
    let dir = changed.parent().unwrap();
    symlink(&outside, dir.join("link.cache")).unwrap();
    fs::hard_link(&outside, dir.join("hard.cache")).unwrap();
    symlink(outside.parent().unwrap(), dir.join("subfolder")).unwrap();
    let result = run(&s, &ctx);
    assert_eq!(result["count"], 4);
    let id = &result["snapshot"];
    fs::write(&changed, "same").unwrap();
    fs::rename(replaced.parent().unwrap(), dir.join("old")).unwrap();
    symlink(dir.join("old"), dir.join("nested")).unwrap();
    let request = json!({"job":"move","snapshot":id,"ids":[0,1,2,3]});
    let moved = s.run("cleaner.apply", &request, &ctx).unwrap();
    assert_eq!(moved["moved"], json!({"count":1,"bytes":100}));
    assert_eq!(moved["errors"], 3);
    assert_eq!(moved["space"], json!([1024, 512]));
    assert!(s.run("cleaner.apply", &request, &ctx).is_err());
    assert!(fail.exists() && changed.exists() && success.exists() && outside.exists());
}
#[test]
fn preview_is_paged_filterable_and_never_accepts_a_path_for_mutation() {
    let (_dir, ctx) = fixture();
    let s = Service::default();
    for i in 1..=45 {
        file(&ctx, &format!(".claude/cache/sample-{i}.cache"), i, OLD);
    }
    let first = run(&s, &ctx);
    let result = run(&s, &ctx);
    let id = &result["snapshot"];
    for req in [
        json!({"job":"m","snapshot":id,"ids":[]}),
        json!({"job":"m","snapshot":id,"ids":[0,0]}),
        json!({"job":"m","snapshot":id,"ids":[45]}),
        json!({"job":"m","snapshot":id,"ids":[0],"path":"bad"}),
        json!({"job":"m","snapshot":first["snapshot"],"ids":[0]}),
    ] {
        assert!(s.run("cleaner.apply", &req, &ctx).is_err());
    }
    assert!(s
        .run(
            "cleaner.reveal",
            &json!({"snapshot":id,"id":0,"path":"bad"}),
            &ctx
        )
        .is_err());
    let page = s
        .run(
            "cleaner.page",
            &json!({"snapshot":id,"page":1,"group":"ai"}),
            &ctx,
        )
        .unwrap();
    assert_eq!(page["rows"].as_array().unwrap().len(), 5);
    assert_eq!(page["rows"][0]["size"], 5);
    assert_eq!(page["pages"], 2);
    let page = s
        .run(
            "cleaner.page",
            &json!({"snapshot":id,"query":"Sample-4","sort":"smallest"}),
            &ctx,
        )
        .unwrap();
    assert_eq!(page["rows"][0]["size"], 4);
    assert_eq!(page["count"], 7);
    let bulk = s
        .run(
            "cleaner.page",
            &json!({"snapshot":id,"query":"Sample-4","bulk":true}),
            &ctx,
        )
        .unwrap();
    assert_eq!(bulk["matches"].as_array().unwrap().len(), 7);
    let narrow = s
        .run(
            "cleaner.page",
            &json!({"snapshot":id,"scope":ctx.home.join(".claude/cach")}),
            &ctx,
        )
        .unwrap();
    assert_eq!(narrow["count"], 0);
}
#[test]
fn avoids_running_apps_and_open_inodes_and_rechecks_before_move() {
    let (_dir, mut ctx) = fixture();
    let s = Service::default();
    file(&ctx, ".codex/cache/sample.cache", 24, OLD);
    let prior = run(&s, &ctx);
    ctx.active = || {
        Ok(Active::parse(
            "p1\ncCodex Helper\nf3\nD0x100\ni123\nf8\ni4\nD0xff\n",
        ))
    };
    let active = (ctx.active)().unwrap();
    assert!(active.files.contains(&(256, 123)) && active.files.contains(&(255, 4)));
    let moved = s
        .run(
            "cleaner.apply",
            &json!({"job":"go","snapshot":prior["snapshot"],"ids":[0]}),
            &ctx,
        )
        .unwrap();
    assert_eq!(moved["errors"], 1);
    assert_eq!(run(&s, &ctx)["count"], 0);
    ctx.active = || Err("blocked".into());
    assert!(s
        .run("cleaner.scan", &json!({"job":"retry"}), &ctx)
        .is_err());
    ctx.active = || Ok(Active::default());
    assert_eq!(run(&s, &ctx)["count"], 1);
}
#[test]
fn worker_scan_progress_and_cancellation_are_scoped_to_one_job() {
    let (_dir, mut ctx) = fixture();
    let s = Service::default();
    static PAUSE: std::sync::Barrier = std::sync::Barrier::new(2);
    static RESUME: std::sync::Barrier = std::sync::Barrier::new(2);
    ctx.active = || {
        PAUSE.wait();
        RESUME.wait();
        Ok(Active::default())
    };
    thread::scope(|scope| {
        let worker = scope.spawn(|| run(&s, &ctx));
        PAUSE.wait();
        let other = s.run("cleaner.cancel", &json!({"job":"other"}), &ctx);
        let busy = s.run("cleaner.scan", &json!({"job":"duplicate"}), &ctx);
        let status = s.run("cleaner.progress", &json!({"job":"test"}), &ctx);
        let cancel = s.run("cleaner.cancel", &json!({"job":"test"}), &ctx);
        RESUME.wait();
        assert_eq!(other.unwrap()["running"], false);
        assert!(busy.is_err());
        assert_eq!(status.unwrap()["running"], true);
        assert_eq!(cancel.unwrap()["running"], true);
        assert_eq!(worker.join().unwrap()["cancelled"], true);
    });
    assert!(s.state().unwrap().snapshot.is_none());
}

#[test]
fn project_scan_keeps_source_code_and_release_outputs() {
    let (_dir, ctx) = fixture();
    let s = Service::default();
    for path in [
        "app/package.json",
        "app/Package.swift",
        "app/pyproject.toml",
        "app/.next/cache/webpack/test/0.pack.gz",
        "app/node_modules/.cache/tmp.cache",
        "app/.build/arm64-apple-macosx/debug/ModuleCache/entry.pcm",
        "app/src/__pycache__/module.cpython-311.pyc",
        "app/src/__pycache__/module.py",
        "app/dist/app.js",
        "app/.next/cache/code.js",
        "app/.next/cache/source.d",
        "app/node_modules/example/data.cache",
        "app/.build/release/Example.app/test.pcm",
        "app/.git/test.cache",
    ] {
        file(&ctx, path, 128, OLD);
    }
    let result = s
        .run(
            "cleaner.scan",
            &json!({"job":"project","projects":[ctx.home.join("app")]}),
            &ctx,
        )
        .unwrap();
    assert_eq!(result["count"], 4, "{result}");
    assert_eq!(result["groups"]["projects"]["count"], 4);
    let id = &result["snapshot"];
    let mut state = s.state().unwrap();
    let snapshot = Arc::get_mut(state.snapshot.as_mut().unwrap()).unwrap();
    snapshot.created -= Duration::from_secs(30 * 60 + 1);
    drop(state);
    assert!(s
        .run("cleaner.page", &json!({"snapshot":id}), &ctx)
        .is_err());
    assert!(s
        .run(
            "cleaner.apply",
            &json!({"job":"expire","snapshot":id,"ids":[0]}),
            &ctx
        )
        .is_err());
}

#[test]
fn stopping_an_apply_keeps_remaining_items_and_reports_partial_progress() {
    let (_dir, mut ctx) = fixture();
    let s = Service::default();
    file(&ctx, ".codex/cache/one.cache", 24, OLD);
    file(&ctx, ".codex/cache/two.cache", 24, OLD);
    let scan = run(&s, &ctx);
    static PAUSE: std::sync::Barrier = std::sync::Barrier::new(2);
    static RESUME: std::sync::Barrier = std::sync::Barrier::new(2);
    ctx.trash = |_| {
        PAUSE.wait();
        RESUME.wait();
        Ok(())
    };
    thread::scope(|scope| {
        let worker = scope.spawn(|| {
            s.run(
                "cleaner.apply",
                &json!({"job":"move","snapshot":scan["snapshot"],"ids":[0,1]}),
                &ctx,
            )
        });
        PAUSE.wait();
        let cancel = s.run("cleaner.cancel", &json!({"job":"move"}), &ctx);
        RESUME.wait();
        assert_eq!(cancel.unwrap()["running"], true);
        let result = worker.join().unwrap().unwrap();
        assert_eq!(result["cancelled"], true);
        assert_eq!(result["moved"]["count"], 1);
        assert_eq!(result["pending"], 1);
    });
}
