use serde_json::Value;
use std::ffi::{c_char, CStr};

extern "C" {
    fn da_system_readings() -> *mut c_char;
    fn da_sensor_readings() -> *mut c_char;
}

/// Every Objective-C entry point transfers a heap-allocated JSON string.
pub(super) unsafe fn decode(raw: *mut c_char) -> Result<Value, String> {
    if raw.is_null() {
        return Err("系统没有返回数据".into());
    }
    let result = unsafe { serde_json::from_slice(CStr::from_ptr(raw).to_bytes()) };
    unsafe { libc::free(raw.cast()) };
    result.map_err(|_| "无法识别系统数据".into())
}

pub(super) fn system() -> Result<Value, String> {
    unsafe { decode(da_system_readings()) }
}

pub(super) fn thermals() -> Value {
    unsafe { decode(da_sensor_readings()) }.unwrap_or_default()
}
