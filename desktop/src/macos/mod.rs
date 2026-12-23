//! Only compiled into the macOS desktop build. No generic shell or path-based
//! deletion command is exposed to the webview.
mod applications;
mod cleaner;
mod disk;
mod maintenance;
mod metrics;

use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::HashSet,
    ffi::{CStr, CString},
    fs,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{LazyLock, RwLock},
};

type Reply = Result<Value, String>;

pub fn handle(action: &str, args: &Value) -> Reply {
    match action.split_once('.').map(|(module, _)| module) {
        Some("disk") => disk::handle(action, args),
        Some("maintenance") => maintenance::handle(action, args),
        Some("cleaner") => cleaner::handle(action, args),
        Some("applications") => applications::handle(action, args),
        Some("metrics") => metrics::handle(action, args),
        _ => Err("未知的 Mac 工具操作".into()),
    }
}

#[derive(Deserialize)]
struct ArchiveRoot {
    archive: PathBuf,
}

// Never replay interrupted moves or create a history directory when scanning.
fn previous_archives(state: &Path) -> HashSet<PathBuf> {
    let mut roots = HashSet::from([state.to_owned()]);
    if let Ok(entries) = fs::read_dir(state.join("history")) {
        for entry in entries.flatten() {
            if entry.path().extension().is_some_and(|x| x == "json")
                && entry.file_type().is_ok_and(|t| t.is_file())
            {
                if let Some(batch) = fs::File::open(entry.path()).ok().and_then(|file| {
                    serde_json::from_reader::<_, ArchiveRoot>(std::io::BufReader::new(file)).ok()
                }) {
                    roots.insert(batch.archive);
                }
            }
        }
    }
    roots
}

static ARCHIVES: LazyLock<RwLock<HashSet<PathBuf>>> = LazyLock::new(|| {
    let mut roots = HashSet::new();
    #[cfg(not(test))]
    if let Ok(state) = doc_archive::state_dir() {
        roots = previous_archives(&state);
    }
    if let Some(home) = dirs::home_dir() {
        roots.insert(home.join("Library/Application Support/cloud.1516.docarchive"));
    }
    RwLock::new(roots)
});

pub fn protect_archive(path: &Path) {
    if let Ok(mut dirs) = ARCHIVES.write() {
        dirs.insert(path.to_path_buf());
    }
}

// A destination may be typed but not previewed yet. It can only add
// exclusions. Refresh history before writes to include recent CLI batches.
pub fn prepare_exclusions(action: &str, archive: Option<&Path>) -> Result<(), String> {
    let writing = matches!(
        action,
        "cleaner.apply" | "applications.install" | "applications.uninstall"
    );
    if let Some(root) = archive.filter(|p| !p.as_os_str().is_empty()) {
        match root.canonicalize() {
            Ok(path) if path.is_dir() => protect_archive(&path),
            _ if writing => {
                return Err(
                    "无法核实归档库路径，请回到「整理文档」检查或清空归档库，再重试。".into(),
                )
            }
            _ => {}
        }
    }
    #[cfg(not(test))]
    if writing {
        let history = previous_archives(&doc_archive::state_dir()?);
        ARCHIVES
            .write()
            .map_err(|_| "无法核实归档库")?
            .extend(history);
    }
    Ok(())
}

fn protected(path: &Path) -> bool {
    ARCHIVES.read().map_or(true, |dirs| {
        dirs.iter()
            .any(|root| path.starts_with(root) || root.starts_with(path))
    })
}

extern "C" {
    fn archive_move_to_trash(path: *const libc::c_char, failure: *mut *mut libc::c_char) -> bool;
}

fn trash(path: &Path) -> Result<(), String> {
    if !path.is_absolute() || protected(path) || path.canonicalize().ok().as_deref() != Some(path) {
        return Err("受保护的路径或路径已改变，未移入废纸篓".into());
    }
    let name = CString::new(path.as_os_str().as_bytes()).map_err(|_| "无效路径")?;
    // SAFETY: both pointers are valid through the call. A non-null error
    // is a strdup'd description, freed exactly once here.
    unsafe {
        let mut error = std::ptr::null_mut();
        if archive_move_to_trash(name.as_ptr(), &mut error) {
            return Ok(());
        }
        if error.is_null() {
            return Err("无法移入废纸篓".into());
        }
        let message = CStr::from_ptr(error).to_string_lossy().into_owned();
        libc::free(error.cast());
        Err(message)
    }
}

fn reveal(path: &Path) -> Result<(), String> {
    if path.is_absolute()
        && path.exists()
        && Command::new("/usr/bin/open")
            .arg("-R")
            .arg(path)
            .status()
            .is_ok_and(|s| s.success())
    {
        Ok(())
    } else {
        Err("无法在访达中定位，文件可能已被移走".into())
    }
}

fn space(path: &Path) -> Option<(u64, u64)> {
    let name = CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: statfs fills the output struct on success and borrows name.
    unsafe {
        let mut stats = std::mem::MaybeUninit::<libc::statfs>::uninit();
        if libc::statfs(name.as_ptr(), stats.as_mut_ptr()) != 0 {
            return None;
        }
        let stats = stats.assume_init();
        if stats.f_flags & libc::MNT_LOCAL as u32 == 0 {
            return None;
        }
        let block = u64::from(stats.f_bsize);
        Some((
            block.saturating_mul(stats.f_blocks),
            block.saturating_mul(stats.f_bavail),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn protects_unpreviewed_destinations_and_blocks_writes_if_unresolved() {
        let temp = tempfile::tempdir_in(".").unwrap();
        let path = Path::new(".").join(temp.path().file_name().unwrap());
        prepare_exclusions("cleaner.scan", Some(&path)).unwrap();
        assert!(protected(&temp.path().canonicalize().unwrap().join("file")));
        let missing = path.join("missing");
        for action in [
            "cleaner.apply",
            "applications.uninstall",
            "applications.install",
        ] {
            assert!(prepare_exclusions(action, Some(&missing)).is_err());
            assert!(prepare_exclusions(action, Some(Path::new(""))).is_ok());
            assert!(prepare_exclusions(action, None).is_ok());
        }
    }

    #[test]
    fn protects_archives_without_reading_or_repairing_their_contents() {
        let fixture = tempfile::tempdir().unwrap();
        let state = fixture.path().join("db");
        let archive = fixture.path().join("archive");
        fs::create_dir_all(state.join("history")).unwrap();
        fs::write(
            state.join("history/test.json"),
            serde_json::json!({"archive":archive,"items":[]}).to_string(),
        )
        .unwrap();
        let roots = previous_archives(&state);
        assert!(roots.contains(&archive) && roots.contains(&state));
        protect_archive(&archive);
        assert!(protected(&archive.join("nested")));
        assert!(protected(fixture.path()));
        assert!(!protected(&fixture.path().join("archive2")));
        assert!(trash(&archive).is_err());
        assert!(space(fixture.path()).unwrap().0 > 0);
        assert!(handle("open.shell", &Value::Null).is_err());
    }
}
