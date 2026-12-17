use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{ensure, Result};
use serde_json::{Map, Value};

use super::Antigravity;
use crate::agents::links;
use crate::core::*;
use crate::infra::env::Env;
use crate::infra::fs_tx::TxBuilder;
use crate::infra::json_doc;

/// Antigravity 有两条加载途径：`config/skills/` 下的软链，和 `skills.json` 登记的目录（可排除个别名字）。
/// 排除名单只管后者，所以关闭时两边都要处理。
impl SkillAdapter for Antigravity {
    fn modes(&self) -> Vec<SkillMode> {
        vec![
            SkillMode { value: "on", label: "开启", hint: "Antigravity 会在合适的时候自动使用" },
            SkillMode { value: "off", label: "关闭", hint: "完全不使用" },
        ]
    }

    fn link_dir(&self, _env: &Env, seat: &Seat) -> PathBuf {
        seat.home.join("config/skills")
    }

    fn states(&self, env: &Env, seat: &Seat) -> Result<BTreeMap<String, SkillState>> {
        let text = std::fs::read_to_string(config_file(seat)).unwrap_or_default();
        let config = json_doc::parse(&text)?;
        let dir = self.link_dir(env, seat);
        let mut names = links::skill_names(&env.skill_truth());
        names.extend(links::skill_names(&dir));
        Ok(names
            .into_iter()
            .map(|name| {
                let (link, target) = links::classify(env, &dir.join(&name));
                let listed = env.skill_truth().join(&name).exists() && via_entries(env, &config, &name);
                let linked = !matches!(link, LinkKind::Missing | LinkKind::Broken);
                let excluded = truth_entry(env, &config).is_some_and(|e| names_in(e, "exclude").any(|n| n == name));
                let state = SkillState {
                    mode: if listed || linked { "on" } else { "off" }.into(),
                    note: (excluded && linked).then(|| "之前关闭过，但可能仍会被加载。再关闭一次即可修好".into()),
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
        let on = mode == "on";
        if tx.read(&config_file(seat))?.is_some() {
            tx.edit(&config_file(seat), |text| json_doc::patch(text, |doc| set_excluded(env, doc, name, !on)))?;
        }
        if !on {
            return links::drop_link(env, &dir, name, tx);
        }
        let config = json_doc::parse(&tx.read(&config_file(seat))?.unwrap_or_default())?;
        if !via_entries(env, &config, name) {
            links::ensure_direct(env, &dir, name, tx)?;
        }
        Ok(())
    }

    fn cleanup(&self, seat: &Seat, name: &str, tx: &mut TxBuilder, env: &Env) -> Result<()> {
        let dir = self.link_dir(env, seat);
        let entry = dir.join(name);
        if std::fs::symlink_metadata(&entry).is_ok_and(|m| m.file_type().is_symlink()) {
            tx.unlink(&entry)?;
        }
        if tx.read(&config_file(seat))?.is_some() {
            tx.edit(&config_file(seat), |text| {
                json_doc::patch(text, |doc| {
                    set_excluded(env, doc, name, false)?;
                    if let Some(e) = doc
                        .get_mut("entries")
                        .and_then(Value::as_array_mut)
                        .into_iter()
                        .flatten()
                        .find(|e| is_truth(env, e))
                        .and_then(Value::as_object_mut)
                    {
                        if let Some(only) = e.get_mut("include_only").and_then(Value::as_array_mut) {
                            only.retain(|v| v != name);
                        }
                    }
                    Ok(())
                })
            })?;
        }
        Ok(())
    }
}

fn config_file(seat: &Seat) -> PathBuf {
    seat.home.join("config/skills.json")
}

fn is_truth(env: &Env, entry: &Value) -> bool {
    entry.get("path").and_then(Value::as_str).is_some_and(|p| env.expand(p.trim_end_matches('/')) == env.skill_truth())
}

fn truth_entry<'a>(env: &Env, config: &'a Value) -> Option<&'a Value> {
    config.get("entries")?.as_array()?.iter().find(|e| is_truth(env, e))
}

fn names_in<'a>(entry: &'a Value, key: &str) -> impl Iterator<Item = &'a str> {
    entry.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str)
}

fn via_entries(env: &Env, config: &Value, name: &str) -> bool {
    truth_entry(env, config).is_some_and(|e| {
        let only = e.get("include_only").is_none() || names_in(e, "include_only").any(|n| n == name);
        only && !names_in(e, "exclude").any(|n| n == name)
    })
}

fn set_excluded(env: &Env, doc: &mut Map<String, Value>, name: &str, excluded: bool) -> Result<()> {
    let entries = doc.get_mut("entries").and_then(Value::as_array_mut);
    let Some(entry) = entries.into_iter().flatten().find(|e| is_truth(env, e)).and_then(Value::as_object_mut) else {
        return Ok(());
    };
    let list = entry.entry("exclude").or_insert_with(|| Value::Array(vec![]));
    let Some(list) = list.as_array_mut() else { anyhow::bail!("exclude 不是数组，已停止修改") };
    let present = list.iter().any(|v| v == name);
    if excluded && !present {
        list.push(name.into());
        // 原本就是有序名单时保持有序，方便人读
        let sorted = list[..list.len() - 1].windows(2).all(|w| w[0].as_str() <= w[1].as_str());
        if sorted {
            list.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
        }
    } else if !excluded {
        list.retain(|v| v != name);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 关闭时进排除名单并摘软链_再打开能还原_其余字段不动() {
        let d = tempfile::tempdir().unwrap();
        let env = Env { home: std::fs::canonicalize(d.path()).unwrap(), app_data: d.path().join("data") };
        let seat = Antigravity.default_seat(&env);
        let truth = env.skill_truth().join("demo");
        std::fs::create_dir_all(&truth).unwrap();
        std::fs::write(truth.join("SKILL.md"), "x").unwrap();
        let dir = Antigravity.link_dir(&env, &seat);
        std::fs::create_dir_all(&dir).unwrap();
        std::os::unix::fs::symlink("../../../.agents/skills/demo", dir.join("demo")).unwrap();
        let src = format!("{{\n  \"future\": 1,\n  \"entries\": [\n    {{\n      \"path\": \"{}\",\n      \"exclude\": [\n        \"a\",\n        \"z\"\n      ],\n      \"keep\": true\n    }}\n  ]\n}}\n", env.skill_truth().display());
        std::fs::write(config_file(&seat), &src).unwrap();
        let svc = crate::infra::fs_tx::ChangeService::new(env.clone());
        let set = |mode: &str| {
            let mut tx = TxBuilder::new(&env, "t");
            Antigravity.set_mode(&seat, "demo", mode, &mut tx, &env).unwrap();
            svc.execute(&tx.finish()).unwrap();
            Antigravity.states(&env, &seat).unwrap()["demo"].mode.clone()
        };
        assert_eq!(Antigravity.states(&env, &seat).unwrap()["demo"].link, LinkKind::Direct);
        assert_eq!(set("off"), "off");
        let text = std::fs::read_to_string(config_file(&seat)).unwrap();
        assert!(text.contains("\"a\",\n        \"demo\",\n        \"z\"") && text.contains("\"future\": 1") && text.contains("\"keep\": true"));
        assert!(truth.join("SKILL.md").exists());
        assert_eq!(set("on"), "on");
        assert_eq!(std::fs::read_to_string(config_file(&seat)).unwrap(), src);
    }
}
