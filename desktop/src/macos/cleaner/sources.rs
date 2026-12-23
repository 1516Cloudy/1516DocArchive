//! Exact cache locations and generated file patterns. No command, glob or
//! arbitrary directory supplied by the webview is ever a source of files.
use super::*;

pub const DAY: i64 = 86_400;
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Cache,
    Log,
    Build,
    Device,
    Python,
}

#[derive(Clone)]
pub struct Source {
    pub root: PathBuf,
    pub group: &'static str,
    pub title: &'static str,
    pub kind: Kind,
    pub programs: &'static [&'static str],
    pub markers: Vec<PathBuf>,
}

impl Source {
    pub fn explanation(&self) -> &'static str {
        match self.kind {
            Kind::Log => "超过 10 MB，已逾 7 天未改动。移走后将失去这部分诊断记录。",
            Kind::Cache => "至少 7 天未修改的缓存。下次使用时应用可能需要重新下载或生成。",
            Kind::Build | Kind::Python => "至少 7 天未修改的构建中间文件。下次构建可能需要更久。",
            Kind::Device => {
                "较旧版本的设备调试符号，至少 180 天未修改。再次调试可能需要重新连接设备。"
            }
        }
    }

    pub fn matches(&self, path: &Path, meta: &Metadata, now: i64) -> bool {
        let Some(name) = path
            .file_name()
            .and_then(|x| x.to_str())
            .map(str::to_ascii_lowercase)
        else {
            return false;
        };
        let age = now.saturating_sub(meta.mtime());
        if meta.len() == 0 || age < 7 * DAY || forbidden(path) {
            return false;
        }
        let ext = name.rsplit('.').next().unwrap_or_default();
        match self.kind {
            Kind::Log => {
                meta.len() > 10 * 1024 * 1024
                    && (name.ends_with(".log")
                        || name.ends_with(".log.gz")
                        || name.rsplit_once(".log.").is_some_and(|(_, part)| {
                            !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())
                        }))
            }
            Kind::Build => {
                matches!(
                    ext,
                    "o" | "pcm"
                        | "rmeta"
                        | "swiftmodule"
                        | "swiftdeps"
                        | "dia"
                        | "pch"
                        | "cache"
                        | "pack"
                        | "tsbuildinfo"
                ) || matches!(
                    name.as_str(),
                    "dep-graph.bin" | "query-cache.bin" | "work-products.bin"
                ) || name.ends_with(".pack.gz")
            }
            Kind::Python => {
                name.ends_with(".pyc")
                    && name.contains(".cpython-")
                    && path
                        .parent()
                        .and_then(Path::file_name)
                        .is_some_and(|n| n == "__pycache__")
            }
            Kind::Device => {
                age >= 180 * DAY
                    && (matches!(ext, "dylib" | "symbols")
                        || (name.starts_with("dyld_shared_cache_") && !name.contains('.')))
            }
            Kind::Cache => {
                let hash = name.split(['_', '.']).next().unwrap_or_default();
                matches!(ext, "cache" | "tmp" | "blob" | "body")
                    || (hash.len() >= 16
                        && hash.bytes().all(|c| c.is_ascii_hexdigit())
                        && matches!(&name[hash.len()..], "" | "_0" | "_1" | "_s"))
                    || name
                        .strip_prefix("f_")
                        .is_some_and(|s| s.len() == 6 && s.bytes().all(|c| c.is_ascii_hexdigit()))
            }
        }
    }
}

// Apply this to every relative component before descending. Hidden folders,
// cloud placeholders, histories, credentials and user data stay untouched.
pub fn forbidden(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return true;
    };
    let name = name.to_ascii_lowercase();
    name.starts_with('.')
        || name.ends_with(".app")
        || name.ends_with(".xcarchive")
        || name.ends_with(".bundle")
        || name.ends_with(".framework")
        || name.ends_with(".dsym")
        || [
            "cookie",
            "password",
            "credential",
            "token",
            "secret",
            "key",
            "auth",
            "login data",
            "bookmarks",
            "history",
            "model",
            "weights",
            "backup",
            "settings",
            "session",
            "conversation",
            "transcript",
            "chat",
            "prompt",
            "local storage",
            "indexeddb",
            "service worker",
            "preferences",
            "config",
            "workspace",
            "projects",
            "archive",
            "mobilesync",
            "safetensors",
            "gguf",
            "ggml",
            "profile data",
        ]
        .iter()
        .any(|word| name.contains(word))
}

const XCODE: &[&str] = &[
    "xcode",
    "xcodebuild",
    "swift-frontend",
    "swift-build",
    "swiftc",
    "simulator",
    "clang",
    "sourcekitservice",
];
const CODEX: &[&str] = &["codex"];
const CLAUDE: &[&str] = &["claude"];

