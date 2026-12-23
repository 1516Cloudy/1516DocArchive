//! In-memory directory index. Names are packed once, so a deep file does not
//! duplicate every ancestor. Neither file contents nor a persistent index are read/written.
use super::{reveal, space, Reply};
use serde_json::{json, Value};
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashSet},
    ffi::OsStr,
    fs,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use uuid::Uuid;
use walkdir::WalkDir;

const FILE: u32 = u32::MAX;
const PAGE: usize = 80;
const STALE: &str = "磁盘分析已结束，请重新扫描";
const KINDS: [&str; 8] = [
    "文档",
    "图片",
    "视频",
    "音频",
    "压缩包",
    "应用与开发",
    "系统与缓存",
    "其他",
];
type Ranking = BinaryHeap<Reverse<(u64, u32)>>;
static CURRENT: Mutex<Option<Arc<Mutex<Index>>>> = Mutex::new(None);

fn kind(name: &OsStr) -> usize {
    let ext = Path::new(name)
        .extension()
        .and_then(OsStr::to_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "pdf" | "txt" | "doc" | "docx" | "rtf" | "xls" | "xlsx" | "md" | "csv" | "ppt" | "pptx"
        | "pages" | "key" | "numbers" => 0,
        "jpg" | "jpeg" | "heic" | "gif" | "webp" | "png" | "psd" | "tiff" | "svg" | "raw"
        | "dng" => 1,
        "mov" | "mp4" | "m4v" | "avi" | "mkv" | "webm" => 2,
        "mp3" | "aac" | "wav" | "m4a" | "flac" | "aiff" => 3,
        "zip" | "7z" | "rar" | "gz" | "xz" | "dmg" | "tar" | "iso" => 4,
        "js" | "swift" | "rs" | "c" | "cpp" | "py" | "o" | "dylib" | "rlib" | "rmeta" | "ts"
        | "a" | "pkg" | "jar" | "wasm" => 5,
        "plist" | "cache" | "log" | "db" | "sqlite" | "tmp" | "bin" => 6,
        _ => 7,
    }
}

#[derive(Default)]
struct Node {
    bytes: u64,
    parent: u32,
    first: u32, // 0 = no children yet, FILE = regular file
    next: u32,
    end: u32,
}

struct Index {
    id: String,
    root: PathBuf,
    nodes: Vec<Node>,
    names: Vec<u8>,
    files: usize,
    types: [u64; KINDS.len()],
    largest: Ranking,
    directories: Ranking,
    denied: Vec<String>,
    errors: usize,
    links: usize,
    volumes: usize,
    status: &'static str,
    message: String,
}

fn rank(heap: &mut Ranking, bytes: u64, id: u32) {
    if heap.len() == 50 {
        if heap.peek().is_some_and(|&Reverse((min, _))| min >= bytes) {
            return;
        }
        heap.pop();
    }
    heap.push(Reverse((bytes, id)));
}

