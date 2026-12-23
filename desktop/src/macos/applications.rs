//! macOS application inventory. IPC accepts opaque session IDs only. Discovery
//! and size calculations never run a target app or contact an update service.
mod removal;
mod updates;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    ffi::{CStr, CString},
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io::Read,
    os::unix::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
};
use uuid::Uuid;
use walkdir::WalkDir;

type Reply = Result<Value, String>;
const STALE: &str = "应用或目录已变化，请刷新列表后重试";
const SELF: &str = "cloud.1516.docarchive";
static STORE: LazyLock<Mutex<Session>> = LazyLock::new(Mutex::default);
static CHANGES: Mutex<()> = Mutex::new(());
#[derive(Default)]
struct Session {
    apps: HashMap<String, App>,
    removal: Option<removal::Preview>,
    checks: HashMap<String, updates::Offer>,
    handed: HashMap<String, String>,
}
fn session() -> Result<std::sync::MutexGuard<'static, Session>, String> {
    STORE
        .lock()
        .map_err(|_| "应用列表暂时不可用，请重新启动".into())
}
fn token() -> String {
    Uuid::new_v4().to_string()
}
fn param<'a>(args: &'a Value, name: &str) -> Result<&'a str, String> {
    args.get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| STALE.into())
}
fn selected(id: &str) -> Result<App, String> {
    let app = session()?.apps.get(id).cloned().ok_or(STALE)?;
    app.validate()?;
    Ok(app)
}

extern "C" {
    fn s16_app_team(path: *const libc::c_char, bundle: *const libc::c_char) -> *mut libc::c_char;
    fn s16_app_icon(path: *const libc::c_char) -> *mut libc::c_char;
    fn s16_app_running(path: *const libc::c_char, bundle: *const libc::c_char) -> libc::c_int;
}
fn native_string(ptr: *mut libc::c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    // SAFETY: both bridges transfer a strdup-allocated NUL-terminated string.
    unsafe {
        let result = CStr::from_ptr(ptr).to_string_lossy().into_owned();
        libc::free(ptr.cast());
        Some(result)
    }
}
fn c_path(path: &Path) -> CString {
    CString::new(path.as_os_str().as_bytes()).expect("filesystem path")
}
fn team(path: &Path, bundle: &str) -> Option<String> {
    let id = CString::new(bundle).ok()?;
    // SAFETY: both strings live for the duration of the synchronous call.
    native_string(unsafe { s16_app_team(c_path(path).as_ptr(), id.as_ptr()) })
}
fn icon(path: &Path) -> Option<String> {
    // SAFETY: the bridge copies its result, and does not retain the input.
    native_string(unsafe { s16_app_icon(c_path(path).as_ptr()) })
}

#[derive(Clone, PartialEq, Eq, Debug, Hash)]
struct Stamp {
    device: u64,
    inode: u64,
    mode: u32,
    length: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}