pub fn directory(home: &Path, path: &Path) -> bool {
    let Ok(suffix) = path.strip_prefix(home) else {
        return false;
    };
    let mut current = home.to_path_buf();
    let Ok(base) = fs::symlink_metadata(home) else {
        return false;
    };
    if !base.is_dir() || base.uid() != uid() {
        return false;
    }
    for part in suffix.components() {
        if !matches!(part, std::path::Component::Normal(_)) {
            return false;
        }
        current.push(part);
        if !fs::symlink_metadata(&current)
            .is_ok_and(|m| m.is_dir() && m.dev() == base.dev() && m.uid() == base.uid())
        {
            return false;
        }
    }
    true
}

fn children(home: &Path, root: &Path, job: &Progress) -> Vec<PathBuf> {
    if !directory(home, root) {
        return Vec::new();
    }
    fs::read_dir(root)
        .into_iter()
        .flatten()
        .take(2000)
        .take_while(|_| !job.stopped())
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .filter(|p| !forbidden(p))
        .collect()
}

pub(super) fn project(
    home: &Path,
    root: &Path,
    sources: &mut Vec<Source>,
    ctx: &Context,
) -> Result<(), String> {
    if root == home
        || !directory(home, root)
        || (ctx.protected)(root)
        || root.canonicalize().ok().as_deref() != Some(root)
        || root.strip_prefix(home).map_or(true, |rel| {
            rel.components().any(|c| {
                let name = c.as_os_str().to_string_lossy().to_ascii_lowercase();
                name.starts_with('.')
                    || matches!(
                        name.as_str(),
                        "library"
                            | "node_modules"
                            | "target"
                            | "vendor"
                            | "mobile backups"
                            | "icloud drive"
                    )
                    || name.ends_with(".app")
                    || name.ends_with(".xcarchive")
            })
        })
    {
        return Err(
            "请选择个人主目录下的实际项目根目录，不能选择链接、资源库、隐藏目录或归档库。".into(),
        );
    }
    let mut matched = false;
    let mut add =
        |manifest: &str, title, programs: &'static [&'static str], paths: &[&str], kind| {
            let marker = root.join(manifest);
            if !fs::symlink_metadata(&marker)
                .is_ok_and(|m| m.is_file() && m.nlink() == 1 && m.uid() == uid())
            {
                return;
            }
            matched = true;
            for path in paths {
                let root = root.join(path);
                sources.push(Source {
                    root,
                    group: "projects",
                    title,
                    kind,
                    programs,
                    markers: vec![marker.clone()],
                });
            }
        };
    add(
        "Cargo.toml",
        "Rust 增量构建",
        &["cargo", "rustc", "rust-analyzer"],
        &["target/debug/incremental", "target/release/incremental"],
        Kind::Build,
    );
    add(
        "package.json",
        "Node 构建缓存",
        &["node", "vite", "next-server", "bun", "webpack"],
        &["node_modules/.cache", ".next/cache", ".nuxt/cache"],
        Kind::Build,
    );
    add(
        "Package.swift",
        "Swift 模块缓存",
        XCODE,
        &[
            ".build/debug/ModuleCache",
            ".build/release/ModuleCache",
            ".build/arm64-apple-macosx/debug/ModuleCache",
            ".build/arm64-apple-macosx/release/ModuleCache",
            ".build/x86_64-apple-macosx/debug/ModuleCache",
            ".build/x86_64-apple-macosx/release/ModuleCache",
        ],
        Kind::Build,
    );
    for marker in ["pyproject.toml", "setup.py", "requirements.txt"] {
        if fs::symlink_metadata(root.join(marker)).is_ok_and(|m| m.is_file()) {
            add(
                marker,
                "Python 字节码",
                &["python", "python3", "pytest"],
                &["__pycache__", "src/__pycache__"],
                Kind::Python,
            );
            // Never recurse into arbitrary source directories. Only immediate
            // __pycache__ subfolders of the package root and src are in scope.
            break;
        }
    }
    if !matched {
        return Err("未找到项目清单。请选择包含 Cargo.toml、package.json、Package.swift 或 Python 项目清单的根目录。".into());
    }
    Ok(())
}