impl Index {
    fn new(root: PathBuf) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            root,
            nodes: vec![Node::default()],
            names: vec![],
            files: 0,
            types: [0; KINDS.len()],
            largest: Ranking::new(),
            directories: Ranking::new(),
            denied: vec![],
            errors: 0,
            links: 0,
            volumes: 0,
            status: "running",
            message: String::new(),
        }
    }

    fn issue(&mut self, path: &Path) {
        self.errors += 1;
        if self.denied.len() < 100 {
            self.denied.push(path.to_string_lossy().into_owned());
        }
    }

    fn name(&self, id: u32) -> &OsStr {
        if id == 0 {
            return self.root.as_os_str();
        }
        let i = id as usize;
        OsStr::from_bytes(&self.names[self.nodes[i - 1].end as usize..self.nodes[i].end as usize])
    }

    fn path(&self, mut id: u32) -> PathBuf {
        let mut path = self.root.clone();
        let mut parts = vec![];
        while id != 0 {
            parts.push(self.name(id));
            id = self.nodes[id as usize].parent;
        }
        path.extend(parts.into_iter().rev());
        path
    }

    fn insert(&mut self, ancestors: &[u32], name: &OsStr, bytes: Option<u64>) -> Option<u32> {
        let id = self.nodes.len() as u32;
        // A malformed volume should never exhaust the machine's memory or
        // overflow our compact offsets. Keep partial results accessible.
        if self.names.len() + self.nodes.len() * std::mem::size_of::<Node>() > 640 * 1024 * 1024 {
            self.status = "partial";
            self.message = "索引达到内存上限，请选择较小的目录继续分析".into();
            return None;
        }
        let parent = *ancestors.last()?;
        let next = self.nodes[parent as usize].first;
        self.names.extend_from_slice(name.as_bytes());
        self.nodes.push(Node {
            parent,
            end: self.names.len() as u32,
            first: if bytes.is_some() { FILE } else { 0 },
            next,
            bytes: bytes.unwrap_or(0),
        });
        self.nodes[parent as usize].first = id;
        if let Some(n) = bytes {
            self.files += 1;
            self.types[kind(name)] += n;
            rank(&mut self.largest, n, id);
            for &i in ancestors {
                self.nodes[i as usize].bytes += n;
            }
        }
        Some(id)
    }

    fn close_dirs(&mut self, ancestors: &mut Vec<u32>, depth: usize) {
        while ancestors.len() > depth {
            let id = ancestors.pop().unwrap();
            if id != 0 {
                rank(&mut self.directories, self.nodes[id as usize].bytes, id);
            }
        }
    }

    fn describe(&self, id: u32) -> Value {
        let item = &self.nodes[id as usize];
        let dir = item.first != FILE;
        let name = self.name(id);
        json!({"node":id,"name":name.to_string_lossy(),"path":self.path(id).to_string_lossy(),"bytes":item.bytes,"dir":dir,"kind":if dir {8} else {kind(name)}})
    }

    fn listing(&self, id: u32, page: usize) -> Reply {
        let mut first = self.nodes[id as usize].first;
        if first == FILE {
            return Err("请选择目录".into());
        }
        let mut ids = vec![];
        while first != 0 {
            ids.push(first);
            first = self.nodes[first as usize].next;
        }
        let len = ids.len();
        let page = page.min(len.saturating_sub(1) / PAGE);
        // No need to fully sort a directory with millions of children to
        // return one page and the 80 largest rectangles.
        let compare = |&a: &u32, &b: &u32| {
            self.nodes[b as usize]
                .bytes
                .cmp(&self.nodes[a as usize].bytes)
                .then(a.cmp(&b))
        };
        let start = PAGE * page;
        if start > 0 {
            ids.select_nth_unstable_by(start, compare);
        }
        let end = len.min(start + PAGE);
        if end < len {
            ids[start..].select_nth_unstable_by(PAGE, compare);
        }
        ids[start..end].sort_unstable_by(compare);
        let mut trail = vec![self.describe(id)];
        let mut cur = id;
        while cur != 0 {
            cur = self.nodes[cur as usize].parent;
            trail.push(self.describe(cur));
        }
        trail.reverse();
        let ranked = |heap: &Ranking| {
            heap.clone()
                .into_sorted_vec()
                .into_iter()
                .map(|Reverse((_, i))| self.describe(i))
                .collect::<Vec<_>>()
        };
        Ok(
            json!({"status":self.status,"message":self.message,"count":self.files,"links":self.links,"volumes":self.volumes,
          "errors":self.errors,"denied":self.denied,"trail":trail,"page":page,"pages":len.div_ceil(PAGE).max(1),"total":len,
          "children":ids[start..end].iter().map(|&i|self.describe(i)).collect::<Vec<_>>(),
          "files":ranked(&self.largest),"directories":ranked(&self.directories),"types":KINDS.iter().zip(self.types).collect::<Vec<_>>() }),
        )
    }
}

