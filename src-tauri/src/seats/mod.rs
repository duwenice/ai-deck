//! 多席位：只管目录隔离和官方登录入口，不读 Keychain、不碰 token、不自动切号。
mod launch;

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};

pub use launch::LaunchAction;

use crate::core::registry::AgentRegistry;
use crate::core::{AgentAdapter, Seat, SeatProfile, DEFAULT_SEAT};
use crate::infra::env::Env;
use crate::infra::fs_tx::{atomic_write, ChangePlan, TxBuilder};
use crate::infra::shell::find_binary;
use crate::settings::Settings;

#[derive(Serialize, Deserialize, Default)]
struct Registered {
    #[serde(default)]
    seats: Vec<Seat>,
}

#[derive(Serialize)]
pub struct SeatView {
    pub seat: Seat,
    pub dir: String,
    pub profile: SeatProfile,
    pub cli: Option<String>,
    pub command: String,
    pub alias: Option<String>,
    /// 同一目录换过账号时给出提醒，历史用量无法再按账号分开
    pub account_changed: bool,
}

pub struct SeatService {
    env: Env,
}

impl SeatService {
    pub fn new(env: Env) -> Self {
        Self { env }
    }

    fn file(&self) -> PathBuf {
        self.env.app_data.join("seats.json")
    }

    fn accounts_file(&self) -> PathBuf {
        self.env.app_data.join("seat-accounts.json")
    }

