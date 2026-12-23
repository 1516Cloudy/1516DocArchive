//! Scans only known locations. The renderer receives opaque snapshots and
//! numeric file IDs. It cannot supply a path to the trash or reveal operations.
mod sources;
#[cfg(test)]
mod tests;

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use sources::Source;
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, Metadata},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
        Arc, LazyLock, Mutex,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;
use walkdir::WalkDir;

type Reply = Result<Value, String>;
const STALE: &str = "扫描结果已失效，请重新扫描。";
const LIMIT: usize = 100_000;
const PAGE: usize = 40;
const BUSY: &str = "智能清理任务仍在进行，请稍后再试。";

fn uid() -> u32 {
    // SAFETY: geteuid has no parameters, pointers or side effects.
    unsafe { libc::geteuid() }
}
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

struct Context {
    home: PathBuf,
    active: fn() -> Result<Active, String>,
    protected: fn(&Path) -> bool,
    trash: fn(&Path) -> Result<(), String>,
    reveal: fn(&Path) -> Result<(), String>,
    space: fn(&Path) -> Option<(u64, u64)>,
}

#[derive(Default)]
struct Active {
    programs: HashSet<String>,
    files: HashSet<(u64, u64)>,
}
impl Active {
    fn load() -> Result<Self, String> {
        // Request only command names and device/inode identifiers for the current
        // user. No file paths, command lines, contents or environment variables.
        let result = Command::new("/usr/sbin/lsof")
            .args(["-nP", "-w", "+c", "0", "-FpcfDi", "-u", &uid().to_string()])
            .output()
            .map_err(|_| "无法检查运行中的应用，已停止清理。")?;
        let active = Self::parse(&String::from_utf8_lossy(&result.stdout));
        if !result.status.success() || active.files.is_empty() || active.programs.is_empty() {
            return Err("无法确认哪些文件正在使用，已停止清理。".into());
        }
        Ok(active)
    }
    fn parse(list: &str) -> Self {
        let mut result = Self::default();
        let (mut dev, mut ino) = (None, None);
        for line in list.lines() {
            match line.as_bytes().first() {
                Some(b'p' | b'f') => {
                    dev = None;
                    ino = None;
                }
                Some(b'c') => {
                    result.programs.insert(line[1..].to_ascii_lowercase());
                }
                Some(b'D') => {
                    dev = u64::from_str_radix(line[1..].trim_start_matches("0x"), 16).ok()
                }
                Some(b'i') => ino = line[1..].parse().ok(),
                _ => continue,
            }
            if let (Some(d), Some(i)) = (dev, ino) {
                result.files.insert((d, i));
            }
        }
        result
    }
    fn running(&self, s: &Source) -> bool {
        s.programs.iter().any(|p| {
            self.programs.iter().any(|name| {
                name == p
                    || name
                        .strip_prefix(p)
                        .is_some_and(|rest| rest.starts_with([' ', '-', '.']))
            })
        })
    }
}

#[derive(Default)]
struct Progress {
    job: String,
    cancelled: AtomicBool,
    visited: AtomicUsize,
    found: AtomicUsize,
    stage: Mutex<String>,
}
impl Progress {
    fn stopped(&self) -> bool {
        self.cancelled.load(Relaxed)
    }
    fn stage(&self, text: &str) {
        if let Ok(mut label) = self.stage.lock() {
            *label = text.into();
        }
    }
    fn report(&self) -> Value {
        json!({"running":true,"visited":self.visited.load(Relaxed),"found":self.found.load(Relaxed),"stage":self.stage.lock().map(|s|s.clone()).unwrap_or_default()})
    }
}

#[derive(PartialEq, Eq)]
struct Stamp {
    dev: u64,
    ino: u64,
    len: u64,
    mtime: i64,
    mtime_ns: i64,
    ctime: i64,
    ctime_ns: i64,
}
impl Stamp {
    fn of(m: &Metadata) -> Self {
        Self {
            dev: m.dev(),
            ino: m.ino(),
            len: m.len(),
            mtime: m.mtime(),
            mtime_ns: m.mtime_nsec(),
            ctime: m.ctime(),
            ctime_ns: m.ctime_nsec(),
        }
    }
}
struct Item {
    path: PathBuf,
    source: usize,
    stamp: Stamp,
}
struct Snapshot {
    id: String,
    sources: Vec<Source>,
    items: Vec<Item>,
    created: Instant,
}
impl Snapshot {
    fn valid(&self, id: &str) -> bool {
        self.id == id && self.created.elapsed() < Duration::from_secs(30 * 60)
    }
}

#[derive(Default, Serialize)]
struct Skipped {
    active: usize,
    links: usize,
    access: usize,
    protected: usize,
}
#[derive(Default, Serialize)]
struct Totals {
    count: usize,
    bytes: u64,
}

