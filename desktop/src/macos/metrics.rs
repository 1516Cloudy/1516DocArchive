#[path = "fan.rs"]
mod fan;
#[path = "sensors.rs"]
mod sensors;

use serde_json::{json, Value};
use std::{sync::Mutex, time::Instant};

static LAST: Mutex<Option<(Instant, Value)>> = Mutex::new(None);

fn rates(last: &Value, current: &mut Value, elapsed: f64) {
    // Discard stale or duplicate observations, counter resets and interface changes.
    if !(0.2..=3.).contains(&elapsed) {
        return;
    }
    let ticks = |s: &Value| serde_json::from_value::<[u32; 4]>(s["ticks"].clone());
    if let (Ok(a), Ok(b)) = (ticks(last), ticks(current)) {
        let diff: [u64; 4] = std::array::from_fn(|i| b[i].wrapping_sub(a[i]) as u64);
        let sum = diff.iter().sum::<u64>();
        if sum > 0 && sum < 100_000_000 {
            let scale = 100.0 / sum as f64;
            current["user"] = json!((diff[0] + diff[1]) as f64 * scale);
            current["system"] = json!(diff[2] as f64 * scale);
        }
    }
    let a = &last["network"];
    let b = &mut current["network"];
    if a["interfaces"].is_array() && a["interfaces"] == b["interfaces"] {
        for (counter, key) in [("rx", "down"), ("tx", "up")] {
            if let (Some(start), Some(end)) = (a[counter].as_u64(), b[counter].as_u64()) {
                if let Some(diff) = end.checked_sub(start) {
                    b[key] = json!(diff as f64 / elapsed);
                }
            }
        }
    }
}

pub fn handle(action: &str, args: &Value) -> Result<Value, String> {
    if action != "metrics.sample" {
        return fan::handle(action, args);
    }
    let mut previous = LAST.lock().map_err(|_| "系统采样中断，请重新启动")?;
    let mut result = sensors::system()?;
    let now = Instant::now();
    if let Some((at, ref last)) = *previous {
        rates(last, &mut result, now.duration_since(at).as_secs_f64());
    }
    *previous = Some((now, result.clone()));
    drop(previous);
    result
        .as_object_mut()
        .ok_or("无法读取系统指标")?
        .remove("ticks");
    if let Some(obj) = result["network"].as_object_mut() {
        obj.remove("interfaces");
    }
    result["sensors"] = sensors::thermals();
    result["control"] = fan::status();
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rate_uses_time_and_skips_stale_counter_resets() {
        let a = json!({"ticks":[30,5,4,3],"network":{"rx":100,"tx":80,"interfaces":[1]}});
        let mut b = json!({"ticks":[50,10,14,68],"network":{"rx":310,"tx":10,"interfaces":[1]}});
        let mut old = b.clone();
        rates(&a, &mut old, 5.);
        assert_eq!(old, b);
        rates(&a, &mut b, 2.);
        assert_eq!(b["user"], 25.);
        assert_eq!(b["system"], 10.);
        assert_eq!(b["network"]["down"], 105.);
        assert!(b["network"]["up"].is_null());
    }

    #[test]
    fn handles_wrapping_ticks_and_network_changes() {
        let a = json!({"ticks":[u32::MAX,0,0,0],"network":{"rx":3,"interfaces":[1]}});
        let mut b = json!({"ticks":[0,0,0,1],"network":{"rx":9,"interfaces":[2]}});
        rates(&a, &mut b, 1.);
        assert_eq!(b["user"], 50.);
        assert!(b["network"]["down"].is_null());
    }
}