fn allowed_path(root: &Path, path: &Path) -> bool {
    // The startup namespace already projects the Data volume at /Users,
    // /Applications, etc. Never descend into its second view or other mounts.
    root != Path::new("/")
        || !["/System/Volumes", "/Volumes", "/dev", "/net", "/home"]
            .iter()
            .any(|p| path == Path::new(p))
}

fn scan(job: &Mutex<Index>, root: &Path, device: u64) {
    let data = (root == Path::new("/"))
        .then(|| fs::metadata("/System/Volumes/Data").ok().map(|m| m.dev()))
        .flatten();
    let mut links = HashSet::new();
    let mut stack = vec![0];
    let mut walk = WalkDir::new(root)
        .min_depth(1)
        .follow_links(false)
        .max_open(32)
        .into_iter();
    // Never hold the index lock while performing filesystem I/O.
    while let Some(result) = walk.next() {
        let entry = match result {
            Ok(v) => v,
            Err(e) => {
                let mut idx = job.lock().unwrap();
                if idx.status != "running" {
                    break;
                }
                idx.issue(e.path().unwrap_or(root));
                continue;
            }
        };
        let path = entry.path();
        let is_dir = entry.file_type().is_dir();
        if is_dir && !allowed_path(root, path) {
            walk.skip_current_dir();
            continue;
        }
        if !is_dir && !entry.file_type().is_file() {
            continue;
        }
        let meta = entry.metadata();
        let mut idx = job.lock().unwrap();
        if idx.status != "running" {
            break;
        }
        let Ok(meta) = meta else {
            idx.issue(path);
            if is_dir {
                walk.skip_current_dir();
            }
            continue;
        };
        if meta.dev() != device && Some(meta.dev()) != data {
            idx.volumes += 1;
            if is_dir {
                walk.skip_current_dir();
            }
            continue;
        }
        if !is_dir && meta.nlink() > 1 && !links.insert((meta.dev(), meta.ino())) {
            idx.links += 1;
            continue;
        }
        idx.close_dirs(&mut stack, entry.depth());
        let Some(id) = idx.insert(
            &stack,
            entry.file_name(),
            (!is_dir).then_some(meta.blocks().saturating_mul(512)),
        ) else {
            break;
        };
        if is_dir {
            stack.push(id);
        }
    }
    let mut idx = job.lock().unwrap();
    idx.close_dirs(&mut stack, 1);
    if idx.status == "running" {
        idx.status = "done";
    }
}

fn id_arg(args: &Value, len: usize) -> Result<u32, String> {
    args["node"]
        .as_u64()
        .filter(|n| *n < len as u64)
        .map(|n| n as u32)
        .ok_or_else(|| "无效的目录编号".into())
}