fn ordinary(meta: &Metadata) -> bool {
    // Exclude hard links, immutable files and cloud placeholders (SF_DATALESS).
    use std::os::macos::fs::MetadataExt as AppleExt;
    meta.is_file()
        && meta.uid() == uid()
        && meta.nlink() == 1
        && (AppleExt::st_flags(meta) & (libc::UF_IMMUTABLE | libc::SF_IMMUTABLE | 0x4000_0000)) == 0
}
fn root_safe(ctx: &Context, source: &Source) -> bool {
    sources::directory(&ctx.home, &source.root)
        && !(ctx.protected)(&source.root)
        && source
            .markers
            .iter()
            .all(|p| fs::symlink_metadata(p).is_ok_and(|m| ordinary(&m)))
}
fn scan(
    ctx: &Context,
    job: &Progress,
    projects: &[PathBuf],
) -> Result<(Option<Arc<Snapshot>>, Value), String> {
    job.stage("识别项目与应用目录");
    let sources = sources::discover(ctx, projects, job)?;
    if job.stopped() {
        return Ok((None, json!({"cancelled": true})));
    }
    job.stage("检查应用和文件占用");
    let active = (ctx.active)()?;
    let mut items = Vec::new();
    let mut stats = Skipped::default();
    let mut running = std::collections::BTreeSet::new();
    let mut groups = BTreeMap::<&str, Totals>::new();
    let mut bytes = 0u64;
    let mut limited = false;
    let timestamp = now();
    'source: for (index, source) in sources.iter().enumerate() {
        if job.stopped() {
            break;
        }
        job.stage(source.title);
        if !root_safe(ctx, source) {
            // symlink_metadata only avoids following the final component.
            // Never probe through an unsafe parent just to count skipped roots.
            if !source
                .root
                .parent()
                .is_some_and(|p| sources::directory(&ctx.home, p))
            {
                continue;
            }
            match fs::symlink_metadata(&source.root) {
                Ok(m) if m.is_symlink() => stats.links += 1,
                Ok(_) => stats.protected += 1,
                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => stats.access += 1,
                _ => {}
            }
            continue;
        }
        if active.running(source) {
            running.insert(source.title);
            continue;
        }
        let mut walker = WalkDir::new(&source.root)
            .follow_links(false)
            .follow_root_links(false)
            .same_file_system(true)
            .max_depth(28)
            .into_iter();
        while let Some(next) = walker.next() {
            if job.stopped() {
                break 'source;
            }
            if items.len() >= LIMIT || job.visited.fetch_add(1, Relaxed) >= 1_000_000 {
                limited = true;
                break 'source;
            }
            let Ok(entry) = next else {
                stats.access += 1;
                continue;
            };
            if entry.depth() == 0 {
                continue;
            }
            let path = entry.path();
            if entry.file_type().is_symlink() {
                stats.links += 1;
                continue;
            }
            // AI logs have their own rules and process checks. Never scan them
            // again via the general Library/Logs root.
            let ai_logs = source.group == "logs"
                && entry.depth() == 1
                && matches!(
                    entry
                        .file_name()
                        .to_string_lossy()
                        .to_ascii_lowercase()
                        .as_str(),
                    "com.openai.codex" | "claude" | "codex"
                );
            if ai_logs || sources::forbidden(path) || (ctx.protected)(path) {
                if entry.file_type().is_dir() {
                    walker.skip_current_dir();
                }
                stats.protected += 1;
                continue;
            }
            if !entry.file_type().is_file() {
                continue;
            }
            let Ok(m) = entry.metadata() else {
                stats.access += 1;
                continue;
            };
            if m.nlink() > 1 {
                stats.links += 1;
                continue;
            }
            if !ordinary(&m) || !source.matches(path, &m, timestamp) {
                continue;
            }
            if active.files.contains(&(m.dev(), m.ino())) {
                stats.active += 1;
                continue;
            }
            let total = groups.entry(source.group).or_default();
            total.count += 1;
            total.bytes = total.bytes.saturating_add(m.len());
            bytes = bytes.saturating_add(m.len());
            items.push(Item {
                path: path.to_owned(),
                source: index,
                stamp: Stamp::of(&m),
            });
            job.found.fetch_add(1, Relaxed);
        }
    }
    if job.stopped() {
        return Ok((None, json!({"cancelled":true})));
    }
    let id = Uuid::new_v4().to_string();
    let response = json!({"snapshot":id,"count":items.len(),"bytes":bytes,"groups":groups,"space":(ctx.space)(&ctx.home),"skipped":stats,"running":running,"limited":limited,"visited":job.visited.load(Relaxed)});
    Ok((
        Some(Arc::new(Snapshot {
            id,
            sources,
            items,
            created: Instant::now(),
        })),
        response,
    ))
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Page {
    snapshot: String,
    group: String,
    query: String,
    scope: PathBuf,
    sort: String,
    page: usize,
    bulk: bool,
}
fn page(s: &Snapshot, request: Page) -> Reply {
    if request.query.len() > 1024 {
        return Err("搜索词太长。".into());
    }
    let query = request.query.trim().to_lowercase();
    let mut ids: Vec<_> = s
        .items
        .iter()
        .enumerate()
        .filter(|(_, item)| {
            let source = &s.sources[item.source];
            (request.group.is_empty() || request.group == source.group)
                && (request.scope.as_os_str().is_empty() || item.path.starts_with(&request.scope))
                && (query.is_empty()
                    || source.title.to_lowercase().contains(&query)
                    || item.path.to_string_lossy().to_lowercase().contains(&query))
        })
        .map(|(i, _)| i)
        .collect();
    if request.bulk {
        return Ok(
            json!({"matches":ids.into_iter().map(|i|(i,s.items[i].stamp.len)).collect::<Vec<_>>() }),
        );
    }
    ids.sort_unstable_by(|a, b| {
        let (left, right) = (&s.items[*a], &s.items[*b]);
        match request.sort.as_str() {
            "oldest" => left.stamp.mtime.cmp(&right.stamp.mtime),
            "newest" => right.stamp.mtime.cmp(&left.stamp.mtime),
            "name" => left.path.file_name().cmp(&right.path.file_name()),
            "smallest" => left.stamp.len.cmp(&right.stamp.len),
            _ => right.stamp.len.cmp(&left.stamp.len),
        }
        .then(a.cmp(b))
    });
    let pages = ids.len().div_ceil(PAGE).max(1);
    let number = request.page.min(pages - 1);
    let rows: Vec<_> = ids
        .iter()
        .skip(number * PAGE)
        .take(PAGE)
        .map(|&i| {
            let item = &s.items[i];
            let source = &s.sources[item.source];
            json!({
                "id": i,
                "name": item.path.file_name().unwrap_or_default().to_string_lossy(),
                "path": item.path,
                "size": item.stamp.len,
                "modified": item.stamp.mtime,
                "group": source.group,
                "title": source.title,
                "reason": source.explanation()
            })
        })
        .collect();
    Ok(
        json!({"page":number,"pages":pages,"rows":rows,"count":ids.len(),"bytes":ids.iter().fold(0u64,|n,&i|n.saturating_add(s.items[i].stamp.len))}),
    )
}

