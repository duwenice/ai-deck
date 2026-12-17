//! Skill 矩阵：真值在 `~/.agents/skills`，各 Agent / 席位只是开关和软链。
use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::agents::links;
use crate::core::registry::AgentRegistry;
use crate::core::{LinkKind, Seat, SkillMode, SkillState};
use crate::infra::env::Env;
use crate::infra::frontmatter;
use crate::infra::fs_tx::{self, Category, ChangePlan, TxBuilder};
use crate::infra::shell;
use crate::memory::{self, SavePlan};

#[derive(Serialize)]
pub struct SkillTarget {
    pub agent: String,
    pub seat: String,
    pub seat_name: String,
    pub modes: Vec<SkillMode>,
    pub error: Option<String>,
}

#[derive(Serialize)]
pub struct SkillRow {
    pub name: String,
    pub description: String,
    pub source: String,
    pub in_truth: bool,
    /// 键是 `agent/seat`
    pub states: BTreeMap<String, SkillState>,
}

#[derive(Serialize)]
pub struct SkillOverview {
    pub truth_dir: String,
    pub targets: Vec<SkillTarget>,
    pub skills: Vec<SkillRow>,
    pub magpie_links: Vec<MagpieLink>,
}

#[derive(Serialize, Clone, Debug)]
pub struct MagpieLink {
    pub agent: String,
    pub seat: String,
    pub name: String,
    pub path: String,
    pub via: String,
    /// 真值目录里有同名 Skill 且内容是同一份，才能安全改直连
    pub repairable: bool,
}

pub fn overview(env: &Env, registry: &AgentRegistry, seats: &[Seat]) -> SkillOverview {
    let mut targets = vec![];
    let mut rows: BTreeMap<String, SkillRow> = BTreeMap::new();
    for seat in installed(seats) {
        let Some(adapter) = registry.get(&seat.agent).ok().and_then(|a| a.skills()) else { continue };
        // 一家配置坏了只影响它自己这一列
        let (states, error) = match adapter.states(env, seat) {
            Ok(states) => (states, None),
            Err(e) => (BTreeMap::new(), Some(format!("{e:#}"))),
        };
        for (name, state) in states {
            let row = rows.entry(name).or_insert_with_key(|name| describe(env, adapter.link_dir(env, seat).join(name), name));
            row.states.insert(format!("{}/{}", seat.agent, seat.id), state);
        }
        targets.push(SkillTarget {
            agent: seat.agent.clone(),
            seat: seat.id.clone(),
            seat_name: seat.name.clone(),
            modes: adapter.modes(),
            error,
        });
    }
    SkillOverview {
        truth_dir: env.tilde(&env.skill_truth()),
        targets,
        skills: rows.into_values().collect(),
        magpie_links: magpie_links(env, registry, seats),
    }
}

fn installed(seats: &[Seat]) -> impl Iterator<Item = &Seat> {
    seats.iter().filter(|s| s.home.is_dir())
}

#[derive(Serialize)]
pub struct SkillDetail {
    pub name: String,
    pub source: String,
    pub text: String,
    pub hash: String,
}

#[derive(Deserialize, Debug)]
pub struct NewSkill {
    pub name: String,
    pub description: String,
    pub body: String,
}

/// 只认列表里有的技能，名字不会被当成任意路径
fn skill_file(env: &Env, registry: &AgentRegistry, seats: &[Seat], name: &str) -> Result<std::path::PathBuf> {
    check_name(name)?;
    let links = installed(seats).filter_map(|seat| Some(registry.get(&seat.agent).ok()?.skills()?.link_dir(env, seat)));
    std::iter::once(env.skill_truth())
        .chain(links)
        .map(|dir| dir.join(name).join("SKILL.md"))
        .find(|file| file.is_file())
        .with_context(|| format!("没有找到技能 {name} 的说明文件"))
}

pub fn detail(env: &Env, registry: &AgentRegistry, seats: &[Seat], name: &str) -> Result<SkillDetail> {
    let file = skill_file(env, registry, seats, name)?;
    let text = std::fs::read_to_string(&file)?;
    Ok(SkillDetail { name: name.into(), source: env.tilde(&file), hash: fs_tx::hash(&text), text })
}

pub fn reveal(env: &Env, registry: &AgentRegistry, seats: &[Seat], name: &str) -> Result<()> {
    shell::reveal(&skill_file(env, registry, seats, name)?)
}

