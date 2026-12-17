mod conversations;
mod mcp;
mod quota;
mod seats;
mod skills;
mod usage;

pub use seats::excluded_but_linked;

use super::hooks;
use crate::core::*;
use crate::infra::env::Env;

pub struct Antigravity;

impl AgentAdapter for Antigravity {
    fn info(&self) -> AgentInfo {
        AgentInfo { id: "antigravity", name: "Antigravity", short: "Agy", color: "#4285F4", binary: "agy" }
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
    fn quota_fetcher(&self) -> Option<&dyn QuotaFetcher> {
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
    fn hook_commands(&self, _env: &Env, seat: &Seat) -> Vec<String> {
        hooks::commands_of_file(&seat.home.join("config/hooks.json"))
    }
    fn health(&self, env: &Env, seat: &Seat) -> Vec<HealthIssue> {
        seats::health(env, seat)
    }
}

impl InstructionProvider for Antigravity {
    fn instruction_file(&self, _env: &Env, seat: &Seat) -> std::path::PathBuf {
        seat.home.join("config/GEMINI.md")
    }
}
