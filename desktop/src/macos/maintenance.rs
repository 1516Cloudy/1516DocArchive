//! Fixed system commands only, with a time limit and no shell, third-party
//! scripts, privilege escalation, or automatic changes to login items.
use super::Reply;
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    io::Read,
    process::{Command, Stdio},
    sync::Mutex,
    time::{Duration, Instant},
};

static RUNNING: Mutex<()> = Mutex::new(());
const UNREADABLE: &str = "无法识别当前账户的登录项，请在系统设置中核对";

#[derive(Default, Serialize)]
struct Login {
    name: String,
    developer: String,
    identifier: String,
    kind: String,
    state: Option<&'static str>,
}

fn login_items(output: &str, uid: u32) -> Result<Vec<Login>, String> {
    let mut items = vec![];
    let mut found = false;
    let mut record = None;
    let mut empty = false;
    for line in output.lines().map(str::trim) {
        if let Some(header) = line.strip_prefix("Records for UID ") {
            if found {
                break;
            }
            found = header.split([' ', ':']).next().and_then(|s| s.parse().ok()) == Some(uid);
            continue;
        }
        if !found {
            continue;
        }
        let Some((field, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if field == "Items" {
            empty = value == "0";
        }
        if field == "UUID" {
            items.push(Login::default());
            record = items.last_mut();
            continue;
        }
        let Some(item) = record.as_deref_mut() else {
            continue;
        };
        // Retain only fields the user needs, never paths, arguments or UUIDs.
        match field {
            "Name" => item.name = value.to_owned(),
            "Developer Name" => item.developer = value.to_owned(),
            "Identifier" => item.identifier = value.to_owned(),
            "Type" => item.kind = value.split(" (0x").next().unwrap_or_default().to_owned(),
            "Disposition" => {
                let flags: Vec<_> = value
                    .trim_start_matches('[')
                    .split(']')
                    .next()
                    .unwrap_or_default()
                    .split(',')
                    .map(str::trim)
                    .collect();
                item.state = if flags.contains(&"disallowed") {
                    Some("未获允许")
                } else if flags.contains(&"disabled") {
                    Some("已停用")
                } else if flags.contains(&"enabled") && flags.contains(&"allowed") {
                    Some("已启用")
                } else {
                    None
                };
            }
            _ => {}
        }
    }
    items.retain(|item| !item.name.is_empty() || !item.identifier.is_empty());
    if !found || (items.is_empty() && !empty) {
        return Err(UNREADABLE.into());
    }
    Ok(items)
}

fn system_output(program: &str, args: &[&str]) -> Result<String, String> {
    let mut child = Command::new(program)
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "无法启动系统工具")?;
    let stdout = child.stdout.take().ok_or("无法读取系统工具输出")?;
    const LIMIT: u64 = 8 * 1024 * 1024;
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout
            .take(LIMIT + 1)
            .read_to_end(&mut bytes)
            .map(|_| bytes)
    });
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(code)) if code.success() => break,
            Ok(Some(_)) => return Err("系统工具执行失败，请检查权限或稍后重试".into()),
            Ok(None) if start.elapsed() < Duration::from_secs(30) => {
                std::thread::sleep(Duration::from_millis(60))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("任务超时或中断，请在系统设置中检查".into());
            }
        }
    }
    let bytes = reader
        .join()
        .ok()
        .and_then(Result::ok)
        .filter(|b| b.len() <= LIMIT as usize)
        .ok_or("读取系统工具输出失败或超出限制")?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn run(args: &Value, uid: u32, output: impl Fn(&str, &[&str]) -> Result<String, String>) -> Reply {
    let _guard = RUNNING.try_lock().map_err(|_| "已有维护任务正在运行")?;
    let actions = args["tasks"]
        .as_array()
        .filter(|a| !a.is_empty() && a.len() <= 3 && args["confirmed"] == true)
        .ok_or("请确认选择的任务")?;
    let mut commands = vec![];
    for (i, task) in actions.iter().enumerate() {
        if actions[..i].contains(task) {
            return Err("重复的维护任务".into());
        }
        let cmd = match task.as_str() {
            Some("quicklook") => ("/usr/bin/qlmanage", &["-r"][..]),
            Some("thumbnails") => ("/usr/bin/qlmanage", &["-r", "cache"][..]),
            Some("login") => ("/usr/bin/sfltool", &["dumpbtm"][..]),
            _ => return Err("不支持的维护任务".into()),
        };
        commands.push(cmd);
    }
    Ok(Value::Array(
        actions
            .iter()
            .zip(commands)
            .map(|(task, (program, argv))| {
                match output(program, argv).and_then(|text| {
                    if task == "login" {
                        login_items(&text, uid)
                    } else {
                        Ok(vec![])
                    }
                }) {
                    Ok(items) => json!({"task":task,"items":items}),
                    Err(error) => json!({"task":task,"error":error}),
                }
            })
            .collect(),
    ))
}

extern "C" {
    fn archive_show_login_items();
}

pub fn handle(action: &str, args: &Value) -> Reply {
    match action {
        // SAFETY: getuid has no preconditions and reads only the process UID.
        "maintenance.run" => run(args, unsafe { libc::getuid() }, system_output),
        "maintenance.settings" => {
            // SAFETY: this bridge dispatches the UI call on the main thread.
            unsafe { archive_show_login_items() };
            Ok(Value::Null)
        }
        _ => Err("未知的维护操作".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ITEMS: &str = "Records for UID -2 : system\n UUID: x\n Name: hidden\n Records for UID 501 : sample\n UUID: q\n Name: Demo\n Developer Name: Example\n Type: agent (0x10)\n Disposition: [enabled, allowed, notified] (0x3)\n Identifier: org.example.demo\n URL: secret\n UUID: v\n Name: Agent\n Disposition: [enabled, disallowed]\n Records for UID 502 : other\n UUID: z\n Name: hidden";
    #[test]
    fn current_user_only_and_fail_closed_for_unrecognized_formats() {
        let items = login_items(ITEMS, 501).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].state, Some("已启用"));
        assert_eq!(items[1].state, Some("未获允许"));
        assert!(!json!(items).to_string().contains("secret"));
        assert!(login_items(ITEMS, 0).is_err());
        assert!(login_items("Records for UID 501 :\nUnknown", 501).is_err());
        assert!(login_items("Records for UID 501 :\nItems: 0", 501)
            .unwrap()
            .is_empty());
    }
    #[test]
    fn validates_whole_batch_and_reports_individual_errors() {
        for tasks in [
            json!([]),
            json!(["quicklook", "resetbtm"]),
            json!(["login", "login"]),
        ] {
            assert!(run(
                &json!({"tasks":tasks,"confirmed":true}),
                501,
                |_, _| panic!()
            )
            .is_err());
        }
        assert!(run(&json!({"tasks":["login"]}), 501, |_, _| panic!()).is_err());
        let result = run(
            &json!({"tasks":["quicklook","thumbnails","login"],"confirmed":true}),
            501,
            |p, a| match (p, a) {
                ("/usr/bin/qlmanage", ["-r"]) => Ok(String::new()),
                ("/usr/bin/qlmanage", ["-r", "cache"]) => Err("failed".into()),
                ("/usr/bin/sfltool", ["dumpbtm"]) => Ok(ITEMS.into()),
                _ => panic!(),
            },
        )
        .unwrap();
        assert_eq!(result[1]["error"], "failed");
        assert_eq!(result[2]["items"][0]["name"], "Demo");
    }
}