pub fn discover(
    ctx: &Context,
    projects: &[PathBuf],
    job: &Progress,
) -> Result<Vec<Source>, String> {
    let home = &ctx.home;
    let mut out = Vec::new();
    if projects.len() > 16 {
        return Err("一次最多选择 16 个项目。".into());
    }
    for dir in projects {
        project(home, dir, &mut out, ctx)?;
    }
    let mut add = |root, group, title, kind, programs| {
        out.push(Source {
            root,
            group,
            title,
            kind,
            programs,
            markers: Vec::new(),
        })
    };
    for (folder, title, programs) in [("Codex", "Codex", CODEX), ("Claude", "Claude", CLAUDE)] {
        for part in [
            "Cache/Cache_Data",
            "Code Cache",
            "GPUCache",
            "DawnWebGPUCache",
            "DawnGraphiteCache",
        ] {
            add(
                home.join("Library/Application Support")
                    .join(folder)
                    .join(part),
                "ai",
                title,
                Kind::Cache,
                programs,
            );
        }
    }
    for (root, title, programs) in [
        (".codex/cache", "Codex", CODEX),
        (".claude/cache", "Claude", CLAUDE),
        ("Library/Caches/com.openai.codex", "Codex", CODEX),
        (
            "Library/Caches/com.anthropic.claudefordesktop",
            "Claude",
            CLAUDE,
        ),
    ] {
        add(home.join(root), "ai", title, Kind::Cache, programs);
    }
    for (root, title, programs) in [
        (".codex/log", "Codex 日志", CODEX),
        (".claude/debug", "Claude 日志", CLAUDE),
        ("Library/Logs/com.openai.codex", "Codex 日志", CODEX),
        ("Library/Logs/Codex", "Codex 日志", CODEX),
        ("Library/Logs/Claude", "Claude 日志", CLAUDE),
    ] {
        add(home.join(root), "ai", title, Kind::Log, programs);
    }
    add(
        home.join("Library/Logs"),
        "logs",
        "应用日志",
        Kind::Log,
        &[],
    );
    for (rel, title, programs) in [
        (
            "Library/Caches/pip/http-v2",
            "pip 下载缓存",
            &["pip", "python", "python3"][..],
        ),
        ("Library/Caches/com.apple.helpd", "帮助缓存", &["helpd"][..]),
        ("Library/Caches/com.apple.dt.Xcode", "Xcode 缓存", XCODE),
        (
            "Library/Caches/com.microsoft.VSCode",
            "VS Code 缓存",
            &["code", "visual studio code"][..],
        ),
        (
            "Library/Application Support/Code/Cache/Cache_Data",
            "VS Code 缓存",
            &["code", "visual studio code"][..],
        ),
        (
            "Library/Application Support/Code/GPUCache",
            "VS Code 缓存",
            &["code", "visual studio code"][..],
        ),
    ] {
        add(home.join(rel), "cache", title, Kind::Cache, programs);
    }
    for (rel, title, programs) in [
        ("Google/Chrome", "Chrome", &["google chrome", "chrome"][..]),
        ("Microsoft Edge", "Edge", &["microsoft edge"][..]),
    ] {
        let base = home.join("Library/Caches").join(rel);
        for profile in children(home, &base, job) {
            let name = profile.file_name().unwrap_or_default().to_string_lossy();
            if name != "Default"
                && !name
                    .strip_prefix("Profile ")
                    .is_some_and(|s| !s.is_empty() && s.bytes().all(|v| v.is_ascii_digit()))
            {
                continue;
            }
            for part in ["Cache", "Code Cache", "GPUCache"] {
                add(profile.join(part), "browser", title, Kind::Cache, programs);
            }
        }
    }
    for profile in children(home, &home.join("Library/Caches/Firefox/Profiles"), job) {
        add(
            profile.join("cache2/entries"),
            "browser",
            "Firefox",
            Kind::Cache,
            &["firefox"],
        );
    }
    for part in [
        "Library/Caches/com.apple.Safari/WebKitCache",
        "Library/Containers/com.apple.Safari/Data/Library/Caches/com.apple.Safari/WebKitCache",
    ] {
        add(
            home.join(part),
            "browser",
            "Safari",
            Kind::Cache,
            &["safari"],
        );
    }
    let xcode = home.join("Library/Developer/Xcode");
    let derived = xcode.join("DerivedData");
    add(
        derived.join("ModuleCache.noindex"),
        "xcode",
        "Xcode 模块缓存",
        Kind::Build,
        XCODE,
    );
    for project in children(home, &derived, job) {
        add(
            project.join("Build/Intermediates.noindex"),
            "xcode",
            "Xcode 构建中间文件",
            Kind::Build,
            XCODE,
        );
    }
    // Keep the highest numeric version even if its files are old.
    for platform in ["iOS", "watchOS", "tvOS"] {
        let mut versions: Vec<_> =
            children(home, &xcode.join(format!("{platform} DeviceSupport")), job)
                .into_iter()
                .filter_map(|dir| {
                    let name = dir.file_name()?.to_str()?;
                    let version = name.split_whitespace().find(|part| {
                        part.contains('.') && part.bytes().all(|c| c.is_ascii_digit() || c == b'.')
                    })?;
                    let numbers: Vec<_> = version
                        .split('.')
                        .map(str::parse::<u32>)
                        .collect::<Result<_, _>>()
                        .ok()?;
                    Some((numbers, dir))
                })
                .collect();
        versions.sort_by(|a, b| a.0.cmp(&b.0));
        if let Some((newest, _)) = versions.pop() {
            for (version, path) in versions {
                if version < newest {
                    add(
                        path.join("Symbols"),
                        "devices",
                        "旧版设备调试符号",
                        Kind::Device,
                        XCODE,
                    );
                }
            }
        }
    }
    let mut roots = HashSet::new();
    out.retain(|s| roots.insert(s.root.clone()));
    Ok(out)
}