pub fn plan_save(env: &Env, registry: &AgentRegistry, seats: &[Seat], name: &str, text: String, base_hash: &str) -> Result<SavePlan> {
    let file = skill_file(env, registry, seats, name)?;
    let mut tx = TxBuilder::new(env, format!("修改技能 {name}"));
    tx.categorize(Category::Skill);
    tx.describe(format!("保存对技能 {name} 的修改。"));
    memory::plan_document_save(tx, &file, text, base_hash)
}

pub fn plan_create(env: &Env, registry: &AgentRegistry, all_seats: &[Seat], enabled: &[Seat], new: &NewSkill) -> Result<ChangePlan> {
    let name = new.name.trim();
    let valid = (1..=64).contains(&name.chars().count()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    ensure!(valid, "技能名称只能用英文字母、数字、连字符和下划线，最长 64 字符");
    let dir = env.skill_truth().join(name);
    ensure!(std::fs::symlink_metadata(&dir).is_err(), "技能 {name} 已经存在，请换一个名称");
    let desc = frontmatter::quoted(new.description.trim());
    let text = format!("---\nname: {name}\ndescription: {desc}\n---\n\n{}\n", new.body.trim());
    let mut tx = TxBuilder::new(env, format!("新增技能 {name}"));
    tx.categorize(Category::Skill);
    tx.describe(format!("在 ~/.agents/skills/{name} 创建技能，并按勾选结果启用。"));
    tx.mkdir(&dir);
    tx.write(&dir.join("SKILL.md"), text)?;
    for seat in installed(all_seats) {
        let Some(adapter) = registry.get(&seat.agent).ok().and_then(|a| a.skills()) else { continue };
        let on = enabled.iter().any(|s| s.agent == seat.agent && s.id == seat.id);
        if on {
            adapter.set_mode(seat, name, "on", &mut tx, env)?;
        } else if seat.agent != "claude" {
            // Codex 与 Antigravity 会自动扫描 ~/.agents/skills，未勾选的需要显式关闭
            adapter.set_mode(seat, name, "off", &mut tx, env)?;
        }
    }
    Ok(tx.finish())
}

pub fn plan_delete(env: &Env, registry: &AgentRegistry, seats: &[Seat], name: &str) -> Result<ChangePlan> {
    check_name(name)?;
    let mut tx = TxBuilder::new(env, format!("删除技能 {name}"));
    tx.categorize(Category::Skill);
    tx.describe(format!("从各 Agent 移除技能 {name} 的入口与配置，并把技能目录移入废纸篓（可在操作历史撤销或废纸篓找回）。"));
    let mut dirs_to_trash = vec![];
    let truth = env.skill_truth().join(name);
    if std::fs::symlink_metadata(&truth).is_ok_and(|m| m.file_type().is_dir()) {
        dirs_to_trash.push(truth);
    }
    for seat in installed(seats) {
        let Some(adapter) = registry.get(&seat.agent).ok().and_then(|a| a.skills()) else { continue };
        adapter.cleanup(seat, name, &mut tx, env)?;
        let local = adapter.link_dir(env, seat).join(name);
        if std::fs::symlink_metadata(&local).is_ok_and(|m| m.file_type().is_dir()) {
            dirs_to_trash.push(local);
        }
    }
    for dir in dirs_to_trash {
        tx.trash_dir(&dir)?;
    }
    let plan = tx.finish();
    ensure!(!plan.ops.is_empty(), "没有找到技能 {name}");
    Ok(plan)
}

fn check_name(name: &str) -> Result<()> {
    ensure!(!name.is_empty() && !name.contains('/') && !name.starts_with('.'), "技能名称不合法");
    Ok(())
}

fn describe(env: &Env, fallback: std::path::PathBuf, name: &str) -> SkillRow {
    let truth = env.skill_truth().join(name);
    let in_truth = truth.exists();
    let dir = if in_truth { truth } else { fallback };
    let text = std::fs::read_to_string(dir.join("SKILL.md")).unwrap_or_default();
    SkillRow {
        name: name.into(),
        description: frontmatter::field(&text, "description").unwrap_or_default(),
        source: env.tilde(&dir),
        in_truth,
        states: BTreeMap::new(),
    }
}

pub fn plan_set(env: &Env, registry: &AgentRegistry, seat: &Seat, name: &str, mode: &str) -> Result<ChangePlan> {
    check_name(name)?;
    let agent = registry.get(&seat.agent)?;
    let adapter = agent.skills().context("这个 Agent 不支持技能管理")?;
    let label = adapter.modes().iter().find(|m| m.value == mode).map_or(mode, |m| m.label);
    let mut tx = TxBuilder::new(env, format!("{}：技能 {name} 设为{label}", seat.label(agent.info().name)));
    tx.categorize(Category::Skill);
    adapter.set_mode(seat, name, mode, &mut tx, env)?;
    Ok(tx.finish())
}

pub fn magpie_links(env: &Env, registry: &AgentRegistry, seats: &[Seat]) -> Vec<MagpieLink> {
    let mut out = vec![];
    for seat in installed(seats) {
        let Some(adapter) = registry.get(&seat.agent).ok().and_then(|a| a.skills()) else { continue };
        let dir = adapter.link_dir(env, seat);
        for name in links::skill_names(&dir) {
            let path = dir.join(&name);
            let (LinkKind::Magpie, Some(via)) = links::classify(env, &path) else { continue };
            let truth = std::fs::canonicalize(env.skill_truth().join(&name)).ok();
            // 中转链断了但真值还在，也可以直接接回真值
            let repairable = truth.is_some() && (std::fs::canonicalize(&path).ok() == truth || !path.exists());
            out.push(MagpieLink {
                agent: seat.agent.clone(),
                seat: seat.id.clone(),
                name,
                path: env.tilde(&path),
                via: env.tilde(&via),
                repairable,
            });
        }
    }
    out
}

pub fn plan_unbind_magpie(env: &Env, registry: &AgentRegistry, seats: &[Seat]) -> Result<ChangePlan> {
    let mut tx = TxBuilder::new(env, "技能改为直连，不再经过 Magpie");
    tx.categorize(Category::Skill);
    let links = magpie_links(env, registry, seats);
    let fixable = links.iter().filter(|l| l.repairable).count();
    tx.describe(format!("把 {fixable} 个技能软链改为直接指向 ~/.agents/skills。技能内容和 Magpie 本身都不会动。"));
    for link in links {
        if link.repairable {
            tx.link(&env.expand(&link.path), &env.skill_truth().join(&link.name))?;
        } else {
            tx.warn(format!("{} 在 ~/.agents/skills 里没有对应的技能，保持原样", link.path));
        }
    }
    Ok(tx.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infra::fs_tx::ChangeService;
    use std::os::unix::fs::symlink;

    #[test]
    fn magpie_中转软链改直连_内容不同的保持原样() {
        let d = tempfile::tempdir().unwrap();
        let home = std::fs::canonicalize(d.path()).unwrap();
        let env = Env { app_data: home.join("data"), home: home.clone() };
        let lib = home.join(".config/magpie/library/skills");
        let dir = home.join(".claude/skills");
        for p in [&lib, &dir, &home.join(".agents/skills/a"), &home.join(".agents/skills/b"), &lib.join("b")] {
            std::fs::create_dir_all(p).unwrap();
        }
        std::fs::write(home.join(".agents/skills/a/SKILL.md"), "---\nname: a\ndescription: 示例\n---\n").unwrap();
        symlink(home.join(".agents/skills/a"), lib.join("a")).unwrap();
        symlink(lib.join("a"), dir.join("a")).unwrap();
        symlink(lib.join("b"), dir.join("b")).unwrap();
        let registry = AgentRegistry::builtin();
        let seats: Vec<Seat> = registry.iter().map(|a| a.seats().default_seat(&env)).collect();
        let found = magpie_links(&env, &registry, &seats);
        assert_eq!(found.iter().map(|l| (l.name.as_str(), l.repairable)).collect::<Vec<_>>(), [("a", true), ("b", false)]);
        let plan = plan_unbind_magpie(&env, &registry, &seats).unwrap();
        assert_eq!(std::fs::read_link(dir.join("a")).unwrap(), lib.join("a"), "预览不改盘");
        let svc = ChangeService::new(env.clone());
        let done = svc.execute(&plan).unwrap();
        assert_eq!(std::fs::read_link(dir.join("a")).unwrap(), home.join(".agents/skills/a"));
        assert_eq!(std::fs::read_link(dir.join("b")).unwrap(), lib.join("b"));
        svc.execute(&svc.plan_restore(&done.backup_id).unwrap()).unwrap();
        assert_eq!(std::fs::read_link(dir.join("a")).unwrap(), lib.join("a"));
    }

    #[test]
    fn claude_四态切换只动_skill_overrides() {
        let d = tempfile::tempdir().unwrap();
        let home = std::fs::canonicalize(d.path()).unwrap();
        let env = Env { app_data: home.join("data"), home: home.clone() };
        std::fs::create_dir_all(home.join(".agents/skills/a")).unwrap();
        std::fs::write(home.join(".agents/skills/a/SKILL.md"), "x").unwrap();
        std::fs::create_dir_all(home.join(".claude/skills")).unwrap();
        symlink(home.join(".agents/skills/a"), home.join(".claude/skills/a")).unwrap();
        let src = "{\n  \"hooks\": {},\n  \"skillOverrides\": {\n    \"z\": \"off\"\n  },\n  \"theme\": \"x\"\n}\n";
        std::fs::write(home.join(".claude/settings.json"), src).unwrap();
        let registry = AgentRegistry::builtin();
        let seat = registry.get("claude").unwrap().seats().default_seat(&env);
        for mode in ["name-only", "user-invocable-only", "off", "on"] {
            let plan = plan_set(&env, &registry, &seat, "a", mode).unwrap();
            ChangeService::new(env.clone()).execute(&plan).unwrap();
            let text = std::fs::read_to_string(home.join(".claude/settings.json")).unwrap();
            let want = src.replace("\"z\": \"off\"", &format!("\"z\": \"off\",\n    \"a\": \"{mode}\""));
            assert_eq!(text, want);
            assert_eq!(overview(&env, &registry, std::slice::from_ref(&seat)).skills[0].states["claude/default"].mode, mode);
        }
        assert!(plan_set(&env, &registry, &seat, "a", "bogus").is_err());
    }

    #[test]
    fn 详情只认得到技能名_不接受路径() {
        let d = tempfile::tempdir().unwrap();
        let env = Env { home: d.path().into(), app_data: d.path().join("data") };
        std::fs::create_dir_all(env.skill_truth().join("a")).unwrap();
        std::fs::write(env.skill_truth().join("a/SKILL.md"), "# 说明").unwrap();
        let registry = AgentRegistry::builtin();
        assert_eq!(detail(&env, &registry, &[], "a").unwrap().text, "# 说明");
        for bad in ["../a", "..", "", "a/b", "没有"] {
            assert!(detail(&env, &registry, &[], bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn 技能新建_编辑_删除移废纸篓且可撤销() {
        let d = tempfile::tempdir().unwrap();
        let home = std::fs::canonicalize(d.path()).unwrap();
        let env = Env { app_data: home.join("data"), home: home.clone() };
        std::fs::create_dir_all(home.join(".claude/skills")).unwrap();
        std::fs::write(home.join(".claude/settings.json"), "{\n  \"skillOverrides\": {}\n}\n").unwrap();
        let registry = AgentRegistry::builtin();
        let claude = registry.get("claude").unwrap().seats().default_seat(&env);
        let seats = vec![claude.clone()];
        let svc = ChangeService::new(env.clone());

        // Create
        let plan = plan_create(&env, &registry, &seats, &seats, &NewSkill { name: "demo-skill".into(), description: "测试技能".into(), body: "# 标题\n内容".into() }).unwrap();
        svc.execute(&plan).unwrap();
        let info = detail(&env, &registry, &seats, "demo-skill").unwrap();
        assert!(info.text.contains("测试技能"));
        assert!(home.join(".claude/skills/demo-skill").is_symlink());

        // Edit
        let SavePlan::Ready(save_plan) = plan_save(&env, &registry, &seats, "demo-skill", format!("{}\n追加", info.text), &info.hash).unwrap() else {
            panic!("should be ready");
        };
        svc.execute(&save_plan).unwrap();
        assert!(detail(&env, &registry, &seats, "demo-skill").unwrap().text.contains("追加"));

        // Delete -> moves dir to .Trash, cleans symlink & overrides, undo restores all
        let mode_plan = plan_set(&env, &registry, &claude, "demo-skill", "name-only").unwrap();
        svc.execute(&mode_plan).unwrap();
        let del_plan = plan_delete(&env, &registry, &seats, "demo-skill").unwrap();
        let done = svc.execute(&del_plan).unwrap();
        assert!(!env.skill_truth().join("demo-skill").exists());
        assert!(!home.join(".claude/skills/demo-skill").exists());
        assert!(!std::fs::read_to_string(home.join(".claude/settings.json")).unwrap().contains("demo-skill"));

        // Restore from backup brings skill back from Trash
        let restore = svc.plan_restore(&done.backup_id).unwrap();
        svc.execute(&restore).unwrap();
        assert!(env.skill_truth().join("demo-skill/SKILL.md").is_file());
        assert!(home.join(".claude/skills/demo-skill").is_symlink());
    }
}
