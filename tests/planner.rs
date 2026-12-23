use doc_archive::{
    classify::Rule,
    operations::{apply, history, undo},
    planner::preview,
    Mode,
};
use std::{
    fs,
    path::{Path, PathBuf},
    slice,
};
use tempfile::tempdir;

fn write(root: &Path, name: &str, body: &str) -> PathBuf {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, body).unwrap();
    path
}

fn rule(project: &str, category: &str) -> Rule {
    Rule {
        keyword: "发票".into(),
        project: project.into(),
        category: category.into(),
    }
}

#[test]
fn nested_archive_and_hidden_subtrees_are_pruned_and_overlapping_inputs_deduplicated() {
    let temp = tempdir().unwrap();
    let inbox = temp.path().canonicalize().unwrap().join("收件箱");
    let archive = inbox.join("归档库");
    let archived = write(&archive, "星河/财务/已有.txt", "原件");
    let source = write(&inbox, "星河-发票.txt", "新文件");
    for name in [
        "~$草稿.docx",
        ".hidden/doc.md",
        "编辑器.app/data.txt",
        "node_modules/deps.js",
    ] {
        write(&inbox, name, "忽略");
    }
    let plan = preview(&[inbox.clone(), source.clone(), inbox], &archive, &[], None).unwrap();
    assert_eq!(plan.entries.len(), 1);
    assert!(plan.skipped >= 5);
    let entry = &plan.entries[0];
    assert_eq!(entry.source, source);
    assert_eq!(entry.target, archive.join("星河/发票凭证/星河-发票.txt"));
    assert!(!entry.target.parent().unwrap().exists());
    assert_eq!(fs::read_to_string(&archived).unwrap(), "原件");
    assert!(preview(slice::from_ref(&archive), &archive, &[], None).is_err());
    assert!(preview(&[archived], &archive, &[], None).is_err());
    assert!(preview(&[], &archive, &[], None).is_err());
}

#[test]
fn rules_and_edits_reserve_names_across_the_batch_and_existing_files() {
    let temp = tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let inbox = root.join("收件箱");
    let archive = root.join("归档库");
    write(&inbox, "a/票据.txt", "发票 A");
    write(&inbox, "b/票据.txt", "发票 B");
    let existing = write(&archive, "星河/报销/票据.txt", "已有文件");
    let mut plan = preview(&[inbox], &archive, &[rule("星河", "报销")], None).unwrap();
    assert_eq!(plan.entries.len(), 2);
    assert!(plan.entries.iter().all(|e| e.conflict));
    assert_eq!(
        plan.entries[0].target,
        archive.join("星河/报销/票据 (2).txt")
    );
    assert_eq!(
        plan.entries[1].target,
        archive.join("星河/报销/票据 (3).txt")
    );
    plan.revise(0, "星河", "复核").unwrap();
    assert!(!plan.entries[0].conflict);
    assert_eq!(plan.entries[0].target, archive.join("星河/复核/票据.txt"));
    plan.revise(1, "星河", "复核").unwrap();
    assert!(plan.entries[1].conflict);
    assert_eq!(
        plan.entries[1].target,
        archive.join("星河/复核/票据 (2).txt")
    );
    assert!(!archive.join("星河/复核").exists());
    let batch = apply(
        &plan.entries,
        Mode::Copy,
        &plan.archive,
        &root.join("state"),
    )
    .unwrap();
    for item in batch.items {
        assert!(item.error.is_none(), "{item:?}");
        assert_eq!(
            fs::read(item.source).unwrap(),
            fs::read(item.target).unwrap()
        );
    }
    assert_eq!(fs::read_to_string(existing).unwrap(), "已有文件");
}