pub fn handle(action: &str, args: &Value) -> Reply {
    if action == "disk.space" {
        return Ok(json!(space(Path::new("/System/Volumes/Data"))));
    }
    if action == "disk.privacy" {
        return std::process::Command::new("/usr/bin/open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles")
            .status()
            .ok()
            .filter(|s| s.success())
            .map(|_| Value::Null)
            .ok_or_else(|| "请在系统设置中打开「隐私与安全性」".into());
    }
    if action == "disk.start" {
        let requested = Path::new(args["path"].as_str().ok_or("请选择磁盘或文件夹")?);
        if !requested.is_absolute() || !requested.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            return Err("请选择本地文件夹，不能使用符号链接".into());
        }
        let root = requested.canonicalize().map_err(|_| "无法访问该目录")?;
        let meta = root.metadata().map_err(|_| "无法读取目录")?;
        let capacity = space(&root).ok_or("无法读取本地卷信息，请选择可访问的本地磁盘或目录")?;
        let idx = Index::new(root.clone());
        let reply = json!({"id":idx.id,"space":capacity});
        let job = Arc::new(Mutex::new(idx));
        let mut current = CURRENT.lock().map_err(|_| STALE)?;
        if let Some(prev) = current.as_ref() {
            if let Ok(mut prev) = prev.lock() {
                prev.status = "cancelled";
            }
        }
        *current = Some(job.clone());
        std::thread::Builder::new()
            .name("disk-scan".into())
            .spawn(move || scan(&job, &root, meta.dev()))
            .map_err(|_| "无法开始扫描")?;
        return Ok(reply);
    }
    let mut current = CURRENT.lock().map_err(|_| STALE)?;
    let job = current.as_ref().ok_or(STALE)?.clone();
    let mut idx = job.lock().map_err(|_| STALE)?;
    if args["id"].as_str() != Some(&idx.id) {
        return Err(STALE.into());
    }
    match action {
        "disk.page" => idx.listing(
            id_arg(args, idx.nodes.len())?,
            args["page"].as_u64().unwrap_or(0) as usize,
        ),
        "disk.reveal" => {
            let path = idx.path(id_arg(args, idx.nodes.len())?);
            drop(idx);
            drop(current);
            reveal(&path)?;
            Ok(Value::Null)
        }
        "disk.cancel" | "disk.clear" => {
            if idx.status == "running" {
                idx.status = "cancelled";
            }
            if action == "disk.clear" {
                *current = None;
            }
            Ok(Value::Null)
        }
        _ => Err("不支持的分析操作".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    #[test]
    fn physical_sizes_hardlinks_and_navigation() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let folder = root.join("资料");
        fs::create_dir(&folder).unwrap();
        let file = folder.join("记录.PDF");
        fs::write(&file, [5; 32768]).unwrap();
        fs::hard_link(&file, folder.join("副本.pdf")).unwrap();
        symlink(root, folder.join("loop")).unwrap();
        fs::write(root.join("small.txt"), b"hello").unwrap();
        let expected = (file.metadata().unwrap().blocks()
            + root.join("small.txt").metadata().unwrap().blocks())
            * 512;
        let job = Mutex::new(Index::new(root.into()));
        scan(&job, root, root.metadata().unwrap().dev());
        let idx = job.lock().unwrap();
        let page = idx.listing(0, 0).unwrap();
        assert_eq!(page["count"], 2);
        assert_eq!(page["links"], 1);
        assert_eq!(page["trail"][0]["bytes"], expected);
        assert_eq!(page["types"][0][1], expected);
        assert_eq!(page["directories"][0]["path"], folder.to_str().unwrap());
        let node = page["directories"][0]["node"].as_u64().unwrap() as u32;
        assert_eq!(idx.listing(node, 0).unwrap()["trail"][1]["name"], "资料");
        assert!(!allowed_path(Path::new("/"), Path::new("/System/Volumes")));
        assert!(allowed_path(root, root));
    }
    #[test]
    fn pages_are_sorted_and_bounded() {
        let mut idx = Index::new("/".into());
        for n in 0..245 {
            idx.insert(&[0], OsStr::new("a"), Some(n));
        }
        assert_eq!(idx.listing(0, 1).unwrap()["children"][0]["bytes"], 164);
        assert_eq!(
            idx.listing(0, usize::MAX).unwrap()["children"][4]["bytes"],
            0
        );
        assert_eq!(idx.listing(0, 0).unwrap()["files"][0]["bytes"], 244);
        assert!(idx.listing(1, 0).is_err());
        assert!(id_arg(&json!({"node":-1}), 3).is_err());
    }
    #[test]
    fn stale_id_and_cancel_do_not_mutate_files() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("keep");
        fs::write(&file, "unmodified").unwrap();
        let reply = handle("disk.start", &json!({"path":dir.path()})).unwrap();
        assert!(handle("disk.clear", &json!({"id":"bad"})).is_err());
        handle("disk.cancel", &reply).unwrap();
        handle("disk.clear", &reply).unwrap();
        assert!(handle("disk.page", &reply).is_err());
        assert_eq!(fs::read_to_string(file).unwrap(), "unmodified");
    }
}
