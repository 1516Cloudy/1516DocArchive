//! A batch is saved before any source name is removed. Recovery only inspects
//! interrupted batches. It never resumes a move on the user's behalf.
use crate::{Entry, Mode};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, BufReader, BufWriter, Error, ErrorKind, Write},
    path::{Component, Path, PathBuf},
    sync::Mutex,
    time::UNIX_EPOCH,
};
use tempfile::NamedTempFile;
use uuid::Uuid;

static OPERATIONS: Mutex<()> = Mutex::new(());

#[derive(Debug, Serialize, Deserialize)]
pub struct Batch {
    pub id: String,
    pub created_at: String,
    pub mode: Mode,
    pub archive: PathBuf,
    pub items: Vec<Item>,
    pending: Option<Action>,
}

#[derive(Debug, Serialize, Deserialize, Clone, Copy)]
enum Action {
    Apply,
    Undo,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Item {
    pub source: PathBuf,
    pub target: PathBuf,
    pub error: Option<String>,
    pub undo_error: Option<String>,
    pub undone: bool,
    size: u64,
    modified_ns: u64,
    sha256: Option<String>,
}

fn directory(path: &Path) -> io::Result<()> {
    if !path.is_absolute() || !path.symlink_metadata()?.is_dir() || path.canonicalize()? != path {
        return Err(Error::other("目录路径已变更或包含链接"));
    }
    Ok(())
}

fn destination(archive: &Path, target: &Path, create: bool) -> io::Result<()> {
    let relative = target
        .strip_prefix(archive)
        .map_err(|_| Error::other("目标不在归档库内"))?;
    if relative.file_name().is_none()
        || relative
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(Error::other("无效的归档路径"));
    }
    // Do not use create_dir_all: each existing component must be checked before
    // creating anything beneath it, including on a second run of the same plan.
    directory(archive)?;
    let mut parent = archive.to_owned();
    for part in relative.parent().unwrap() {
        parent.push(part);
        if create {
            match fs::create_dir(&parent) {
                Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(e),
                _ => (),
            }
        }
        directory(&parent)?;
    }
    Ok(())
}

impl Item {
    fn check(&self, path: &Path) -> io::Result<()> {
        let meta = path.symlink_metadata()?;
        if !meta.is_file() || path.canonicalize()? != path {
            return Err(Error::other("仅支持普通文件，不能使用链接"));
        }
        let modified = meta
            .modified()?
            .duration_since(UNIX_EPOCH)
            .map_err(Error::other)?;
        if meta.len() != self.size || modified.as_nanos() != u128::from(self.modified_ns) {
            return Err(Error::other("文件已发生变化，请重新检查"));
        }
        Ok(())
    }

    fn digest(&self, path: &Path) -> io::Result<String> {
        self.check(path)?;
        let mut hash = Sha256::new();
        io::copy(&mut File::open(path)?, &mut hash)?;
        self.check(path)?;
        Ok(format!("{:x}", hash.finalize()))
    }

    fn verify(&self, path: &Path) -> io::Result<()> {
        if self.sha256.as_ref() != Some(&self.digest(path)?) {
            return Err(Error::other("文件内容已变更，已保留原处"));
        }
        Ok(())
    }

    fn apply(&self, mode: Mode, archive: &Path) -> io::Result<()> {
        self.check(&self.source)?;
        destination(archive, &self.target, true)?;
        if mode == Mode::Move {
            return self.relocate(&self.source, &self.target);
        }
        // Publish the copy only after it is complete. persist_noclobber also
        // protects files created by another process since the preview.
        let temp = NamedTempFile::new_in(self.target.parent().unwrap())?;
        if fs::copy(&self.source, temp.path())? != self.size {
            return Err(Error::other("复制期间文件大小发生变化"));
        }
        self.check(&self.source)?;
        temp.as_file().sync_all()?;
        temp.persist_noclobber(&self.target).map_err(|e| e.error)?;
        Ok(())
    }

    fn undo(&self, archive: &Path) -> io::Result<()> {
        destination(archive, &self.target, false)?;
        directory(
            self.source
                .parent()
                .ok_or_else(|| Error::other("原目录无效"))?,
        )?;
        self.verify(&self.target)?;
        self.relocate(&self.target, &self.source)
    }

    fn relocate(&self, from: &Path, to: &Path) -> io::Result<()> {
        // Unlike rename, hard_link never replaces an existing destination. It
        // keeps metadata and extended attributes. Refuse a lossy cross-volume move.
        fs::hard_link(from, to).map_err(|e| match e.kind() {
            ErrorKind::AlreadyExists => Error::other("目标位置已有同名文件，未覆盖"),
            _ => Error::other(format!(
                "无法建立硬链接，跨盘或不支持硬链接时请使用复制（{e}）"
            )),
        })?;
        sync_parent(to)?;
        self.check(to)?;
        self.check(from)?;
        if !same_file::is_same_file(from, to)? {
            return Err(Error::other("文件已被替换，已保留两处文件"));
        }
        fs::remove_file(from).map_err(|e| {
            Error::other(format!(
                "两处文件仍为同一文件的硬链接，无法移除原路径（{e}）"
            ))
        })
    }
}