fn unchanged(ctx: &Context, item: &Item, source: &Source) -> bool {
    if !root_safe(ctx, source)
        || !item.path.starts_with(&source.root)
        || (ctx.protected)(&item.path)
        || !item
            .path
            .parent()
            .is_some_and(|p| sources::directory(&ctx.home, p))
    {
        return false;
    }
    fs::symlink_metadata(&item.path).is_ok_and(|m| {
        ordinary(&m) && Stamp::of(&m) == item.stamp && source.matches(&item.path, &m, now())
    })
}

fn apply(ctx: &Context, job: &Progress, s: &Snapshot, ids: &[usize]) -> Reply {
    let mut moved = Totals::default();
    let mut failures = Vec::new();
    let mut errors = 0;
    let mut active = (ctx.active)()?;
    let mut refreshed = Instant::now();
    let before = (ctx.space)(&ctx.home);
    let mut blocked = false;
    for &id in ids {
        if job.stopped() {
            break;
        }
        if refreshed.elapsed() > Duration::from_secs(2) {
            let Ok(next) = (ctx.active)() else {
                blocked = true;
                break;
            };
            active = next;
            refreshed = Instant::now();
        }
        if job.stopped() {
            break;
        }
        let item = &s.items[id];
        let source = &s.sources[item.source];
        job.stage(source.title);
        let result =
            if active.running(source) || active.files.contains(&(item.stamp.dev, item.stamp.ino)) {
                Err("应用或文件正在使用".into())
            } else if !unchanged(ctx, item, source) {
                Err("文件或路径已变化、受保护或不可访问".into())
            } else {
                (ctx.trash)(&item.path)
            };
        match result {
            Ok(()) => {
                moved.count += 1;
                moved.bytes = moved.bytes.saturating_add(item.stamp.len);
                job.found.fetch_add(1, Relaxed);
            }
            Err(reason) => {
                errors += 1;
                if failures.len() < 50 {
                    failures.push(json!({"path":item.path,"reason":reason}));
                }
            }
        }
        job.visited.fetch_add(1, Relaxed);
    }
    Ok(
        json!({"moved":moved,"errors":errors,"failures":failures,"pending":ids.len()-moved.count-errors,"cancelled":job.stopped(),"blocked":blocked,"before":before,"space":(ctx.space)(&ctx.home)}),
    )
}