    fn registered(&self) -> Registered {
        std::fs::read(self.file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn list(&self, registry: &AgentRegistry) -> Vec<Seat> {
        let custom = self.registered().seats;
        registry
            .iter()
            .flat_map(|agent| {
                let id = agent.info().id;
                std::iter::once(agent.seats().default_seat(&self.env)).chain(custom.iter().filter(move |s| s.agent == id).cloned())
            })
            .collect()
    }

    pub fn find(&self, registry: &AgentRegistry, agent: &str, id: &str) -> Result<Seat> {
        self.list(registry).into_iter().find(|s| s.agent == agent && s.id == id).with_context(|| format!("找不到账号 {agent}/{id}"))
    }

    pub fn overview(&self, registry: &AgentRegistry) -> Vec<SeatView> {
        let known = self.accounts();
        let mut seen = known.clone();
        let views = self
            .list(registry)
            .into_iter()
            .filter_map(|seat| {
                let agent = registry.get(&seat.agent).ok()?;
                let profile = agent.seats().profile(&self.env, &seat);
                let key = format!("{}/{}", seat.agent, seat.id);
                let account_changed = match (&profile.account_id, known.get(&key)) {
                    (Some(now), Some(before)) => now != before,
                    (Some(now), None) => {
                        seen.insert(key, now.clone());
                        false
                    }
                    _ => false,
                };
                Some(SeatView {
                    dir: self.env.tilde(&seat.home),
                    cli: find_binary(&self.env.home, agent.info().binary).map(|p| self.env.tilde(&p)),
                    command: launch::command_line(&self.env, agent, &seat, LaunchAction::Session),
                    alias: launch::alias_line(&self.env, agent, &seat),
                    profile,
                    account_changed,
                    seat,
                })
            })
            .collect();
        if seen != known {
            let _ = self.save_accounts(&seen);
        }
        views
    }

    fn accounts(&self) -> BTreeMap<String, String> {
        std::fs::read(self.accounts_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn save_accounts(&self, accounts: &BTreeMap<String, String>) -> Result<()> {
        atomic_write(&self.accounts_file(), &serde_json::to_string_pretty(accounts)?)
    }

    pub fn acknowledge_account(&self, registry: &AgentRegistry, agent: &str, id: &str) -> Result<()> {
        let seat = self.find(registry, agent, id)?;
        let mut accounts = self.accounts();
        if let Some(now) = registry.get(agent)?.seats().profile(&self.env, &seat).account_id {
            accounts.insert(format!("{agent}/{id}"), now);
        }
        self.save_accounts(&accounts)
    }

    pub fn plan_create(&self, registry: &AgentRegistry, agent: &str, slug: &str, name: &str) -> Result<ChangePlan> {
        let adapter = registry.get(agent)?;
        let root = adapter.seats().isolated_root(&self.env).with_context(|| format!("{} 暂不支持多账号", adapter.info().name))?;
        self.check_slug(registry, agent, slug)?;
        let seat = new_seat(agent, slug, name, root.join(slug));
        let mut tx = TxBuilder::new(&self.env, format!("添加 {} 账号「{}」", adapter.info().name, seat.name));
        adapter.seats().plan_create(&self.env, &seat, &mut tx)?;
        let mut all = self.registered();
        all.seats.push(seat);
        tx.write(&self.file(), serde_json::to_string_pretty(&all)?)?;
        Ok(tx.finish())
    }

    /// 登记已经存在的隔离目录，不写目录里的任何东西
    pub fn register(&self, registry: &AgentRegistry, agent: &str, slug: &str, name: &str, dir: &str) -> Result<()> {
        registry.get(agent)?.seats().isolated_root(&self.env).context("这个 Agent 暂不支持多账号")?;
        self.check_slug(registry, agent, slug)?;
        let home = self.env.expand(dir);
        ensure!(home.is_absolute() && home.is_dir(), "目录不存在：{dir}");
        ensure!(!self.list(registry).iter().any(|s| s.home == home), "这个目录已经添加过");
        // 快照文件按目录名区分席位，两者必须一致
        ensure!(home.file_name().is_some_and(|n| n == slug), "目录标识必须和目录名一致");
        let mut all = self.registered();
        all.seats.push(new_seat(agent, slug, name, home));
        atomic_write(&self.file(), &serde_json::to_string_pretty(&all)?)
    }

    /// 只从列表移除，目录和登录状态都不动
    pub fn unregister(&self, agent: &str, id: &str) -> Result<()> {
        ensure!(id != DEFAULT_SEAT, "默认账号不能移除");
        let mut all = self.registered();
        all.seats.retain(|s| !(s.agent == agent && s.id == id));
        atomic_write(&self.file(), &serde_json::to_string_pretty(&all)?)
    }

    pub fn rename(&self, agent: &str, id: &str, name: &str) -> Result<()> {
        ensure!(id != DEFAULT_SEAT, "默认账号不能改名");
        let name = name.trim();
        ensure!((1..=40).contains(&name.chars().count()), "名称需在 1–40 个字之间");
        let mut all = self.registered();
        let seat = all.seats.iter_mut().find(|s| s.agent == agent && s.id == id).context("找不到这个账号")?;
        seat.name = name.into();
        atomic_write(&self.file(), &serde_json::to_string_pretty(&all)?)
    }

    pub fn reveal(&self, registry: &AgentRegistry, agent: &str, id: &str) -> Result<()> {
        let seat = self.find(registry, agent, id)?;
        ensure!(seat.home.exists(), "目录不存在：{}", self.env.tilde(&seat.home));
        crate::infra::shell::reveal(&seat.home)
    }

    pub fn read_config(&self, registry: &AgentRegistry, agent: &str, id: &str) -> Result<crate::core::SeatConfig> {
        let seat = self.find(registry, agent, id)?;
        Ok(registry.get(agent)?.seats().read_config(&self.env, &seat))
    }

    pub fn plan_update_config(&self, registry: &AgentRegistry, agent: &str, id: &str, model: Option<&str>, proxy: Option<&str>) -> Result<ChangePlan> {
        let seat = self.find(registry, agent, id)?;
        let adapter = registry.get(agent)?;
        let mut tx = TxBuilder::new(&self.env, format!("修改 {} 配置", seat.label(adapter.info().name)));
        tx.describe("更新这个账号的默认模型或代理设置，其它配置保持不变。");
        adapter.seats().plan_update_config(&self.env, &seat, model, proxy, &mut tx)?;
        Ok(tx.finish())
    }

    fn check_slug(&self, registry: &AgentRegistry, agent: &str, slug: &str) -> Result<()> {
        let valid = (1..=32).contains(&slug.len())
            && slug.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !slug.starts_with('-');
        ensure!(valid, "目录名只能用小写字母、数字和连字符，最长 32 位");
        if self.list(registry).iter().any(|s| s.agent == agent && s.id == slug) {
            bail!("目录名 {slug} 已经用过，请换一个");
        }
        Ok(())
    }

    pub fn launch(&self, registry: &AgentRegistry, settings: &Settings, agent: &str, id: &str, action: LaunchAction) -> Result<()> {
        let seat = self.find(registry, agent, id)?;
        launch::open_terminal(&self.env, registry.get(agent)?, &seat, action, settings)
    }
}

fn new_seat(agent: &str, slug: &str, name: &str, home: PathBuf) -> Seat {
    let name = if name.trim().is_empty() { slug } else { name.trim() };
    Seat { agent: agent.into(), id: slug.into(), name: name.into(), home, builtin: false }
}

pub fn can_create(env: &Env, agent: &dyn AgentAdapter) -> bool {
    agent.seats().isolated_root(env).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infra::fs_tx::ChangeService;

    #[test]
    fn 新建_claude_席位_继承安全_hook_直连_skill_不碰默认目录() {
        let d = tempfile::tempdir().unwrap();
        let home = std::fs::canonicalize(d.path()).unwrap();
        let env = Env { app_data: home.join("data"), home: home.clone() };
        let base = r#"{"hooks":{"PreToolUse":[{"hooks":[{"type":"command","command":"\"$HOME/h/block-db-writes.sh\""}]}]},"env":{"HTTPS_PROXY":"http://127.0.0.1:7890"}}"#;
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        std::fs::write(home.join(".claude/settings.json"), base).unwrap();
        std::fs::create_dir_all(home.join(".agents/skills/demo")).unwrap();
        std::fs::write(home.join(".agents/skills/demo/SKILL.md"), "x").unwrap();
        let registry = AgentRegistry::builtin();
        let svc = SeatService::new(env.clone());
        let plan = svc.plan_create(&registry, "claude", "team-b", "B 账号").unwrap();
        assert!(!home.join(".claude-seats").exists(), "预览阶段不落盘");
        ChangeService::new(env).execute(&plan).unwrap();
        let dir = home.join(".claude-seats/team-b");
        assert_eq!(std::fs::read_to_string(dir.join("settings.json")).unwrap(), base);
        assert_eq!(std::fs::read_link(dir.join("skills/demo")).unwrap(), home.join(".agents/skills/demo"));
        assert_eq!(std::fs::read_to_string(home.join(".claude/settings.json")).unwrap(), base);
        let seat = svc.find(&registry, "claude", "team-b").unwrap();
        assert_eq!(seat.home, dir);
        assert!(svc.plan_create(&registry, "claude", "team-b", "").is_err());
        assert!(svc.plan_create(&registry, "claude", "../x", "").is_err());
        assert!(svc.plan_create(&registry, "antigravity", "x", "").is_err());
    }

    #[test]
    fn 席位改名与配置模型和代理_保留其它配置且可撤销() {
        let d = tempfile::tempdir().unwrap();
        let home = std::fs::canonicalize(d.path()).unwrap();
        let env = Env { app_data: home.join("data"), home: home.clone() };
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        std::fs::write(home.join(".claude/settings.json"), "{\n  \"hooks\": {\"keep\": true},\n  \"env\": {\"OTHER\": \"1\"}\n}\n").unwrap();
        std::fs::create_dir_all(home.join(".codex")).unwrap();
        std::fs::write(home.join(".codex/config.toml"), "# 注释\nmodel = \"gpt-6.2-astra\"\n").unwrap();
        let registry = AgentRegistry::builtin();
        let svc = SeatService::new(env.clone());
        let changes = ChangeService::new(env.clone());

        // Rename custom seat; builtin rejected
        changes.execute(&svc.plan_create(&registry, "claude", "work", "工作号").unwrap()).unwrap();
        svc.rename("claude", "work", "备用工作号").unwrap();
        assert_eq!(svc.find(&registry, "claude", "work").unwrap().name, "备用工作号");
        assert!(svc.rename("claude", DEFAULT_SEAT, "不行").is_err());

        // Claude model + proxy update & undo
        let plan = svc.plan_update_config(&registry, "claude", DEFAULT_SEAT, Some("claude-sonnet-5-5"), Some("http://127.0.0.1:7890")).unwrap();
        let done = changes.execute(&plan).unwrap();
        let cfg = svc.read_config(&registry, "claude", DEFAULT_SEAT).unwrap();
        assert_eq!(cfg.model.as_deref(), Some("claude-sonnet-5-5"));
        assert_eq!(cfg.proxy.as_deref(), Some("http://127.0.0.1:7890"));
        assert!(std::fs::read_to_string(home.join(".claude/settings.json")).unwrap().contains("\"keep\": true"));
        changes.execute(&changes.plan_restore(&done.backup_id).unwrap()).unwrap();
        assert_eq!(svc.read_config(&registry, "claude", DEFAULT_SEAT).unwrap().model, None);

        // Codex model update preserves comments
        let plan = svc.plan_update_config(&registry, "codex", DEFAULT_SEAT, Some("gpt-6.3-astra"), None).unwrap();
        changes.execute(&plan).unwrap();
        let toml = std::fs::read_to_string(home.join(".codex/config.toml")).unwrap();
        assert!(toml.contains("# 注释") && toml.contains("model = \"gpt-6.3-astra\""));
    }
}
