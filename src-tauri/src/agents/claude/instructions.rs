use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{seats::settings_of, Claude};
use crate::core::*;
use crate::infra::env::Env;

/// 工作目录记在日志最前面几行，不必读完整个文件
const HEAD_BYTES: u64 = 256 * 1024;

impl InstructionProvider for Claude {
    fn instruction_file(&self, _env: &Env, seat: &Seat) -> PathBuf {
        seat.home.join("CLAUDE.md")
    }

    fn workspace_file_name(&self) -> Option<&'static str> {
        Some("CLAUDE.md")
    }

    /// 目录名把 `/` 和 `-` 混在一起，还原不出真实路径，所以从会话日志里取
    fn active_workspaces(&self, _env: &Env, seat: &Seat) -> Vec<PathBuf> {
        let Ok(rd) = std::fs::read_dir(seat.home.join("projects")) else { return vec![] };
        rd.flatten().filter_map(|e| workspace_of(&e.path())).collect()
    }

    fn memory_dir(&self, env: &Env) -> Option<PathBuf> {
        let settings = settings_of(&self.default_seat(env));
        let dir = settings.get("autoMemoryDirectory").and_then(Value::as_str).filter(|d| !d.trim().is_empty())?;
        Some(env.expand(dir.trim().trim_end_matches('/'))).filter(|p| p.is_absolute())
    }
}

fn workspace_of(project: &Path) -> Option<PathBuf> {
    let log = std::fs::read_dir(project).ok()?.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x == "jsonl"))?;
    let head = BufReader::new(std::fs::File::open(log).ok()?.take(HEAD_BYTES));
    head.lines().map_while(Result::ok).find_map(|line| {
        let record: Value = serde_json::from_str(&line).ok()?;
        record.get("cwd")?.as_str().map(PathBuf::from)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 记忆目录以_claude_设置为准() {
        let d = tempfile::tempdir().unwrap();
        let env = Env { home: d.path().into(), app_data: d.path().join("data") };
        std::fs::create_dir_all(env.home.join(".claude")).unwrap();
        assert_eq!(Claude.memory_dir(&env), None);
        std::fs::write(env.home.join(".claude/settings.json"), r#"{"autoMemoryDirectory":"~/notes/"}"#).unwrap();
        assert_eq!(Claude.memory_dir(&env), Some(env.home.join("notes")));
    }
}
