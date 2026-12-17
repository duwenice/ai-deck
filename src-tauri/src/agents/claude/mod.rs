mod instructions;
mod mcp;
mod quota;
mod seats;
mod skills;
pub mod statusline;
mod usage;

use std::path::PathBuf;

use super::proxy_vars;
use crate::core::*;
use crate::infra::env::Env;

pub struct Claude;

pub const ID: &str = "claude";

impl AgentAdapter for Claude {
    fn info(&self) -> AgentInfo {
        AgentInfo { id: ID, name: "Claude Code", short: "Claude", color: "#D97757", binary: "claude" }
    }
    fn seats(&self) -> &dyn SeatProvider {
        self
    }
    fn usage(&self) -> Option<&dyn UsageCollector> {
        Some(self)
    }
    fn quota(&self) -> Option<&dyn QuotaReader> {
        Some(self)
    }
    fn instructions(&self) -> Option<&dyn InstructionProvider> {
        Some(self)
    }
    fn skills(&self) -> Option<&dyn SkillAdapter> {
        Some(self)
    }
    fn mcp(&self) -> Option<&dyn McpAdapter> {
        Some(self)
    }
    fn proxies(&self, _env: &Env, seat: &Seat) -> Vec<(String, String)> {
        let settings = seats::settings_of(seat);
        let vars = settings.get("env").and_then(serde_json::Value::as_object);
        proxy_vars(vars.into_iter().flatten().filter_map(|(k, v)| Some((k.as_str(), v.as_str()?))))
    }
    fn hook_commands(&self, _env: &Env, seat: &Seat) -> Vec<String> {
        seats::hook_commands(&seats::settings_of(seat)).into_iter().collect()
    }
    fn health(&self, env: &Env, seat: &Seat) -> Vec<HealthIssue> {
        seats::health(env, seat)
    }
}

/// 默认席位的 `.claude.json` 在家目录根上；设了 CLAUDE_CONFIG_DIR 后跟着席位目录走（2.1.348 实测）。
fn state_file(env: &Env, seat: &Seat) -> PathBuf {
    if seat.builtin {
        env.home.join(".claude.json")
    } else {
        seat.home.join(".claude.json")
    }
}

fn read_state(env: &Env, seat: &Seat) -> Option<serde_json::Value> {
    serde_json::from_slice(&std::fs::read(state_file(env, seat)).ok()?).ok()
}
