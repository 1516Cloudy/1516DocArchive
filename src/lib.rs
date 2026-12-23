use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub mod classify;
pub mod operations;
pub mod planner;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub source: PathBuf,
    pub target: PathBuf,
    pub reason: String,
    pub size: u64,
    pub modified_ns: u64,
    pub conflict: bool,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Copy,
    Move,
}

/// Private local history, separate from both working directories.
pub fn state_dir() -> Result<PathBuf, String> {
    dirs::data_local_dir()
        .map(|p| p.join("cloud.1516.docarchive"))
        .ok_or_else(|| "无法确定本机应用数据目录".into())
}
