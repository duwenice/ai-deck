//! 三家共用的 Skill 软链判定
use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use anyhow::Result;

use crate::core::LinkKind;
use crate::infra::env::Env;
use crate::infra::fs_tx::TxBuilder;

fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::ParentDir => drop(out.pop()),
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// 软链的下一跳（绝对路径）。不是软链返回 None。
pub fn next_hop(path: &Path) -> Option<PathBuf> {
    let raw = std::fs::read_link(path).ok()?;
    Some(normalize(&path.parent()?.join(raw)))
}

pub fn classify(env: &Env, path: &Path) -> (LinkKind, Option<PathBuf>) {
    let Ok(meta) = std::fs::symlink_metadata(path) else { return (LinkKind::Missing, None) };
    if !meta.file_type().is_symlink() {
        return (LinkKind::Local, None);
    }
    let Some(target) = next_hop(path) else { return (LinkKind::Broken, None) };
    let kind = if target.starts_with(env.magpie_root()) {
        LinkKind::Magpie
    } else if !path.exists() {
        LinkKind::Broken
    } else if target.starts_with(env.skill_truth()) {
        LinkKind::Direct
    } else {
        LinkKind::Other
    };
    (kind, Some(target))
}

/// 目录下的 Skill 名：含 SKILL.md 的子目录，以及（可能已断的）软链
pub fn skill_names(dir: &Path) -> BTreeSet<String> {
    let Ok(rd) = std::fs::read_dir(dir) else { return BTreeSet::new() };
    rd.flatten()
        .filter(|e| e.path().join("SKILL.md").is_file() || e.file_type().is_ok_and(|t| t.is_symlink()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !n.starts_with('.'))
        .collect()
}

/// 让软链直指真值目录；已经直连或是真实目录则不动。
pub fn ensure_direct(env: &Env, dir: &Path, name: &str, tx: &mut TxBuilder) -> Result<()> {
    let truth = env.skill_truth().join(name);
    let path = dir.join(name);
    let (kind, _) = classify(env, &path);
    if tx.will_exist(&truth) && !matches!(kind, LinkKind::Direct | LinkKind::Local) {
        tx.link(&path, &truth)?;
    }
    Ok(())
}

/// 移除软链；真实目录不碰。
pub fn drop_link(env: &Env, dir: &Path, name: &str, tx: &mut TxBuilder) -> Result<()> {
    let path = dir.join(name);
    if !matches!(classify(env, &path).0, LinkKind::Local | LinkKind::Missing) {
        tx.unlink(&path)?;
    }
    Ok(())
}
