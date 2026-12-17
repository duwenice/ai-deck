//! 记忆：共享记忆目录 + 各 Agent 的指令文件。读写都只认文件名或编号，改动一律走 `ChangeService`。
mod document;
pub mod index;
mod instructions;
mod shared;

pub use document::{plan_save as plan_document_save, read as read_document, Conflict, Document, SavePlan};
pub use instructions::{InstructionFile, Instructions};
pub use shared::{IndexState, MemoryOverview, NewMemory, SearchHit, SharedMemory};

use std::path::PathBuf;

use crate::core::registry::AgentRegistry;
use crate::infra::env::Env;

const DEFAULT_DIR: &str = ".agents/memory";

/// 以 Agent 自己配置的目录为准
pub fn shared_dir(env: &Env, registry: &AgentRegistry) -> PathBuf {
    registry.iter().find_map(|a| a.instructions()?.memory_dir(env)).unwrap_or_else(|| env.home.join(DEFAULT_DIR))
}
