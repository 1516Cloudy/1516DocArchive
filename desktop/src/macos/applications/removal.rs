use super::*;
use std::{
    process::Command,
    time::{Duration, Instant},
};

pub(super) struct Preview {
    ticket: String,
    created: Instant,
    app: App,
    items: Vec<Item>,
}
#[derive(Serialize)]
struct Item {
    id: String,
    path: PathBuf,
    kind: &'static str,
    risk: &'static str,
    bytes: u64,
    #[serde(skip)]
    stamp: Stamp,
    #[serde(skip)]
    tree: Tree,
}
impl Item {
    fn from_path(path: &Path, kind: &'static str, risk: &'static str) -> Option<Self> {
        if super::super::protected(path) {
            return None;
        }
        let before = stamp(path)?;
        let tree = measure(path);
        if !tree.complete || stamp(path)? != before {
            return None;
        }
        Some(Self {
            id: token(),
            path: path.to_owned(),
            kind,
            risk,
            bytes: tree.bytes,
            stamp: before,
            tree,
        })
    }
    fn valid(&self) -> bool {
        !super::super::protected(&self.path)
            && stamp(&self.path).as_ref() == Some(&self.stamp)
            && measure(&self.path) == self.tree
    }
}
// Deliberately no prefix matching, group containers, shared directories,
// filename guesses, LaunchAgents, Keychains, or administrator-owned data.
fn residuals(library: &Path, bundle: &str) -> (Vec<Item>, usize) {
    if !bundle_id(bundle)
        || bundle.to_ascii_lowercase().starts_with("com.apple.")
        || bundle.eq_ignore_ascii_case(SELF)
        || !physical(library)
    {
        return (vec![], 0);
    }
    let mut items = Vec::new();
    let mut skipped = 0;
    for (directory, suffix, kind, risk) in [
        ("Caches", "", "缓存", "低风险，可重新生成"),
        ("Logs", "", "日志", "可能影响故障排查"),
        (
            "Saved Application State",
            ".savedState",
            "窗口状态",
            "可能包含未保存的会话",
        ),
        ("Preferences", ".plist", "偏好设置", "将丢失本机设置"),
        (
            "Application Support",
            "",
            "应用支持文件",
            "高风险，可能含数据库和个人文件",
        ),
        ("Containers", "", "沙盒容器", "高风险，可能包含全部本机数据"),
    ] {
        let path = library.join(directory).join(format!("{bundle}{suffix}"));
        match path.symlink_metadata() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Ok(meta)
                if (meta.is_dir() && directory != "Preferences")
                    || (directory == "Preferences" && meta.is_file() && meta.nlink() == 1) => {}
            _ => {
                skipped += 1;
                continue;
            }
        }
        if let Some(item) = Item::from_path(&path, kind, risk) {
            items.push(item);
        } else {
            skipped += 1;
        }
    }
    (items, skipped)
}
fn policy(app: &App) -> Result<(), String> {
    app.mutable()?;
    if let Some(note) = &app.removal_note {
        return Err(note.clone());
    }
    // Also check for installers, service files or brew ownership added after
    // the inventory was read, without ever running a discovered uninstaller.
    let fresh = app_at(&app.path, false, updates::brews().get(&app.path)).ok_or(STALE)?;
    if fresh.identity != app.identity || fresh.removal_note.is_some() || fresh.blocked.is_some() {
        return Err(STALE.into());
    }
    app.require_stopped()?;
    // A .pkg may have installed service files outside the .app. Never try to
    // execute an embedded uninstaller or silently leave a broken installation.
    let executable = app.executable.as_ref().ok_or(STALE)?;
    let pkg = Command::new("/usr/sbin/pkgutil")
        .arg("--file-info")
        .arg(executable)
        .output()
        .map_err(|_| "无法核实系统安装记录，请使用原渠道卸载")?;
    if !pkg.status.success() || pkg.stdout.is_empty() {
        return Err("无法核实系统安装记录，请使用原渠道卸载".into());
    }
    if pkg.stdout.windows(6).any(|w| w == b"pkgid:")
        || pkg.stdout.windows(7).any(|w| w == b"pkg-id:")
    {
        return Err("系统安装包管理的应用，请使用开发者提供的卸载工具。".into());
    }
    Ok(())
}
pub(super) fn preview(app: App) -> Reply {
    policy(&app)?;
    let main = Item::from_path(&app.path, "应用本体", "移入废纸篓后将无法使用")
        .ok_or("无法完整读取应用目录，已停止卸载")?;
    let library = dirs::home_dir().ok_or("找不到个人目录")?.join("Library");
    let eligible = !app.duplicate && team(&app.path, &app.bundle).is_some();
    let (extras, skipped) = if eligible {
        residuals(&library, &app.bundle)
    } else {
        (vec![], 0)
    };
    let mut items = vec![main];
    items.extend(extras);
    let ticket = token();
    let result = json!({"ticket":ticket,"items":items,"skipped":skipped,"eligible":eligible});
    session()?.removal = Some(Preview {
        ticket,
        created: Instant::now(),
        app,
        items,
    });
    Ok(result)
}
fn chosen<'a>(preview: &'a Preview, args: &Value) -> Result<Vec<&'a Item>, String> {
    if preview.created.elapsed() > Duration::from_secs(300)
        || param(args, "ticket")? != preview.ticket
        || param(args, "id")? != preview.app.id
    {
        return Err("卸载预览已过期，请重新查看".into());
    }
    let ids = args["ids"]
        .as_array()
        .filter(|v| !v.is_empty() && v.len() <= preview.items.len())
        .ok_or("请确认要卸载的项目")?;
    let selected: Vec<_> = preview
        .items
        .iter()
        .filter(|item| ids.iter().any(|v| v.as_str() == Some(&item.id)))
        .collect();
    if selected.len() != ids.len()
        || selected
            .first()
            .is_none_or(|item| item.path != preview.app.path)
    {
        return Err("卸载选项已改变，请重新预览".into());
    }
    if selected.iter().any(|item| !item.valid()) {
        return Err("有文件已发生变化，未执行卸载，请重新预览".into());
    }
    Ok(selected)
}
pub(super) fn uninstall(args: &Value) -> Reply {
    let preview = session()?.removal.take().ok_or("请先查看卸载预览")?;
    let app = &preview.app;
    policy(app)?;
    let items = chosen(&preview, args)?;
    if items.len() > 1 && (app.duplicate || team(&app.path, &app.bundle).is_none()) {
        return Err(STALE.into());
    }
    app.mutable()?;
    app.require_stopped()?;
    // Move the app first. A denied app move must never affect preferences or data.
    super::super::trash(&app.path)?;
    session()?.apps.remove(&app.id);
    let mut moved = vec![app.path.clone()];
    let mut kept = Vec::new();
    for item in items.into_iter().skip(1) {
        let result = if app.path.exists() || app.require_stopped().is_err() || !item.valid() {
            Err("应用重新出现或数据已改变".to_string())
        } else {
            super::super::trash(&item.path)
        };
        match result {
            Ok(()) => moved.push(item.path.clone()),
            Err(reason) => kept.push(json!({"path":item.path,"reason":reason})),
        }
    }
    Ok(json!({"moved":moved,"kept":kept}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    #[test]
    fn only_exact_and_physical_residuals_are_offered() {
        let temp = tempfile::tempdir().unwrap();
        let lib = temp.path().canonicalize().unwrap();
        for path in [
            "Application Support/org.demo.editor",
            "Containers/org.demo.editor",
            "Caches/org.demo.editor.bak",
            "Logs/org.demo.editor.extra",
            "Group Containers/org.demo.editor",
            "Preferences",
        ] {
            fs::create_dir_all(lib.join(path)).unwrap();
        }
        fs::write(lib.join("Preferences/org.demo.editor.plist"), "data").unwrap();
        symlink(&lib, lib.join("Caches/org.demo.editor")).unwrap();
        let (items, skipped) = residuals(&lib, "org.demo.editor");
        assert_eq!(skipped, 1);
        assert_eq!(items.len(), 3);
        assert_eq!(
            items
                .iter()
                .filter(|item| item.risk.contains("高风险"))
                .count(),
            2
        );
        for bad in [
            "org.demo.*",
            "org/demo.editor",
            "com.apple.Files",
            SELF,
            "../editor",
            "org..editor",
        ] {
            assert!(residuals(&lib, bad).0.is_empty());
        }
    }
    #[test]
    fn deletion_preflight_requires_ticket_exact_targets_and_same_contents() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let path = super::super::tests::sample(&root, "Demo", "org.demo.editor");
        let app = app_at(&path, false, None).unwrap();
        let extra = root.join("org.demo.editor");
        fs::create_dir(&extra).unwrap();
        fs::write(extra.join("file"), "before").unwrap();
        let main = Item::from_path(&path, "app", "risk").unwrap();
        let data = Item::from_path(&extra, "cache", "risk").unwrap();
        let mut request = json!({"id":app.id,"ticket":"ticket","ids":[main.id,data.id]});
        let preview = Preview {
            app,
            ticket: "ticket".into(),
            created: Instant::now(),
            items: vec![main, data],
        };
        assert_eq!(chosen(&preview, &request).unwrap().len(), 2);
        for ids in [
            json!([]),
            json!([preview.items[1].id]),
            json!([preview.items[0].id, preview.items[0].id]),
            json!([preview.items[0].id, "/tmp/fake"]),
        ] {
            let mut bad = request.clone();
            bad["ids"] = ids;
            assert!(chosen(&preview, &bad).is_err());
        }
        request["ticket"] = json!("foreign");
        assert!(chosen(&preview, &request).is_err());
        request["ticket"] = json!("ticket");
        fs::write(extra.join("file"), "different content").unwrap();
        assert!(chosen(&preview, &request).is_err());
        request["ids"] = json!([preview.items[0].id]);
        assert_eq!(chosen(&preview, &request).unwrap().len(), 1);
        fs::rename(&path, root.join("displaced")).unwrap();
        symlink(root.join("displaced"), &path).unwrap();
        assert!(chosen(&preview, &request).is_err());
    }
}
