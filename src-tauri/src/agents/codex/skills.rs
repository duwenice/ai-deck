use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{ensure, Context, Result};
use toml_edit::{value, ArrayOfTables, DocumentMut, Item, Table};

use super::{config_file, Codex};
use crate::agents::links;
use crate::core::*;
use crate::infra::env::Env;
use crate::infra::fs_tx::TxBuilder;

/// Codex 0.178 实测会自己扫描 `~/.agents/skills`，删掉 `~/.codex/skills` 里的软链并不会停用，
/// 真正的开关是 config.toml 的 `[[skills.config]] enabled = false`。两处一起改，状态才一致。
impl SkillAdapter for Codex {
    fn modes(&self) -> Vec<SkillMode> {
        vec![
            SkillMode { value: "on", label: "开启", hint: "Codex 会在合适的时候自动使用" },
            SkillMode { value: "off", label: "关闭", hint: "完全不使用" },
        ]
    }

    fn link_dir(&self, _env: &Env, seat: &Seat) -> PathBuf {
        seat.home.join("skills")
    }

    fn states(&self, env: &Env, seat: &Seat) -> Result<BTreeMap<String, SkillState>> {
        let text = std::fs::read_to_string(config_file(seat)).unwrap_or_default();
        let doc: DocumentMut = text.parse().context("config.toml 不是合法的 TOML")?;
        let disabled: HashSet<PathBuf> = disabled_paths(&doc).map(|p| canonical(Path::new(p))).collect();
        let dir = self.link_dir(env, seat);
        let mut names = links::skill_names(&env.skill_truth());
        names.extend(links::skill_names(&dir));
        Ok(names
            .into_iter()
            .map(|name| {
                let (link, target) = links::classify(env, &dir.join(&name));
                let truth = env.skill_truth().join(&name).join("SKILL.md");
                let file = if truth.is_file() { truth } else { dir.join(&name).join("SKILL.md") };
                let off = disabled.contains(&canonical(&file));
                let state = SkillState {
                    mode: if off { "off" } else { "on" }.into(),
                    note: None,
                    link,
                    target: target.map(|t| env.tilde(&t)),
                };
                (name, state)
            })
            .collect())
    }

    fn set_mode(&self, seat: &Seat, name: &str, mode: &str, tx: &mut TxBuilder, env: &Env) -> Result<()> {
        ensure!(matches!(mode, "on" | "off"), "不支持的状态：{mode}");
        let dir = self.link_dir(env, seat);
        let truth = env.skill_truth().join(name).join("SKILL.md");
        let file = if tx.will_exist(&truth) { truth } else { dir.join(name).join("SKILL.md") };
        tx.edit(&config_file(seat), |text| set_disabled(text, &file, mode == "off"))?;
        if mode == "off" {
            links::drop_link(env, &dir, name, tx)
        } else {
            links::ensure_direct(env, &dir, name, tx)
        }
    }

    fn cleanup(&self, seat: &Seat, name: &str, tx: &mut TxBuilder, env: &Env) -> Result<()> {
        let dir = self.link_dir(env, seat);
        let entry = dir.join(name);
        if std::fs::symlink_metadata(&entry).is_ok_and(|m| m.file_type().is_symlink()) {
            tx.unlink(&entry)?;
        }
        let cfg = config_file(seat);
        if tx.read(&cfg)?.is_some() {
            let truth = env.skill_truth().join(name).join("SKILL.md");
            let local = dir.join(name).join("SKILL.md");
            tx.edit(&cfg, |text| {
                let text = set_disabled(text, &truth, false)?;
                set_disabled(&text, &local, false)
            })?;
        }
        Ok(())
    }
}

fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn is_disabled(t: &Table) -> bool {
    t.get("enabled").and_then(Item::as_bool) == Some(false)
}

fn disabled_paths(doc: &DocumentMut) -> impl Iterator<Item = &str> {
    let list = doc.get("skills").and_then(|s| s.get("config")).and_then(Item::as_array_of_tables);
    list.into_iter().flat_map(ArrayOfTables::iter).filter(|t| is_disabled(t)).filter_map(|t| t.get("path")?.as_str())
}

fn set_disabled(text: &str, file: &Path, disabled: bool) -> Result<String> {
    let mut doc: DocumentMut = text.parse().context("不是合法的 TOML，已停止修改")?;
    let target = canonical(file);
    let already = disabled_paths(&doc).any(|p| canonical(Path::new(p)) == target);
    if already == disabled {
        return Ok(text.to_string());
    }
    let skills = doc.entry("skills").or_insert_with(|| {
        let mut t = Table::new();
        t.set_implicit(true);
        Item::Table(t)
    });
    let skills = skills.as_table_mut().context("skills 段的写法不支持自动修改，请手动调整")?;
    let list = skills.entry("config").or_insert_with(|| Item::ArrayOfTables(ArrayOfTables::new()));
    let list = list.as_array_of_tables_mut().context("skills.config 的写法不支持自动修改，请手动调整")?;
    if disabled {
        let mut t = Table::new();
        t.insert("path", value(file.display().to_string()));
        t.insert("enabled", value(false));
        list.push(t);
    } else {
        list.retain(|t| !(is_disabled(t) && t.get("path").and_then(Item::as_str).is_some_and(|p| canonical(Path::new(p)) == target)));
    }
    Ok(doc.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 停用再启用_其余内容逐字节不变() {
        let src = "# 注释\nmodel = \"x\"\n\n[skills]\n[[skills.config]]\npath = \"/a/pdf/SKILL.md\"\nenabled = false\n\n[features]\nmulti = true # 行尾\n";
        let off = set_disabled(src, Path::new("/t/demo/SKILL.md"), true).unwrap();
        assert!(off.contains("/t/demo/SKILL.md") && off.contains("# 注释") && off.contains("multi = true # 行尾"));
        assert_eq!(set_disabled(&off, Path::new("/t/demo/SKILL.md"), false).unwrap(), src);
    }

    #[test]
    fn 没有_skills_段时也能新增() {
        let off = set_disabled("model = \"x\"\n", Path::new("/t/demo/SKILL.md"), true).unwrap();
        assert!(off.starts_with("model = \"x\"\n"));
        let doc: DocumentMut = off.parse().unwrap();
        assert_eq!(disabled_paths(&doc).collect::<Vec<_>>(), ["/t/demo/SKILL.md"]);
    }
}