fn sync_parent(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    File::open(path.parent().unwrap())?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn store(state: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(state)?;
    let dir = state.canonicalize()?.join("history");
    fs::create_dir_all(&dir)?;
    directory(&dir)?;
    Ok(dir)
}

impl Batch {
    fn save(&self, dir: &Path) -> io::Result<()> {
        let file = NamedTempFile::new_in(dir)?;
        let mut writer = BufWriter::new(file.as_file());
        serde_json::to_writer(&mut writer, self)?;
        writer.flush()?;
        drop(writer);
        file.as_file().sync_all()?;
        let path = dir.join(format!("{}.json", self.id));
        file.persist(&path).map_err(|e| e.error)?;
        sync_parent(&path)
    }

    fn load(path: &Path) -> io::Result<Self> {
        if !path.symlink_metadata()?.is_file() {
            return Err(Error::other("历史记录无效"));
        }
        let mut batch: Batch = serde_json::from_reader(BufReader::new(File::open(path)?))?;
        if path.file_stem() != Some(batch.id.as_ref()) || Uuid::try_parse(&batch.id).is_err() {
            return Err(Error::other("历史记录编号不符"));
        }
        if let Some(action) = batch.pending.take() {
            for item in &mut batch.items {
                if item.error.is_some() || item.undone {
                    continue;
                }
                match action {
                    Action::Apply => {
                        if batch.mode == Mode::Copy
                            || !matches!(item.source.try_exists(), Ok(false))
                            || item.verify(&item.target).is_err()
                        {
                            item.error = Some("上次归档中断，请核对两处文件".into());
                        }
                    }
                    Action::Undo => {
                        if matches!(item.target.try_exists(), Ok(false))
                            && item.verify(&item.source).is_ok()
                        {
                            item.undone = true;
                            item.undo_error = None;
                        } else {
                            item.undo_error = Some("上次撤销中断，请核对后重试".into());
                        }
                    }
                }
            }
        }
        Ok(batch)
    }
}

fn locked<T>(operation: impl FnOnce() -> io::Result<T>) -> Result<T, String> {
    let _guard = OPERATIONS.lock().unwrap_or_else(|e| e.into_inner());
    operation().map_err(|e| e.to_string())
}

pub fn apply(entries: &[Entry], mode: Mode, archive: &Path, state: &Path) -> Result<Batch, String> {
    locked(|| {
        if entries.is_empty() {
            return Err(Error::other("没有选中任何文件"));
        }
        directory(archive)?;
        let dir = store(state)?;
        let private = dir.parent().unwrap();
        let mut batch = Batch {
            id: Uuid::new_v4().to_string(),
            created_at: Utc::now().to_rfc3339(),
            mode,
            archive: archive.to_owned(),
            items: Vec::with_capacity(entries.len()),
            pending: Some(Action::Apply),
        };
        for entry in entries {
            let mut item = Item {
                source: entry.source.clone(),
                target: entry.target.clone(),
                size: entry.size,
                modified_ns: entry.modified_ns,
                sha256: None,
                error: None,
                undo_error: None,
                undone: false,
            };
            if item.source.starts_with(archive) {
                item.error = Some("不可将归档库作为来源".into());
            } else if item.source.starts_with(private) || item.target.starts_with(private) {
                item.error = Some("不可将应用数据目录用于归档".into());
            } else if mode == Mode::Move {
                match item.digest(&item.source) {
                    Ok(hash) => item.sha256 = Some(hash),
                    Err(e) => item.error = Some(e.to_string()),
                }
            }
            batch.items.push(item);
        }
        batch.save(&dir)?;
        for item in &mut batch.items {
            if item.error.is_none() {
                item.error = item.apply(mode, archive).err().map(|e| e.to_string());
            }
        }
        batch.pending = None;
        batch.save(&dir)?;
        Ok(batch)
    })
}

pub fn history(state: &Path) -> Result<Vec<Batch>, String> {
    locked(|| {
        let mut batches = Vec::new();
        for entry in fs::read_dir(store(state)?)? {
            let path = entry?.path();
            if path.extension().is_some_and(|e| e == "json") {
                batches.push(Batch::load(&path)?);
            }
        }
        batches.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        Ok(batches)
    })
}

pub fn undo(id: &str, state: &Path) -> Result<Batch, String> {
    locked(|| {
        let id = Uuid::try_parse(id).map_err(|_| Error::other("历史记录编号无效"))?;
        let dir = store(state)?;
        let mut batch = Batch::load(&dir.join(format!("{id}.json")))?;
        if batch.mode != Mode::Move {
            return Err(Error::other("仅移动操作支持撤销"));
        }
        batch.pending = Some(Action::Undo);
        batch.save(&dir)?;
        for item in &mut batch.items {
            if item.error.is_none() && !item.undone {
                item.undo_error = item.undo(&batch.archive).err().map(|e| e.to_string());
                item.undone = item.undo_error.is_none();
            }
        }
        batch.pending = None;
        batch.save(&dir)?;
        Ok(batch)
    })
}
