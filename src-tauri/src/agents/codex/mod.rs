mod mcp;
mod quota;
mod seats;
mod skills;
mod usage;

pub use seats::plan_remove_magpie_provider;

use super::hooks;
use crate::core::*;
use crate::infra::env::Env;

pub struct Codex;

impl AgentAdapter for Codex {
    fn info(&self) -> AgentInfo {
        AgentInfo { id: "codex", name: "Codex", short: "Codex", color: "#10A37F", binary: "codex" }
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
        seats::proxies(seat)
    }
    fn hook_commands(&self, _env: &Env, seat: &Seat) -> Vec<String> {
        hooks::commands_of_file(&seat.home.join("hooks.json"))
    }
    fn health(&self, env: &Env, seat: &Seat) -> Vec<HealthIssue> {
        seats::health(env, seat)
    }
}

impl InstructionProvider for Codex {
    fn instruction_file(&self, _env: &Env, seat: &Seat) -> std::path::PathBuf {
        seat.home.join("AGENTS.md")
    }
}

fn config_file(seat: &Seat) -> std::path::PathBuf {
    seat.home.join("config.toml")
}
