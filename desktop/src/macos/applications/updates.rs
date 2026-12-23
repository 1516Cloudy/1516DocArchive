use super::*;
use std::{
    cmp::Ordering,
    io::Seek,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use url::Url;

pub(super) struct Offer {
    ticket: String,
    created: Instant,
    team: String,
    version: Option<String>,
}
const SIGNATURE: &str = "无法核实开发者签名，请通过应用内的检查更新功能处理";
const MANUAL: &str = "请使用应用内的更新功能";
const FAILED: &str = "更新源暂不可用，请稍后再试或使用原渠道";
const NO_CLI: &str = "未找到签名可信的 Sparkle 辅助工具，请打开原应用检查更新";
fn component(s: &str) -> bool {
    s.len() <= 100
        && s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}
fn cask_name(s: &str) -> bool {
    component(&s.replace('@', "-"))
        && !s.contains("..")
        && s.bytes().all(|c| !c.is_ascii_uppercase())
}
// Homebrew leaves a symlink from Caskroom/token/version/Foo.app back to
// the installed application. Never infer ownership just from display names.
fn index_casks(room: &Path, program: &Path, index: &mut HashMap<PathBuf, Channel>) {
    if !physical(room) {
        return;
    }
    for entry in WalkDir::new(room)
        .min_depth(3)
        .max_depth(3)
        .into_iter()
        .flatten()
    {
        if !entry.file_type().is_symlink() || entry.path().extension().is_none_or(|e| e != "app") {
            continue;
        }
        let Some(token) = entry
            .path()
            .parent()
            .and_then(Path::parent)
            .and_then(Path::file_name)
            .and_then(|s| s.to_str())
            .filter(|s| cask_name(s))
        else {
            continue;
        };
        let Ok(target) = entry.path().canonicalize() else {
            continue;
        };
        index.insert(
            target,
            Channel::Brew {
                program: program.into(),
                token: token.into(),
            },
        );
    }
}
pub(super) fn brews() -> HashMap<PathBuf, Channel> {
    let mut index = HashMap::new();
    for (room, bin) in [
        ("/opt/homebrew/Caskroom", "/opt/homebrew/bin/brew"),
        ("/usr/local/Caskroom", "/usr/local/bin/brew"),
    ] {
        index_casks(Path::new(room), Path::new(bin), &mut index);
    }
    index
}
fn command(path: &Path) -> Command {
    let mut cmd = Command::new(path);
    cmd.env_clear()
        .current_dir("/")
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .env("LANG", "en_US.UTF-8")
        .env("HOMEBREW_NO_AUTO_UPDATE", "1")
        .env("HOMEBREW_NO_ANALYTICS", "1")
        .env("HOMEBREW_NO_INSTALL_CLEANUP", "1")
        .env("HOMEBREW_NO_INSTALLED_DEPENDENTS_CHECK", "1")
        .env("NONINTERACTIVE", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for name in ["HOME", "USER", "LOGNAME", "TMPDIR"] {
        if let Some(value) = std::env::var_os(name) {
            cmd.env(name, value);
        }
    }
    cmd
}
fn execute(mut cmd: Command, install: bool) -> Result<(i32, Vec<u8>), String> {
    // Use an unlinked file rather than blocking on an unread child pipe.
    let mut file = tempfile::tempfile().map_err(|_| FAILED)?;
    if !install {
        cmd.stdout(file.try_clone().map_err(|_| FAILED)?);
    }
    let mut child = cmd
        .spawn()
        .map_err(|_| "无法启动更新工具，请通过原渠道处理")?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(|_| FAILED)? {
            let mut out = Vec::new();
            file.rewind()
                .and_then(|_| file.take(2 * 1024 * 1024).read_to_end(&mut out))
                .map_err(|_| FAILED)?;
            return Ok((status.code().unwrap_or(-1), out));
        }
        if !install && start.elapsed() > Duration::from_secs(40) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("检查超时，请通过原渠道重试".into());
        }
        thread::sleep(Duration::from_millis(100));
    }
}
// Intel Homebrew links /usr/local/bin/brew to Homebrew/bin/brew. Allow
// this exact layout, never an arbitrary link target or a PATH lookup.
fn brew_program(prefix: &Path, expected: &Path) -> Option<PathBuf> {
    let link = prefix.join("bin/brew");
    let resolved = if link.symlink_metadata().is_ok() {
        link.canonicalize().ok()?
    } else {
        expected.canonicalize().ok()?
    };
    if resolved != expected {
        return None;
    }
    for dir in resolved.ancestors().take_while(|p| p.starts_with(prefix)) {
        let meta = dir.symlink_metadata().ok()?;
        // SAFETY: geteuid takes no pointers and has no preconditions.
        if meta.mode() & 0o002 != 0 || (meta.uid() != 0 && meta.uid() != unsafe { libc::geteuid() })
        {
            return None;
        }
    }
    let meta = resolved.metadata().ok()?;
    (meta.is_file() && meta.mode() & 0o111 != 0).then_some(resolved)
}
fn official_cask(prefix: &Path, name: &str) -> bool {
    let path = prefix
        .join("Caskroom")
        .join(name)
        .join(".metadata/INSTALL_RECEIPT.json");
    let Some(receipt) = limited_file(&path, 2 * 1024 * 1024) else {
        return false;
    };
    serde_json::from_slice::<Value>(&receipt).is_ok_and(|v| v["source"]["tap"] == "homebrew/cask")
}
fn brew_command(bin: &Path, token: &str, install: bool) -> Result<Command, String> {
    let failure = "未找到可信的 Homebrew 安装";
    let (prefix, expected) = match bin.to_str() {
        Some("/opt/homebrew/bin/brew") => (Path::new("/opt/homebrew"), bin),
        Some("/usr/local/bin/brew") => (
            Path::new("/usr/local"),
            Path::new("/usr/local/Homebrew/bin/brew"),
        ),
        _ => return Err(failure.into()),
    };
    if !cask_name(token) || !official_cask(prefix, token) {
        return Err("未能核实 Homebrew 官方仓库的安装记录，请在终端检查更新".into());
    }
    let executable = brew_program(prefix, expected).ok_or(failure)?;
    Ok(brew_arguments(&executable, token, install))
}
fn brew_arguments(bin: &Path, token: &str, install: bool) -> Command {
    let mut cmd = command(bin);
    if install {
        cmd.args(["upgrade", "--cask", "--no-quit"]);
    } else {
        cmd.args(["outdated", "--cask", "--json=v2"]);
    }
    cmd.arg(format!("homebrew/cask/{token}"));
    cmd
}
fn outdated(data: &Value, token: &str) -> Result<Option<String>, String> {
    let rows = data["casks"].as_array().ok_or(FAILED)?;
    if rows.is_empty() {
        return Ok(None);
    }
    if rows.len() != 1 || rows[0]["name"] != token {
        return Err(FAILED.into());
    }
    let cask = &rows[0];
    if cask["pinned"] == true || cask["pinned_version"].is_string() {
        return Err("已固定 Homebrew 版本，请在原渠道管理".into());
    }
    let version = cask["current_version"]
        .as_str()
        .filter(|s| plain(s) && *s != "latest")
        .ok_or(FAILED)?;
    if !cask["installed_versions"]
        .as_array()
        .is_some_and(|v| v.len() == 1 && v[0].is_string() && v[0] != version)
    {
        return Err(FAILED.into());
    }
    Ok(Some(version.to_string()))
}
fn brew_check(app: &App, bin: &Path, token: &str) -> Result<Option<String>, String> {
    if brews().get(&app.path) != Some(&app.channel) {
        return Err(STALE.into());
    }
    let (status, output) = execute(brew_command(bin, token, false)?, false)?;
    // A named outdated cask makes `brew outdated` exit with status 1.
    let version = outdated(&serde_json::from_slice(&output).map_err(|_| FAILED)?, token)?;
    if status != 0 && !(status == 1 && version.is_some()) {
        return Err(FAILED.into());
    }
    Ok(version)
}
fn sparkle_path() -> Result<PathBuf, String> {
    const ID: &str = "cloud.1516.DocArchive.sparkle";
    let host = std::env::current_exe()
        .ok()
        .and_then(|p| p.ancestors().nth(3).map(Path::to_owned));
    let mut candidates = Vec::new();
    if let Some(host) = host {
        let helper = host.join("Contents/Helpers/sparkle.app");
        if helper.exists() {
            candidates.push((helper, team(&host, SELF)));
        }
    }
    let root = PathBuf::from("/Library/Application Support/1516DocArchive/sparkle.app");
    if root.ancestors().take(3).all(|p| {
        p.symlink_metadata()
            .is_ok_and(|m| m.uid() == 0 && m.mode() & 0o022 == 0)
    }) {
        candidates.push((root, Some(String::new())));
    }
    for (helper, expected) in candidates {
        let bin = helper.join("Contents/MacOS/sparkle");
        if !physical(&bin) || !bin.is_file() {
            continue;
        }
        let Some(signer) = team(&helper, ID) else {
            continue;
        };
        if expected.is_some_and(|t| t.is_empty() || t == signer)
            && team(&bin, ID).as_ref() == Some(&signer)
        {
            return Ok(bin);
        }
    }
    Err(NO_CLI.into())
}
fn secure_feed(feed: &str) -> bool {
    Url::parse(feed).is_ok_and(|u| {
        u.scheme() == "https"
            && u.domain().is_some_and(|name| {
                let name = name.trim_end_matches('.');
                name.contains('.') && !name.ends_with(".local") && !name.ends_with(".localhost")
            })
            && u.username().is_empty()
            && u.password().is_none()
            && u.fragment().is_none()
            && u.query().is_none()
            && u.port().is_none()
    })
}
fn sparkle_command(bin: &Path, path: &Path, feed: &str, install: bool) -> Command {
    let mut cmd = command(bin);
    // Parse --probe before any positional argument even in POSIX getopt mode.
    cmd.arg(if install {
        "--check-immediately"
    } else {
        "--probe"
    })
    .args(["--user-agent-name", "1516DocArchive", "--feed-url", feed])
    .arg(path);
    cmd
}
fn sparkle(app: &App, feed: &str, install: bool) -> Result<bool, String> {
    if !secure_feed(feed) {
        return Err("未找到可信的 HTTPS 更新地址，请通过原应用检查".into());
    }
    let cmd = sparkle_command(&sparkle_path()?, &app.path, feed, install);
    app.mutable()?;
    if install {
        app.require_stopped()?;
    }
    sparkle_status(execute(cmd, install)?.0, install)
}
fn sparkle_status(status: i32, install: bool) -> Result<bool, String> {
    match status {
        0 => Ok(true),
        4 if !install => Ok(false),
        2 => Err("大版本升级请在原应用内确认".into()),
        3 | 5 | 6 | 8 => Err("更新需要额外权限或用户确认，请通过原应用处理".into()),
        _ => Err(FAILED.into()),
    }
}
// Only a simple single-provider GitHub config is understood. Never load YAML
// extensions or contact third-party hosts specified in app-update.yml.
fn parse_github(config: &str) -> Option<String> {
    let mut fields = HashMap::new();
    for line in config
        .lines()
        .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
    {
        if line.starts_with(char::is_whitespace) {
            return None;
        }
        let (key, val) = line.split_once(':')?;
        if fields
            .insert(key.trim(), val.trim().trim_matches(['\'', '"']))
            .is_some()
        {
            return None;
        }
    }
    let owner = *fields.get("owner")?;
    let repo = *fields.get("repo")?;
    (fields.get("provider") == Some(&"github")
        && !fields.contains_key("private")
        && !fields.contains_key("token")
        && !fields.contains_key("host")
        && component(owner)
        && component(repo))
    .then(|| format!("{owner}/{repo}"))
}
pub(super) fn github_repo(path: &Path) -> Option<String> {
    let bytes = limited_file(&path.join("Contents/Resources/app-update.yml"), 32 * 1024)?;
    parse_github(std::str::from_utf8(&bytes).ok()?)
}
fn public_json(url: &str) -> Result<Value, String> {
    let reply = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(12))
        .redirects(0)
        .try_proxy_from_env(false)
        .user_agent("1516DocArchive")
        .build()
        .get(url)
        .call()
        .map_err(|_| FAILED)?;
    if reply.status() != 200 {
        return Err(FAILED.into());
    }
    serde_json::from_reader(reply.into_reader().take(2 * 1024 * 1024)).map_err(|_| FAILED.into())
}
fn numeric(value: &str) -> Option<Vec<u64>> {
    let version = value.strip_prefix('v').unwrap_or(value);
    let mut number = version
        .split('.')
        .map(|n| {
            if n.bytes().all(|b| b.is_ascii_digit()) {
                n.parse().ok()
            } else {
                None
            }
        })
        .collect::<Option<Vec<u64>>>()?;
    while number.last() == Some(&0) {
        number.pop();
    }
    Some(number)
}
fn compare(new: &str, old: &str) -> Option<Ordering> {
    Some(numeric(new)?.cmp(&numeric(old)?))
}
fn hint(app: &App, version: &str, label: &str) -> Reply {
    if !plain(version) || version.len() > 90 {
        return Err(FAILED.into());
    }
    let (status, message) = match compare(version, &app.version) {
        Some(Ordering::Greater) => (
            "hint",
            format!("{label} 提供 {version}，是否可升级请在原渠道确认"),
        ),
        Some(_) => (
            "reference",
            format!("{label} 公开版本为 {version}，未发现更高版本"),
        ),
        None => (
            "unknown",
            format!("{label} 公开版本为 {version}，无法与本机版本比较"),
        ),
    };
    Ok(json!({"status":status,"message":message}))
}
fn offer(app: App, team: String, version: Option<String>) -> Reply {
    let ticket = token();
    let result = json!({"status":"available","ticket":ticket,"message":format!("{} 可更新{}",app.source,version.as_ref().map(|s|format!("至 {s}")).unwrap_or_default())});
    session()?.checks.insert(
        app.id,
        Offer {
            ticket,
            created: Instant::now(),
            team,
            version,
        },
    );
    Ok(result)
}
pub(super) fn check(app: App, args: &Value) -> Reply {
    app.mutable()?;
    session()?.checks.remove(&app.id);
    if !app.checkable {
        return Err(MANUAL.into());
    }
    let signer = team(&app.path, &app.bundle).ok_or(SIGNATURE)?;
    app.mutable()?;
    match &app.channel {
        Channel::Brew { program, token } => {
            if let Some(version) = brew_check(&app, program, token)? {
                return offer(app, signer, Some(version));
            }
            Ok(
                json!({"status":"unknown","message":"Homebrew 未列出更新，可能已跳过自动更新或固定版本"}),
            )
        }
        Channel::Sparkle { feed, key } => {
            if !sparkle(&app, feed, false)? {
                return Ok(json!({"status":"current","message":"Sparkle 未发现可用更新"}));
            }
            if !key {
                return Ok(
                    json!({"status":"hint","message":"检测到更新，缺少签名公钥，请在原应用处理"}),
                );
            }
            offer(app, signer, None)
        }
        Channel::Electron(Some(repo)) => {
            if github_repo(&app.path).as_ref() != Some(repo) {
                return Err(STALE.into());
            }
            let data = public_json(&format!(
                "https://api.github.com/repos/{repo}/releases/latest"
            ))?;
            if data["draft"] != false
                || data["prerelease"] != false
                || !data["assets"].as_array().is_some_and(|a| {
                    a.iter().any(|v| {
                        v["name"]
                            .as_str()
                            .is_some_and(|n| n.ends_with(".dmg") || n.ends_with("-mac.zip"))
                    })
                })
            {
                return Err("未找到公开的 Mac 正式版本".into());
            }
            hint(&app, data["tag_name"].as_str().ok_or(FAILED)?, "GitHub")
        }
        Channel::Store => {
            let country = match args["country"].as_str() {
                Some("US") => "US",
                _ => "CN",
            };
            let data = public_json(&format!(
                "https://itunes.apple.com/lookup?entity=macSoftware&country={country}&bundleId={}",
                app.bundle
            ))?;
            let record = data["results"]
                .as_array()
                .and_then(|rows| {
                    rows.iter()
                        .find(|row| row["bundleId"] == app.bundle && row["kind"] == "mac-software")
                })
                .ok_or("所选地区未找到匹配的 Mac 应用，请在 App Store 确认")?;
            hint(
                &app,
                record["version"].as_str().ok_or(FAILED)?,
                &format!("App Store ({country})"),
            )
        }
        _ => Err(MANUAL.into()),
    }
}
fn verified(old: &App, new: &App, expected: Option<&str>) -> bool {
    if old.bundle != new.bundle || old.path != new.path || new.blocked.is_some() {
        return false;
    }
    if let Some(expected) = expected {
        let wanted = expected.split(',').next().unwrap_or("");
        if new.version != wanted && compare(&new.version, wanted) != Some(Ordering::Equal) {
            return false;
        }
    }
    match compare(&new.version, &old.version) {
        Some(Ordering::Greater) => true,
        Some(Ordering::Equal) => compare(&new.build, &old.build) == Some(Ordering::Greater),
        None if new.version == old.version => {
            compare(&new.build, &old.build) == Some(Ordering::Greater)
        }
        _ => false,
    }
}
pub(super) fn install(app: App, ticket: &str) -> Reply {
    app.mutable()?;
    let offer = session()?.checks.remove(&app.id).ok_or("请先检查更新")?;
    if offer.ticket != ticket || offer.created.elapsed() > Duration::from_secs(600) {
        return Err("检查已过期，请重新检查更新".into());
    }
    if team(&app.path, &app.bundle).as_ref() != Some(&offer.team) {
        return Err(SIGNATURE.into());
    }
    app.require_stopped()?;
    match &app.channel {
        Channel::Brew { program, token } => {
            if brew_check(&app, program, token)? != offer.version {
                return Err("可用版本已变化，请重新检查".into());
            }
            app.mutable()?;
            app.require_stopped()?;
            if execute(brew_command(program, token, true)?, true)?.0 != 0 {
                return Err(
                    "Homebrew 未完成更新，请确认权限和 --no-quit 支持，或在终端处理".into(),
                );
            }
        }
        Channel::Sparkle { feed, key: true } => {
            sparkle(&app, feed, true)?;
        }
        _ => return Err(MANUAL.into()),
    }
    let unknown = "更新工具已结束，但未能确认新版及签名，请刷新列表并通过原渠道核实";
    let updated = app_at(&app.path, false, None).ok_or(unknown)?;
    if !verified(&app, &updated, offer.version.as_deref())
        || team(&updated.path, &updated.bundle).as_ref() != Some(&offer.team)
    {
        return Err(unknown.into());
    }
    updated.validate()?;
    session()?.apps.remove(&app.id);
    Ok(json!({"version":updated.version,"build":updated.build}))
}
pub(super) fn handoff(app: App) -> Reply {
    app.mutable()?;
    let signer = team(&app.path, &app.bundle).ok_or(SIGNATURE)?;
    app.mutable()?;
    let mut open = Command::new("/usr/bin/open");
    if app.channel == Channel::Store {
        open.args(["-b", "com.apple.AppStore", "macappstore://showUpdatesPage"]);
    } else {
        open.arg(&app.path);
    }
    if open.status().is_ok_and(|status| status.success()) {
        let mut store = session()?;
        store.checks.remove(&app.id);
        store.handed.insert(app.id, signer);
        Ok(json!({"message":"已请求打开原渠道。完成更新后，可在此重新核验版本。"}))
    } else {
        Err("无法打开，请在访达中手动打开应用".into())
    }
}

