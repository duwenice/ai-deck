use anyhow::{Context, Result};

use super::AgentAdapter;
use crate::agents::{antigravity::Antigravity, claude::Claude, codex::Codex};

pub struct AgentRegistry {
    adapters: Vec<Box<dyn AgentAdapter>>,
}

impl AgentRegistry {
    pub fn builtin() -> Self {
        Self { adapters: vec![Box::new(Claude), Box::new(Codex), Box::new(Antigravity)] }
    }

    pub fn iter(&self) -> impl Iterator<Item = &dyn AgentAdapter> {
        self.adapters.iter().map(|a| a.as_ref())
    }

    pub fn get(&self, id: &str) -> Result<&dyn AgentAdapter> {
        self.iter().find(|a| a.info().id == id).with_context(|| format!("未注册的 Agent：{id}"))
    }
}