#[derive(Default)]
struct State {
    busy: Option<Arc<Progress>>,
    snapshot: Option<Arc<Snapshot>>,
}
#[derive(Default)]
struct Service(Mutex<State>);
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Scan {
    job: String,
    #[serde(default)]
    projects: Vec<PathBuf>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Apply {
    job: String,
    snapshot: String,
    ids: Vec<usize>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reveal {
    snapshot: String,
    id: usize,
}
fn decode<T: DeserializeOwned>(args: &Value) -> Result<T, String> {
    serde_json::from_value(args.clone()).map_err(|_| "清理参数无效，请重新扫描。".into())
}
impl Service {
    fn state(&self) -> Result<std::sync::MutexGuard<'_, State>, String> {
        self.0.lock().map_err(|_| "请重新打开应用。".into())
    }
    fn snapshot(&self, id: &str) -> Result<Arc<Snapshot>, String> {
        self.state()?
            .snapshot
            .as_ref()
            .filter(|s| s.valid(id))
            .cloned()
            .ok_or_else(|| STALE.into())
    }
    fn start(&self, job: String, apply: Option<&Apply>) -> Result<Arc<Progress>, String> {
        if job.is_empty() || job.len() > 80 {
            return Err("任务标识无效。".into());
        }
        let mut state = self.state()?;
        if state.busy.is_some() {
            return Err(BUSY.into());
        }
        if let Some(req) = apply {
            let s = state
                .snapshot
                .as_ref()
                .filter(|s| s.valid(&req.snapshot))
                .ok_or(STALE)?;
            let mut unique = HashSet::new();
            if req.ids.is_empty()
                || req.ids.len() > s.items.len()
                || req
                    .ids
                    .iter()
                    .any(|&id| id >= s.items.len() || !unique.insert(id))
            {
                return Err("请重新选择文件。".into());
            }
        }
        let job = Arc::new(Progress {
            job,
            ..Progress::default()
        });
        state.busy = Some(job.clone());
        if apply.is_none() {
            state.snapshot = None;
        }
        Ok(job)
    }
    fn run(&self, action: &str, args: &Value, ctx: &Context) -> Reply {
        match action {
            "cleaner.progress" | "cleaner.cancel" => {
                let state = self.state()?;
                let Some(job) = state
                    .busy
                    .as_ref()
                    .filter(|p| Some(p.job.as_str()) == args["job"].as_str())
                else {
                    return Ok(json!({"running":false}));
                };
                if action == "cleaner.cancel" {
                    job.cancelled.store(true, Relaxed);
                }
                Ok(job.report())
            }
            "cleaner.project" => {
                let path = args["path"].as_str().ok_or("请选择项目根目录。")?;
                sources::project(&ctx.home, Path::new(path), &mut Vec::new(), ctx)?;
                Ok(Value::Null)
            }
            "cleaner.scan" => {
                let req: Scan = decode(args)?;
                let job = self.start(req.job, None)?;
                let result = scan(ctx, &job, &req.projects);
                let mut state = self.state()?;
                state.busy = None;
                let (snapshot, summary) = result?;
                state.snapshot = snapshot;
                Ok(summary)
            }
            "cleaner.page" => {
                let req: Page = decode(args)?;
                let snapshot = self.snapshot(&req.snapshot)?;
                page(&snapshot, req)
            }
            "cleaner.reveal" => {
                let req: Reveal = decode(args)?;
                let s = self.snapshot(&req.snapshot)?;
                let item = s.items.get(req.id).ok_or(STALE)?;
                if !unchanged(ctx, item, &s.sources[item.source]) {
                    return Err(STALE.into());
                }
                (ctx.reveal)(&item.path)?;
                Ok(Value::Null)
            }
            "cleaner.apply" => {
                let req: Apply = decode(args)?;
                let job = self.start(req.job.clone(), Some(&req))?;
                let current = self.state()?.snapshot.take();
                let result = current
                    .as_ref()
                    .ok_or_else(|| STALE.to_owned())
                    .and_then(|s| apply(ctx, &job, s, &req.ids));
                self.state()?.busy = None;
                result
            }
            _ => Err("未知的清理操作。".into()),
        }
    }
}

static SERVICE: LazyLock<Service> = LazyLock::new(Service::default);
pub fn handle(action: &str, args: &Value) -> Result<Value, String> {
    let home = dirs::home_dir().ok_or("找不到个人主目录。")?;
    SERVICE.run(
        action,
        args,
        &Context {
            home,
            active: Active::load,
            protected: super::protected,
            trash: super::trash,
            reveal: super::reveal,
            space: super::space,
        },
    )
}
