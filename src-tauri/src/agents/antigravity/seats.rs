use serde_json::Value;

use super::Antigravity;
use crate::core::*;
use crate::infra::env::Env;
use crate::infra::fs_tx::TxBuilder;
use crate::infra::json_doc;

impl SeatProvider for Antigravity {
    fn default_seat(&self, env: &Env) -> Seat {
        Seat { agent: "antigravity".into(), id: DEFAULT_SEAT.into(), name: "默认账号".into(), home: env.home.join(".gemini"), builtin: true }
    }

    fn launch_env(&self, _env: &Env, _seat: &Seat) -> Vec<(String, String)> {
        vec![]
    }

    fn login_args(&self) -> &'static [&'static str] {
        &["login"]
    }

    fn profile(&self, _env: &Env, seat: &Seat) -> SeatProfile {
        let cli = seat.home.join("antigravity-cli");
        let settings: Value = std::fs::read(cli.join("settings.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let trusted = settings.get("trustedWorkspaces").and_then(Value::as_array).map_or(0, Vec::len);
        let conversations = std::fs::read_dir(cli.join("brain")).map_or(0, Iterator::count);
        SeatProfile {
            installed: cli.is_dir(),
            logged_in: Some(logged_in(seat)),
            model: settings.get("model").and_then(Value::as_str).map(Into::into),
            facts: vec![("会话数".into(), conversations.to_string()), ("信任的项目".into(), trusted.to_string())],
            ..Default::default()
        }
    }

    fn read_config(&self, _env: &Env, seat: &Seat) -> SeatConfig {
        let cli = seat.home.join("antigravity-cli");
        let settings: Value = std::fs::read(cli.join("settings.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        SeatConfig {
            model: settings.get("model").and_then(Value::as_str).map(Into::into),
            proxy: None,
            supports_proxy: false,
            model_presets: vec!["Gemini 4 Neon (High)".into(), "Gemini 4 Carbon".into(), "Gemini 4 Hydrogen".into()],
        }
    }

    fn plan_update_config(&self, _env: &Env, seat: &Seat, model: Option<&str>, _proxy: Option<&str>, tx: &mut TxBuilder) -> anyhow::Result<()> {
        let Some(m) = model else { return Ok(()) };
        let m = m.trim().to_string();
        let path = seat.home.join("antigravity-cli/settings.json");
        tx.edit(&path, |text| {
            let base = if text.trim().is_empty() { "{}\n" } else { text };
            json_doc::patch(base, |obj| {
                if m.is_empty() {
                    obj.remove("model");
                } else {
                    obj.insert("model".into(), m.into());
                }
                Ok(())
            })
        })
    }
}

/// 只看凭证文件在不在，不读内容
pub fn logged_in(seat: &Seat) -> bool {
    seat.home.join("antigravity-cli/antigravity-oauth-token").is_file()
}

pub fn health(env: &Env, seat: &Seat) -> Vec<HealthIssue> {
    let conflicted = excluded_but_linked(env, seat);
    if conflicted.is_empty() {
        return vec![];
    }
    vec![HealthIssue {
        level: "warn",
        title: format!("Antigravity 有 {} 个技能可能关不掉", conflicted.len()),
        detail: format!("这些技能已设为关闭，但可能仍会被加载：{}", conflicted.join("、")),
        fix: Some("agy-excluded-links"),
    }]
}

pub fn excluded_but_linked(env: &Env, seat: &Seat) -> Vec<String> {
    let states = Antigravity.states(env, seat).unwrap_or_default();
    states.into_iter().filter(|(_, s)| s.note.is_some()).map(|(n, _)| n).collect()
}
