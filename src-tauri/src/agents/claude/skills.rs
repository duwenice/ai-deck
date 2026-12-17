use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{ensure, Result};
use serde_json::Value;

use super::Claude;
use crate::agents::links;
use crate::core::*;
use crate::infra::env::Env;
use crate::infra::fs_tx::TxBuilder;
use crate::infra::json_doc;

const MODES: [SkillMode; 4] = [
    SkillMode { value: "on", label: "开启", hint: "加载名称和完整介绍，Claude 遇到合适场景会自动触发" },
    SkillMode { value: "name-only", label: "仅名", hint: "只把名称放进提示词（更省 Token），觉得相关时再读详情" },
    SkillMode { value: "user-invocable-only", label: "手动", hint: "不会自动触发，必须你手动输入 /技能名 才会调用" },
    SkillMode { value: "off", label: "关闭", hint: "完全停用，不占任何上下文 Token" },
];

impl SkillAdapter for Claude {
    fn modes(&self) -> Vec<SkillMode> {
        MODES.to_vec()
    }

    fn link_dir(&self, _env: &Env, seat: &Seat) -> PathBuf {
        seat.home.join("skills")
    }

    fn states(&self, env: &Env, seat: &Seat) -> Result<BTreeMap<String, SkillState>> {
        let text = std::fs::read_to_string(seat.home.join("settings.json")).unwrap_or_default();
        let settings = json_doc::parse(&text)?;
        let overrides = settings.get("skillOverrides").and_then(Value::as_object);
        let dir = self.link_dir(env, seat);
        let mut names = links::skill_names(&env.skill_truth());
        names.extend(links::skill_names(&dir));
        Ok(names
            .into_iter()
            .map(|name| {
                let (link, target) = links::classify(env, &dir.join(&name));
                let missing = link == LinkKind::Missing;
                let mode = overrides.and_then(|o| o.get(&name)).and_then(Value::as_str).unwrap_or("on");
                let state = SkillState {
                    mode: if missing { "off".into() } else { mode.into() },
                    note: None,
                    link,
                    target: target.map(|t| env.tilde(&t)),
                };
                (name, state)
            })
            .collect())
    }

    fn set_mode(&self, seat: &Seat, name: &str, mode: &str, tx: &mut TxBuilder, env: &Env) -> Result<()> {
        ensure!(MODES.iter().any(|m| m.value == mode), "不支持的状态：{mode}");
        if mode != "off" {
            links::ensure_direct(env, &self.link_dir(env, seat), name, tx)?;
        }
        tx.edit(&seat.home.join("settings.json"), |text| {
            json_doc::patch(text, |settings| {
                let overrides = json_doc::object_entry(settings, "skillOverrides")?;
                // 默认就是 on，没写过的键不用多写一条
                if mode != "on" || overrides.contains_key(name) {
                    overrides.insert(name.into(), mode.into());
                }
                Ok(())
            })
        })
    }

    fn cleanup(&self, seat: &Seat, name: &str, tx: &mut TxBuilder, env: &Env) -> Result<()> {
        let dir = self.link_dir(env, seat);
        let entry = dir.join(name);
        if std::fs::symlink_metadata(&entry).is_ok_and(|m| m.file_type().is_symlink()) {
            tx.unlink(&entry)?;
        }
        let settings_file = seat.home.join("settings.json");
        if tx.read(&settings_file)?.is_some() {
            tx.edit(&settings_file, |text| {
                json_doc::patch(text, |settings| {
                    if let Some(overrides) = settings.get_mut("skillOverrides").and_then(Value::as_object_mut) {
                        overrides.remove(name);
                    }
                    Ok(())
                })
            })?;
        }
        Ok(())
    }
}