// Deliberately read the same session path afresh. A successful external
// update invalidates the old inode, so normal selected() cannot be used.
pub(super) fn verify(id: &str) -> Reply {
    let (old, signer) = {
        let store = session()?;
        (
            store.apps.get(id).cloned().ok_or(STALE)?,
            store.handed.get(id).cloned().ok_or("请先打开原渠道")?,
        )
    };
    let new = app_at(&old.path, false, None).ok_or("未能重新读取应用，请完成安装后重试")?;
    new.mutable()?;
    if new.bundle != old.bundle || team(&new.path, &new.bundle).as_ref() != Some(&signer) {
        return Err("应用标识或开发者签名已变化，无法确认更新".into());
    }
    new.validate()?;
    if old.version == new.version && old.build == new.build {
        return Ok(json!({"changed":false,"message":"本机版本尚未变化，请在原渠道确认进度。"}));
    }
    if !verified(&old, &new, None) {
        return Err("版本信息已变化，但未能确认升级，请刷新列表后在原渠道核实".into());
    }
    let mut store = session()?;
    store.handed.remove(id);
    store.apps.remove(id);
    Ok(json!({"changed":true,"version":new.version,"build":new.build}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn probes_are_scoped_and_distinct_from_install() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let bin = root.join("tool");
        fs::write(&bin, "not executable").unwrap();
        let app = root.join("Example App.app");
        for install in [false, true] {
            let brew = brew_arguments(&bin, "example-app", install);
            let args: Vec<_> = brew.get_args().map(|s| s.to_str().unwrap()).collect();
            assert_eq!(args.last(), Some(&"homebrew/cask/example-app"));
            assert_eq!(install, args.contains(&"--no-quit"));
            assert_eq!(!install, args.contains(&"outdated"));
            let sparkle = sparkle_command(&bin, &app, "https://example.org/appcast.xml", install);
            let args: Vec<_> = sparkle.get_args().map(|s| s.to_str().unwrap()).collect();
            assert_eq!(args.last().copied(), app.to_str());
            assert_eq!(!install, args.contains(&"--probe"));
            assert_eq!(install, args.contains(&"--check-immediately"));
        }
        for bad in ["-A", "../bad", "org/bad", "example;danger", "foo --force"] {
            assert!(!cask_name(bad));
        }
    }
    #[test]
    fn only_a_successful_probe_can_offer_an_install() {
        assert_eq!(sparkle_status(0, false), Ok(true));
        assert_eq!(sparkle_status(4, false), Ok(false));
        assert!(sparkle_status(4, true).is_err());
        for status in [-1, 1, 2, 3, 5, 6, 7, 8, 64] {
            assert!(sparkle_status(status, false).is_err());
            assert!(sparkle_status(status, true).is_err());
        }
    }
    #[test]
    fn brew_resolves_only_standard_executable_and_official_receipt() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let target = root.join("Homebrew/bin/brew");
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::create_dir_all(root.join("bin")).unwrap();
        fs::write(&target, b"fixture").unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o755)).unwrap();
        let link = root.join("bin/brew");
        symlink("../Homebrew/bin/brew", &link).unwrap();
        assert_eq!(brew_program(&root, &target), Some(target.clone()));
        assert!(brew_command(&link, "editor", false).is_err());
        fs::remove_file(&link).unwrap();
        symlink("../other", &link).unwrap();
        fs::write(root.join("other"), b"fixture").unwrap();
        assert!(brew_program(&root, &target).is_none());
        let receipt = root.join("Caskroom/editor/.metadata/INSTALL_RECEIPT.json");
        fs::create_dir_all(receipt.parent().unwrap()).unwrap();
        for tap in ["homebrew/cask", "other/cask"] {
            fs::write(&receipt, json!({"source":{"tap":tap}}).to_string()).unwrap();
            assert_eq!(official_cask(&root, "editor"), tap == "homebrew/cask");
        }
    }
    #[test]
    fn homebrew_requires_exact_caskroom_ownership_and_one_unpinned_version() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let app = super::super::tests::sample(&root, "Example", "org.demo.editor");
        let room = root.join("Caskroom");
        fs::create_dir_all(room.join("editor/1.2")).unwrap();
        let link = room.join("editor/1.2/Example.app");
        std::os::unix::fs::symlink(&app, &link).unwrap();
        let mut index = HashMap::new();
        index_casks(&room, &root.join("brew"), &mut index);
        let matched = app_at(&app, false, index.get(&app)).unwrap();
        assert_eq!(matched.source, "Homebrew");
        assert!(matched.removal_note.is_some());
        let mut out = json!({"casks":[{"name":"editor","installed_versions":["1.2"],"current_version":"2.0"}]});
        assert_eq!(outdated(&out, "editor").unwrap().as_deref(), Some("2.0"));
        assert!(outdated(&out, "different").is_err());
        out["casks"][0]["pinned"] = json!(true);
        assert!(outdated(&out, "editor").is_err());
        assert_eq!(outdated(&json!({"casks":[]}), "editor").unwrap(), None);
    }
    #[test]
    fn only_public_sources_and_comparable_versions() {
        assert_eq!(
            parse_github("provider: github\nowner: Demo\nrepo: Project"),
            Some("Demo/Project".into())
        );
        for extra in [
            "host: example.org",
            "private: true",
            "token: hidden",
            "owner: /bad",
        ] {
            assert!(parse_github(&format!(
                "provider: github\nowner: Demo\nrepo: Project\n{extra}"
            ))
            .is_none());
        }
        for feed in [
            "file:///tmp/appcast.xml",
            "http://example.org/appcast",
            "https://127.0.0.1/feed",
            "https://user:password@example.org/feed",
            "https://host.local/feed",
            "https://example.org/feed?secret=token",
        ] {
            assert!(!secure_feed(feed));
        }
        assert!(secure_feed("https://example.org/appcast.xml"));
        assert_eq!(compare("v1.10", "1.9"), Some(Ordering::Greater));
        assert_eq!(compare("1.1.0", "1.1"), Some(Ordering::Equal));
        assert_eq!(compare("2-beta", "1.9"), None);
    }
    #[test]
    fn post_install_verification_requires_same_identity_and_a_newer_version() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let app = super::super::tests::sample(&root, "Example", "org.demo.editor");
        let old = app_at(&app, false, None).unwrap();
        let mut new = old.clone();
        assert!(!verified(&old, &new, None));
        new.build = "21".into();
        assert!(verified(&old, &new, None));
        new.version = "1.4".into();
        assert!(!verified(&old, &new, None));
        new.version = "2.0".into();
        assert!(verified(&old, &new, Some("2.0")));
        assert!(!verified(&old, &new, Some("2.1")));
        new.bundle = "com.example.impersonator".into();
        assert!(!verified(&old, &new, None));
    }
}