#[test]
fn invalid_labels_and_selections_leave_the_original_plan_intact() {
    let temp = tempdir().unwrap();
    let archive = temp.path().join("库");
    fs::create_dir(&archive).unwrap();
    let sources = [write(temp.path(), "发票.txt", "原件")];
    let mut plan = preview(&sources, &archive, &[], None).unwrap();
    let original = plan.entries[0].clone();
    for name in [
        "",
        "..",
        "../越界",
        "a/b",
        r"a\b",
        "C:",
        "LPT1",
        "末尾.",
        "NUL.txt",
        ".隐藏",
    ] {
        assert!(preview(&sources, &archive, &[rule(name, "发票")], None).is_err());
        assert!(plan.revise(0, "项目", name).is_err());
        assert!(plan.revise(0, name, "分类").is_err());
    }
    assert!(plan.revise(1, "项目", "分类").is_err());
    for indices in [&[][..], &[0, 0], &[1], &[0, usize::MAX]] {
        assert!(plan.selected(indices).is_err());
    }
    assert_eq!(plan.entries[0].target, original.target);
    assert_eq!(plan.entries[0].reason, original.reason);
    assert_eq!(fs::read_dir(archive).unwrap().count(), 0);
}

#[test]
fn only_the_selected_document_moves_and_undo_restores_the_original_path() {
    let temp = tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let inbox = root.join("inbox");
    let archive = root.join("library");
    let state = root.join("state");
    fs::create_dir(&archive).unwrap();
    let a = write(&inbox, "a/报告.md", "第一份");
    let b = write(&inbox, "b/报告.md", "第二份");
    let mut plan = preview(&[inbox], &archive, &[], None).unwrap();
    plan.revise(1, "星河", "方案").unwrap();
    let batch = apply(
        &plan.selected(&[1]).unwrap(),
        Mode::Move,
        &plan.archive,
        &state,
    )
    .unwrap();
    assert_eq!(batch.items.len(), 1);
    assert!(batch.items[0].error.is_none(), "{batch:?}");
    assert!(!b.exists());
    assert_eq!(fs::read_to_string(&a).unwrap(), "第一份");
    assert!(!plan.entries[0].target.exists());
    let destination = archive.join("星河/方案/报告.md");
    assert_eq!(fs::read_to_string(&destination).unwrap(), "第二份");
    let record = history(&state).unwrap().remove(0);
    assert_eq!(record.id, batch.id);
    let result = undo(&record.id, &state).unwrap();
    assert!(result.items[0].undone, "{result:?}");
    assert!(!destination.exists());
    assert_eq!(fs::read_to_string(b).unwrap(), "第二份");
}

#[cfg(unix)]
#[test]
fn links_are_never_traversed_and_a_swapped_category_cannot_redirect_a_move() {
    use std::os::unix::fs::symlink;
    let temp = tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let inbox = root.join("收件箱");
    let archive = root.join("归档库");
    let outside = root.join("外部");
    let other = write(&outside, "私有.txt", "外部资料");
    let source = write(&inbox, "发票.txt", "原件");
    fs::create_dir_all(archive.join("星河")).unwrap();
    symlink(&outside, inbox.join("链接目录")).unwrap();
    symlink(&other, inbox.join("链接文件")).unwrap();
    symlink(&outside, archive.join("危险项目")).unwrap();
    symlink(&archive, root.join("链接库")).unwrap();
    assert!(preview(&[inbox.join("链接文件")], &archive, &[], None).is_err());
    assert!(preview(slice::from_ref(&inbox), &root.join("链接库"), &[], None).is_err());
    let mut plan = preview(&[inbox], &archive, &[rule("星河", "报销")], None).unwrap();
    assert_eq!(plan.entries.len(), 1);
    assert!(plan.revise(0, "危险项目", "分类").is_err());
    symlink(&outside, archive.join("星河/报销")).unwrap();
    assert!(plan.revise(0, "星河", "报销").is_err());
    let batch = apply(
        &plan.entries,
        Mode::Move,
        &plan.archive,
        &root.join("state"),
    )
    .unwrap();
    assert!(batch.items[0].error.is_some());
    assert_eq!(fs::read_to_string(source).unwrap(), "原件");
    assert!(!outside.join("发票.txt").exists());
    assert_eq!(fs::read_to_string(other).unwrap(), "外部资料");
}
