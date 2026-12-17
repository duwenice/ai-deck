//! 可编辑的 Markdown 原文。打开时给出指纹，保存时带回来核对，避免覆盖别处的改动。
use std::path::Path;

use anyhow::{Context, Result};
use serde::Serialize;

use crate::infra::diff::{self, DiffLine};
use crate::infra::fs_tx::{hash, ChangePlan, TxBuilder};

/// 编辑用的原文不能打码，否则一保存就把 `••••••` 写回文件
#[derive(Serialize, Debug)]
pub struct Document {
    pub path: String,
    pub exists: bool,
    pub text: String,
    pub hash: String,
    pub modified: Option<i64>,
}

#[derive(Serialize, Debug)]
pub struct Conflict {
    pub message: &'static str,
    /// 现在磁盘上的版本，选择「仍用我的版本」时以它为新的基准
    pub current_hash: String,
    /// 磁盘上的内容 → 编辑框里的内容，只用来看，已打码
    pub diff: Vec<DiffLine>,
}

#[derive(Debug)]
pub enum SavePlan {
    Ready(ChangePlan),
    Conflict(Conflict),
}

pub fn modified(path: &Path) -> Option<i64> {
    let time = std::fs::metadata(path).ok()?.modified().ok()?;
    i64::try_from(time.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs()).ok()
}

fn current(path: &Path) -> Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).context("文件读取失败"),
    }
}

pub fn read(path: &Path, display: String) -> Result<Document> {
    let text = current(path)?;
    let exists = text.is_some();
    let text = text.unwrap_or_default();
    Ok(Document { path: display, exists, hash: hash(&text), text, modified: modified(path) })
}

/// 比对和写入用同一次读到的原文，中间不留空档
pub fn plan_save(mut tx: TxBuilder, path: &Path, text: String, base_hash: &str) -> Result<SavePlan> {
    let before = current(path)?;
    let on_disk = before.as_deref().unwrap_or_default();
    let current_hash = hash(on_disk);
    if current_hash != base_hash {
        return Ok(SavePlan::Conflict(Conflict { message: "文件在你编辑期间已被外部修改", diff: diff::lines(on_disk, &text), current_hash }));
    }
    tx.replace(path, before, text);
    Ok(SavePlan::Ready(tx.finish()))
}
