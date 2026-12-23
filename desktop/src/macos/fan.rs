use super::sensors;
use serde_json::Value;
use std::ffi::c_char;

extern "C" {
    fn da_fan_command(command: i32, index: i32, rpm: i32) -> *mut c_char;
}

fn command(code: i32, index: i32, rpm: i32) -> Result<Value, String> {
    let response = unsafe { sensors::decode(da_fan_command(code, index, rpm)) }?;
    match response["error"].as_str() {
        Some(message) => Err(message.to_owned()),
        None => Ok(response),
    }
}

pub(super) fn status() -> Value {
    command(0, 0, 0).unwrap_or_default()
}

fn target(args: &Value) -> Result<(i32, i32), String> {
    match (args["index"].as_i64(), args["rpm"].as_i64()) {
        (Some(index @ 0..=9), Some(rpm @ 1..=20000)) if args["confirmed"] == true => {
            Ok((index as i32, rpm as i32))
        }
        _ => Err("请确认风扇和目标转速".into()),
    }
}

pub(super) fn handle(action: &str, args: &Value) -> Result<Value, String> {
    match action {
        "metrics.authorize" if args["confirmed"] == true => command(1, 0, 0),
        "metrics.setFan" => {
            let (index, rpm) = target(args)?;
            command(2, index, rpm)
        }
        "metrics.restore" => command(3, 0, 0),
        _ => Err("不支持的风扇操作".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rejects_unconfirmed_and_invalid_targets_before_native_dispatch() {
        assert_eq!(
            target(&json!({"index":0,"rpm":2400,"confirmed":true})),
            Ok((0, 2400))
        );
        for invalid in [
            json!({"index":0,"rpm":2400}),
            json!({"index":10,"rpm":1000,"confirmed":true}),
            json!({"index":0,"rpm":-1,"confirmed":true}),
            json!({"index":0,"rpm":2500.5,"confirmed":true}),
            json!({"index":0,"rpm":u64::MAX,"confirmed":true}),
        ] {
            assert!(handle("metrics.setFan", &invalid).is_err());
        }
        assert!(handle("metrics.authorize", &Value::Null).is_err());
    }
}