impl From<&fs::Metadata> for Stamp {
    fn from(m: &fs::Metadata) -> Self {
        Self {
            device: m.dev(),
            inode: m.ino(),
            mode: m.mode(),
            length: m.len(),
            modified: (m.mtime(), m.mtime_nsec()),
            changed: (m.ctime(), m.ctime_nsec()),
        }
    }
}
fn physical(path: &Path) -> bool {
    path.is_absolute() && path.canonicalize().ok().as_deref() == Some(path)
}
fn stamp(path: &Path) -> Option<Stamp> {
    let meta = path.symlink_metadata().ok()?;
    (physical(path) && (meta.is_dir() || meta.is_file())).then(|| Stamp::from(&meta))
}
fn limited_file(path: &Path, max: u64) -> Option<Vec<u8>> {
    if !physical(path) {
        return None;
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > max {
        return None;
    }
    let mut data = Vec::new();
    file.take(max + 1).read_to_end(&mut data).ok()?;
    (data.len() as u64 <= max).then_some(data)
}
fn bundle_id(id: &str) -> bool {
    id.len() <= 220
        && id.contains('.')
        && id.split('.').all(|part| {
            !part.is_empty() && part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
}
fn plain(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 512
        && !text
            .chars()
            .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
}
#[derive(Clone, Debug, PartialEq)]
enum Channel {
    Store,
    Brew { program: PathBuf, token: String },
    Sparkle { feed: String, key: bool },
    Electron(Option<String>),
    Vendor,
}
impl Channel {
    fn label(&self) -> &'static str {
        match self {
            Self::Store => "App Store",
            Self::Brew { .. } => "Homebrew",
            Self::Sparkle { .. } => "Sparkle",
            Self::Electron(_) => "Electron",
            Self::Vendor => "独立安装",
        }
    }
}
#[derive(Clone, Serialize)]
struct App {
    id: String,
    name: String,
    path: PathBuf,
    bundle: String,
    version: String,
    build: String,
    source: &'static str,
    blocked: Option<String>,
    removal_note: Option<String>,
    checkable: bool,
    #[serde(skip)]
    channel: Channel,
    #[serde(skip)]
    identity: Vec<Stamp>,
    #[serde(skip)]
    executable: Option<PathBuf>,
    #[serde(skip)]
    duplicate: bool,
}
impl App {
    fn validate(&self) -> Result<(), String> {
        if self.identity.is_empty()
            || self.identity != identity(&self.path, self.executable.as_deref()).ok_or(STALE)?
        {
            return Err(STALE.into());
        }
        Ok(())
    }
    fn mutable(&self) -> Result<(), String> {
        self.validate()?;
        if let Some(text) = &self.blocked {
            return Err(text.clone());
        }
        if super::protected(&self.path) {
            return Err("应用与受保护的归档目录重叠".into());
        }
        Ok(())
    }
    fn require_stopped(&self) -> Result<(), String> {
        let bundle = CString::new(self.bundle.as_str()).map_err(|_| STALE)?;
        // SAFETY: native function borrows both strings for this call only.
        match unsafe { s16_app_running(c_path(&self.path).as_ptr(), bundle.as_ptr()) } {
            0 => Ok(()),
            1 => Err("请先退出应用及其后台进程，再重试".into()),
            _ => Err("无法确认运行状态，已停止操作".into()),
        }
    }
}
fn identity(path: &Path, executable: Option<&Path>) -> Option<Vec<Stamp>> {
    let mut ids = vec![stamp(path)?, stamp(&path.join("Contents/Info.plist"))?];
    if let Some(exe) = executable {
        ids.push(stamp(exe)?);
    }
    Some(ids)
}
fn app_at(path: &Path, system: bool, brew: Option<&Channel>) -> Option<App> {
    if !physical(path) || !path.is_dir() || super::protected(path) {
        return None;
    }
    let info = path.join("Contents/Info.plist");
    let old = stamp(&info)?;
    let data = limited_file(&info, 4 * 1024 * 1024)?;
    let dict: plist::Dictionary = plist::from_bytes(&data).ok()?;
    let text = |key: &str| {
        dict.get(key)
            .and_then(plist::Value::as_string)
            .filter(|s| plain(s))
            .unwrap_or("")
    };
    let bundle = text("CFBundleIdentifier").to_string();
    let name = [
        text("CFBundleDisplayName"),
        text("CFBundleName"),
        path.file_stem()?.to_str()?,
    ]
    .into_iter()
    .find(|n| plain(n))?
    .to_owned();
    let binary = text("CFBundleExecutable");
    let executable =
        (!binary.is_empty() && !binary.contains('/') && binary != ".." && binary != ".")
            .then(|| path.join("Contents/MacOS").join(binary))
            .filter(|p| physical(p) && p.is_file());
    let identity = identity(path, executable.as_deref())?;
    if identity[1] != old {
        return None;
    }
    let version = text("CFBundleShortVersionString").to_string();
    let build = text("CFBundleVersion").to_string();
    let blocked = if system || bundle.to_ascii_lowercase().starts_with("com.apple.") {
        Some("系统或 Apple 应用，请使用系统提供的管理方式")
    } else if bundle.eq_ignore_ascii_case(SELF)
        || std::env::current_exe().is_ok_and(|p| p.starts_with(path))
    {
        Some("不能在此更改归档助手本身")
    } else if !bundle_id(&bundle) || executable.is_none() || text("CFBundlePackageType") != "APPL" {
        Some("缺少可验证的应用标识或可执行文件")
    } else {
        None
    }
    .map(str::to_owned);
    let feed = text("SUFeedURL");
    let channel = if let Some(b) = brew {
        b.clone()
    } else if path.join("Contents/_MASReceipt/receipt").is_file() {
        Channel::Store
    } else if !feed.is_empty() {
        Channel::Sparkle {
            feed: feed.into(),
            key: STANDARD
                .decode(text("SUPublicEDKey"))
                .is_ok_and(|k| k.len() == 32),
        }
    } else if path
        .join("Contents/Frameworks/Electron Framework.framework")
        .is_dir()
    {
        Channel::Electron(updates::github_repo(path))
    } else {
        Channel::Vendor
    };
    let special = [
        "Contents/Library/SystemExtensions",
        "Contents/Library/LaunchDaemons",
        "Contents/Library/LaunchServices",
        "Contents/Library/PrivilegedHelperTools",
    ]
    .iter()
    .any(|p| path.join(p).exists())
        || dict.contains_key("SMPrivilegedExecutables")
        || has_uninstaller(path);
    let removal_note = if let Channel::Brew { token, .. } = &channel {
        Some(format!(
            "由 Homebrew 管理。请在终端运行 brew uninstall --cask {token}，避免留下失效记录。"
        ))
    } else if special {
        Some("检测到专用卸载程序、特权服务或系统扩展，请使用开发者提供的卸载方式。".into())
    } else {
        None
    };
    let source = if system { "macOS" } else { channel.label() };
    let checkable =
        blocked.is_none() && !matches!(channel, Channel::Vendor | Channel::Electron(None));
    Some(App {
        id: token(),
        path: path.into(),
        bundle,
        name,
        version,
        build,
        source,
        blocked,
        removal_note,
        checkable,
        identity,
        executable,
        channel,
        duplicate: false,
    })
}
fn has_uninstaller(app: &Path) -> bool {
    [
        app.join("Contents"),
        app.join("Contents/Resources"),
        app.join("Contents/MacOS"),
    ]
    .into_iter()
    .any(|dir| {
        physical(&dir)
            && fs::read_dir(dir).is_ok_and(|entries| {
                entries.flatten().any(|e| {
                    let name = e.file_name().to_string_lossy().to_lowercase();
                    (name.contains("uninstall") || name.contains("卸载"))
                        && [".app", ".pkg", ".command", ".sh"]
                            .iter()
                            .any(|s| name.ends_with(s))
                })
            })
    })
}
fn roots() -> Vec<(PathBuf, bool)> {
    let mut dirs = vec![
        (PathBuf::from("/Applications"), false),
        (PathBuf::from("/System/Applications"), true),
    ];
    if let Some(home) = dirs::home_dir() {
        dirs.push((home.join("Applications"), false));
    }
    dirs
}
fn inventory(roots: &[(PathBuf, bool)], brews: &HashMap<PathBuf, Channel>) -> (Vec<App>, usize) {
    let mut apps = Vec::new();
    let mut skipped = 0;
    let mut counts = HashMap::<String, usize>::new();
    for (root, system) in roots {
        if !physical(root) {
            if root.exists() {
                skipped += 1;
            }
            continue;
        }
        let mut it = WalkDir::new(root)
            .min_depth(1)
            .max_depth(3)
            .same_file_system(true)
            .into_iter();
        while let Some(entry) = it.next() {
            let Ok(entry) = entry else {
                skipped += 1;
                continue;
            };
            if !entry.file_type().is_dir() {
                continue;
            }
            let path = entry.path();
            if entry.file_name().as_bytes().starts_with(b".") || super::protected(path) {
                it.skip_current_dir();
                continue;
            }
            if !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("app"))
            {
                continue;
            }
            it.skip_current_dir();
            if let Some(app) = app_at(path, *system, brews.get(path)) {
                *counts.entry(app.bundle.to_lowercase()).or_default() += 1;
                apps.push(app);
            } else {
                skipped += 1;
            }
        }
    }
    for app in &mut apps {
        app.duplicate = counts[&app.bundle.to_lowercase()] > 1;
    }
    apps.sort_by_cached_key(|app| app.name.to_lowercase());
    (apps, skipped)
}
fn list() -> Reply {
    let (apps, skipped) = inventory(&roots(), &updates::brews());
    let result = json!({"apps":apps,"skipped":skipped});
    *session()? = Session {
        apps: apps.into_iter().map(|app| (app.id.clone(), app)).collect(),
        ..Session::default()
    };
    Ok(result)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Tree {
    bytes: u64,
    complete: bool,
    fingerprint: u64,
}
fn measure(path: &Path) -> Tree {
    let mut digest = DefaultHasher::new();
    let mut complete = true;
    let mut bytes = 0u64;
    let mut seen = HashSet::new();
    let device = path.symlink_metadata().ok().map(|m| m.dev());
    for (n, entry) in WalkDir::new(path)
        .follow_root_links(false)
        .same_file_system(true)
        .sort_by_file_name()
        .into_iter()
        .enumerate()
    {
        if n >= 300_000 {
            complete = false;
            break;
        }
        let Ok(entry) = entry else {
            complete = false;
            continue;
        };
        let Ok(meta) = entry.path().symlink_metadata() else {
            complete = false;
            continue;
        };
        if Some(meta.dev()) != device {
            complete = false;
            continue;
        }
        entry.path().hash(&mut digest);
        Stamp::from(&meta).hash(&mut digest);
        if meta.is_file() && (meta.nlink() == 1 || seen.insert(meta.ino())) {
            bytes = bytes.saturating_add(meta.len());
        }
    }
    Tree {
        bytes,
        complete,
        fingerprint: digest.finish(),
    }
}
fn details(args: &Value) -> Reply {
    let ids = args["ids"]
        .as_array()
        .filter(|a| a.len() <= 8)
        .ok_or(STALE)?;
    let mut results = Vec::new();
    for id in ids {
        let Ok(app) = selected(id.as_str().ok_or(STALE)?) else {
            continue;
        };
        if super::protected(&app.path) {
            continue;
        }
        let tree = measure(&app.path);
        app.validate()?;
        results.push(
            json!({"id":app.id,"bytes":tree.bytes,"partial":!tree.complete,"icon":icon(&app.path)}),
        );
    }
    Ok(json!(results))
}

pub fn handle(action: &str, args: &Value) -> Reply {
    let _lock = if matches!(
        action,
        "applications.list"
            | "applications.uninstall"
            | "applications.install"
            | "applications.check"
            | "applications.handoff"
            | "applications.verify"
            | "applications.preview"
    ) {
        Some(CHANGES.try_lock().map_err(|_| "另一个应用操作尚未完成")?)
    } else {
        None
    };
    match action {
        "applications.list" => list(),
        "applications.details" => details(args),
        "applications.uninstall" => removal::uninstall(args),
        "applications.preview" => removal::preview(selected(param(args, "id")?)?),
        "applications.check" => updates::check(selected(param(args, "id")?)?, args),
        "applications.install" => {
            updates::install(selected(param(args, "id")?)?, param(args, "ticket")?)
        }
        "applications.handoff" => updates::handoff(selected(param(args, "id")?)?),
        "applications.verify" => updates::verify(param(args, "id")?),
        "applications.reveal" => {
            super::reveal(&selected(param(args, "id")?)?.path)?;
            Ok(Value::Null)
        }
        _ => Err("未知的软件管理操作".into()),
    }
}
#[cfg(test)]
mod tests;
