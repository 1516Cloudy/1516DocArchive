//! A preview is a snapshot. Nothing here creates directories or moves files.
use crate::{
    classify::{self, Model, Rule},
    Entry,
};
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};
use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;
use walkdir::WalkDir;

#[derive(Clone, Debug, Serialize)]
pub struct Plan {
    pub id: String,
    pub archive: PathBuf,
    pub entries: Vec<Entry>,
    pub warnings: Vec<String>,
    pub skipped: usize,
}

const MAX_FILES: usize = 10000;
pub(crate) fn valid_label(s: &str) -> bool {
    let stem = s.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CLOCK$" | "CONIN$" | "CONOUT$"
    ) || (stem.starts_with("COM") || stem.starts_with("LPT"))
        && stem.chars().count() == 4
        && stem.ends_with(|c: char| c.is_ascii_digit() || "¹²³".contains(c));
    !reserved
        && !s.is_empty()
        && s.trim() == s
        && !s.starts_with('.')
        && !s.ends_with('.')
        && s.chars().count() <= 48
        && !s.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        && !s.chars().any(char::is_control)
}

fn key(p: &Path) -> String {
    p.to_string_lossy().nfc().collect::<String>().to_lowercase()
}

fn available(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(false),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(e) => Err(format!("无法检查 {}，{e}", path.display())),
    }
}

fn ensure_directory(p: &Path) -> Result<(), String> {
    if !available(p)? && !p.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return Err(format!(
            "目录被文件或链接占用，请调整归档库中的 {}",
            p.display()
        ));
    }
    Ok(())
}

fn set_target(
    entry: &mut Entry,
    root: &Path,
    project: &str,
    category: &str,
    used: &mut HashSet<String>,
) -> Result<(), String> {
    if !valid_label(project) || !valid_label(category) {
        return Err("项目和分类需为 1–48 字的有效文件夹名称，不能包含路径或保留名称".into());
    }
    let parent = root.join(project);
    ensure_directory(&parent)?;
    let parent = parent.join(category);
    ensure_directory(&parent)?;
    let source = &entry.source;
    let original = source.file_name().ok_or("源文件名无效")?;
    let stem = source.file_stem().unwrap_or(original).to_string_lossy();
    let ext = source
        .extension()
        .map(|s| format!(".{}", s.to_string_lossy()))
        .unwrap_or_default();
    for n in 1..=100_000 {
        let target = if n == 1 {
            parent.join(original)
        } else {
            parent.join(format!("{stem} ({n}){ext}"))
        };
        let k = key(&target);
        if !used.contains(&k) && available(&target)? {
            entry.target = target;
            entry.conflict = n > 1;
            used.insert(k);
            return Ok(());
        }
    }
    Err(format!("同名文件过多，请另选归档库，{}", source.display()))
}

impl Plan {
    pub fn revise(&mut self, index: usize, project: &str, category: &str) -> Result<(), String> {
        let mut used = self
            .entries
            .iter()
            .enumerate()
            .filter(|(idx, _)| *idx != index)
            .map(|(_, e)| key(&e.target))
            .collect();
        let e = self
            .entries
            .get_mut(index)
            .ok_or("条目不存在，请重新预览")?;
        set_target(e, &self.archive, project, category, &mut used)?;
        e.reason = "手动调整".into();
        Ok(())
    }
    pub fn selected(&self, indices: &[usize]) -> Result<Vec<Entry>, String> {
        let mut seen = HashSet::new();
        if indices.is_empty()
            || indices
                .iter()
                .any(|&i| i >= self.entries.len() || !seen.insert(i))
        {
            return Err("选择为空或已失效，请重新选择".into());
        }
        Ok(indices.iter().map(|&i| self.entries[i].clone()).collect())
    }
}

fn checked_path(path: &Path) -> Result<PathBuf, String> {
    if path.as_os_str().is_empty() {
        return Err("请选择有效路径".into());
    }
    if path
        .symlink_metadata()
        .map_err(|e| format!("{}，{e}", path.display()))?
        .is_symlink()
    {
        return Err(format!("请选择原始路径，跳过链接 {}", path.display()));
    }
    path.canonicalize()
        .map_err(|e| format!("无法打开 {}，{e}", path.display()))
}

fn ignored(name: &str, dir: bool) -> bool {
    name.starts_with('.')
        || name.starts_with("~$")
        || matches!(name, "Thumbs.db" | "desktop.ini")
        || dir
            && (matches!(name, "node_modules" | "__MACOSX")
                || [
                    ".app",
                    ".bundle",
                    ".framework",
                    ".photoslibrary",
                    ".xcodeproj",
                    ".pages",
                    ".numbers",
                    ".key",
                ]
                .iter()
                .any(|e| name.to_lowercase().ends_with(e)))
}

