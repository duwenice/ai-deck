use std::collections::BTreeSet;
use std::path::PathBuf;

use anyhow::{bail, ensure, Result};
use serde_json::Value;

use super::{read_state, Claude, ID};
use crate::agents::{hooks, links};
use crate::core::*;
use crate::infra::env::Env;
use crate::infra::fs_tx::TxBuilder;
use crate::infra::json_doc;

impl SeatProvider for Claude {
    fn default_seat(&self, env: &Env) -> Seat {
        Seat { agent: ID.into(), id: DEFAULT_SEAT.into(), name: "默认账号".into(), home: env.home.join(".claude"), builtin: true }
    }

    fn isolated_root(&self, env: &Env) -> Option<PathBuf> {
        Some(env.home.join(".claude-seats"))
    }

    fn launch_env(&self, _env: &Env, seat: &Seat) -> Vec<(String, String)> {
        if seat.builtin {
            return vec![];
        }
        vec![("CLAUDE_CONFIG_DIR".into(), seat.home.display().to_string())]
    }

    fn login_args(&self) -> &'static [&'static str] {
        &["auth", "login"]
    }

    fn profile(&self, env: &Env, seat: &Seat) -> SeatProfile {
        let state = read_state(env, seat).unwrap_or_default();
        let settings = settings_of(seat);
        let account = state.get("oauthAccount").filter(|a| a.is_object());
        let field = |key: &str| account.and_then(|a| a.get(key)).and_then(Value::as_str).map(String::from);
        let plan = match (field("organizationType"), field("seatTier")) {
            (Some(kind), Some(tier)) => Some(format!("{} · {tier}", plan_label(&kind))),
            (Some(kind), None) => Some(plan_label(&kind)),
            _ => None,
        };
        let hooks = hook_commands(&settings);
        let guards = hooks.iter().filter(|h| h.contains("/block-")).count();
        let mut facts = vec![("安全规则".into(), format!("{guards} 条拦截，共 {} 条 hook", hooks.len()))];
        if let Some(proxy) = settings.pointer("/env/HTTPS_PROXY").and_then(Value::as_str) {
            facts.push(("代理".into(), crate::infra::mask::text(proxy)));
        }
        SeatProfile {
            installed: seat.home.is_dir(),
            logged_in: Some(account.is_some()),
            email: field("emailAddress"),
            organization: field("organizationName"),
            plan,
            model: settings.get("model").and_then(Value::as_str).map(Into::into),
            account_id: field("accountUuid"),
            facts,
            warnings: missing_hooks(env, seat),
        }
    }

    fn read_config(&self, _env: &Env, seat: &Seat) -> SeatConfig {
        let settings = settings_of(seat);
        SeatConfig {
            model: settings.get("model").and_then(Value::as_str).map(Into::into),
            proxy: settings
                .pointer("/env/HTTPS_PROXY")
                .or_else(|| settings.pointer("/env/https_proxy"))
                .and_then(Value::as_str)
                .map(Into::into),
            supports_proxy: true,
            model_presets: vec!["opus".into(), "sonnet".into(), "haiku".into()],
        }
    }

    fn plan_update_config(&self, _env: &Env, seat: &Seat, model: Option<&str>, proxy: Option<&str>, tx: &mut TxBuilder) -> Result<()> {
        let path = seat.home.join("settings.json");
        tx.edit(&path, |text| {
            let base = if text.trim().is_empty() { "{}\n" } else { text };
            json_doc::patch(base, |settings| {
                if let Some(m) = model {
                    let m = m.trim();
                    if m.is_empty() {
                        settings.remove("model");
                    } else {
                        settings.insert("model".into(), m.into());
                    }
                }
                if let Some(p) = proxy {
                    let p = p.trim();
                    if p.is_empty() {
                        if let Some(env_obj) = settings.get_mut("env").and_then(Value::as_object_mut) {
                            for k in ["HTTPS_PROXY", "HTTP_PROXY", "https_proxy", "http_proxy"] {
                                env_obj.remove(k);
                            }
                        }
                    } else {
                        let env_obj = json_doc::object_entry(settings, "env")?;
                        env_obj.insert("HTTPS_PROXY".into(), p.into());
                        env_obj.insert("HTTP_PROXY".into(), p.into());
                    }
                }
                Ok(())
            })
        })
    }

    fn plan_create(&self, env: &Env, seat: &Seat, tx: &mut TxBuilder) -> Result<()> {
        let base = self.default_seat(env);
        let Some(template) = tx.read(&base.home.join("settings.json"))? else {
            bail!("默认账号还没有 settings.json，请先用 Claude 打开一次会话");
        };
        json_doc::parse(&template)?;
        tx.mkdir(&seat.home);
        let target = seat.home.join("settings.json");
        ensure!(tx.read(&target)?.is_none(), "{} 已存在，请改用“导入已有目录”", env.tilde(&target));
        tx.write(&target, template)?;
        for name in links::skill_names(&env.skill_truth()) {
            links::ensure_direct(env, &seat.home.join("skills"), &name, tx)?;
        }
        tx.describe("新建一个独立的 Claude 账号，沿用默认账号的设置、安全规则和技能。创建后点「登录」即可使用。");
        Ok(())
    }
}

fn plan_label(kind: &str) -> String {
    match kind {
        "claude_team" => "Team".into(),
        "claude_enterprise" => "Enterprise".into(),
        "claude_max" => "Max".into(),
        "claude_pro" => "Pro".into(),
        other => other.into(),
    }
}

pub fn settings_of(seat: &Seat) -> Value {
    let bytes = std::fs::read(seat.home.join("settings.json")).unwrap_or_default();
    serde_json::from_slice(&bytes).unwrap_or_default()
}

pub fn hook_commands(settings: &Value) -> BTreeSet<String> {
    settings.get("hooks").map(hooks::commands_in).unwrap_or_default()
}

fn short(command: &str) -> String {
    let name = command.split('"').find(|s| s.contains('/')).unwrap_or(command);
    name.rsplit('/').next().unwrap_or(name).chars().take(40).collect()
}

/// 账号卡片上的提醒
fn missing_hooks(env: &Env, seat: &Seat) -> Vec<String> {
    let gone = hook_commands(&settings_of(seat))
        .into_iter()
        .filter(|c| hooks::script_of(env, c).is_some_and(|s| !s.path.exists()))
        .map(|c| format!("安全规则脚本不存在：{}", short(&c)));
    gone.chain(fewer_hooks(env, seat)).collect()
}

fn fewer_hooks(env: &Env, seat: &Seat) -> Option<String> {
    if seat.builtin {
        return None;
    }
    let own = hook_commands(&settings_of(seat));
    let base = hook_commands(&settings_of(&Claude.default_seat(env)));
    let lost: Vec<_> = base.difference(&own).map(|c| short(c)).collect();
    (!lost.is_empty()).then(|| format!("比默认账号少 {} 条安全规则：{}", lost.len(), lost.join("、")))
}

/// 脚本在不在由环境检查统一看，这里只管和默认账号的差别
pub fn health(env: &Env, seat: &Seat) -> Vec<HealthIssue> {
    let issue = |detail| HealthIssue { level: "warn", title: format!("{} 的安全规则不完整", seat.name), detail, fix: None };
    fewer_hooks(env, seat).map(issue).into_iter().collect()
}