pub fn preview(
    sources: &[PathBuf],
    archive: &Path,
    rules: &[Rule],
    model: Option<&Model>,
) -> Result<Plan, String> {
    if sources.is_empty() {
        return Err("先选择待整理的文件或文件夹".into());
    }
    for rule in rules {
        if rule.keyword.trim().is_empty()
            || !valid_label(&rule.project)
            || !valid_label(&rule.category)
        {
            return Err(format!(
                "请检查规则「{}」的关键词、项目与分类名称",
                rule.keyword
            ));
        }
    }
    let archive = checked_path(archive)?;
    if !archive.is_dir() || archive.to_str().is_none() {
        return Err("归档库必须是可访问的文件夹".into());
    }
    let state = crate::state_dir()?.canonicalize().ok();
    if state.as_ref().is_some_and(|s| archive.starts_with(s)) {
        return Err("请勿选择应用数据目录作为归档库".into());
    }
    let mut existing = fs::read_dir(&archive)
        .map_err(|e| format!("无法读取归档库，{e}"))?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|m| m.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|s| valid_label(s))
        .collect::<Vec<_>>();
    existing.sort();
    let mut skipped = 0;
    let mut warnings = Vec::new();
    let mut found = BTreeMap::new();
    for input in sources {
        let root = checked_path(input)?;
        if root.starts_with(&archive) {
            return Err("待整理内容不能是归档库本身或库内的文件，请另选来源".into());
        }
        let base = if root.is_file() {
            root.parent().ok_or("源文件路径无效")?
        } else {
            &root
        };
        let iter = WalkDir::new(&root)
            .follow_links(false)
            .follow_root_links(false)
            .sort_by_file_name()
            .into_iter();
        for item in iter.filter_entry(|e| {
            let allowed = e.path() != archive
                && !state.as_ref().is_some_and(|s| e.path().starts_with(s))
                && !e.file_type().is_symlink()
                && e.file_name()
                    .to_str()
                    .is_some_and(|name| !ignored(name, e.file_type().is_dir()));
            if !allowed {
                skipped += 1;
            }
            allowed
        }) {
            let file = match item {
                Ok(f) => f,
                Err(e) => {
                    if warnings.len() < 5 {
                        warnings.push(format!("无法读取，已跳过 {e}"));
                    }
                    continue;
                }
            };
            if !file.file_type().is_file() {
                continue;
            }
            let path = file.path();
            if path.to_str().is_none() {
                continue;
            }
            let relative = path
                .strip_prefix(base)
                .map_err(|e| e.to_string())?
                .to_owned();
            let meta = file.metadata().map_err(|e| e.to_string())?;
            let stamp = meta
                .modified()
                .map_err(|e| e.to_string())?
                .duration_since(UNIX_EPOCH)
                .map_err(|_| format!("修改时间异常，{}", path.display()))?
                .as_nanos();
            found
                .entry(path.to_owned())
                .or_insert((relative, meta.len(), stamp as u64));
            if found.len() > MAX_FILES {
                return Err(format!("单次最多预览 {MAX_FILES} 份文件，请分文件夹整理"));
            }
        }
    }
    if found.is_empty() {
        return Err("没有可整理的文件。请检查文件夹权限、隐藏文件或符号链接。".into());
    }
    let files = found
        .iter()
        .map(|(source, (relative, _, _))| (source.clone(), relative.clone()))
        .collect::<Vec<_>>();
    let (choices, notices) = classify::classify(&files, &existing, rules, model);
    warnings.extend(notices);
    let mut used = HashSet::new();
    let mut entries = Vec::with_capacity(files.len());
    for ((source, (_, size, modified_ns)), choice) in found.into_iter().zip(choices) {
        let mut entry = Entry {
            source,
            target: PathBuf::new(),
            size,
            modified_ns,
            reason: choice.reason,
            conflict: false,
        };
        let project = if valid_label(&choice.project) {
            &choice.project
        } else {
            "未分类"
        };
        let category = if valid_label(&choice.category) {
            &choice.category
        } else {
            "其他资料"
        };
        set_target(&mut entry, &archive, project, category, &mut used)?;
        entries.push(entry);
    }
    Ok(Plan {
        id: Uuid::new_v4().to_string(),
        archive,
        entries,
        warnings,
        skipped,
    })
}
