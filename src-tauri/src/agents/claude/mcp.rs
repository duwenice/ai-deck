use anyhow::{Context, Result};
use serde_json::{json, Value};

use super::{read_state, Claude};
use crate::agents::{json_definition, json_pairs};
use crate::core::*;
use crate::infra::env::Env;
use crate::infra::fs_tx::TxBuilder;
use crate::infra::shell::{find_binary, RunSpec};

/// 运行中的会话会持续改写 `.claude.json`，所以写入一律走官方 CLI，不直接改文件。
impl McpAdapter for Claude {
    fn transports(&self) -> &'static [&'static str] {
        &["stdio", "http", "sse"]
    }

    fn list(&self, env: &Env, seat: &Seat) -> Result<Vec<McpEntry>> {
        let state = read_state(env, seat).unwrap_or_default();
        let servers = state.get("mcpServers").and_then(Value::as_object).cloned().unwrap_or_default();
        Ok(servers.into_iter().map(|(name, raw)| McpEntry { name, enabled: true, def: to_definition(&raw), raw }).collect())
    }

    fn to_native(&self, def: &McpDefinition) -> NativeMcp {
        let raw = if def.transport == "stdio" {
            json!({"type": "stdio", "command": def.command, "args": def.args, "env": json_pairs(&def.env)})
        } else {
            let mut v = json!({"type": def.transport, "url": def.url});
            if !def.headers.is_empty() {
                v["headers"] = json_pairs(&def.headers);
            }
            v
        };
        NativeMcp { raw, note: None }
    }

    fn upsert(&self, env: &Env, seat: &Seat, name: &str, raw: &Value, tx: &mut TxBuilder) -> Result<()> {
        self.remove(env, seat, name, tx)?;
        let add = self.command(env, seat, &["add-json", "-s", "user", name, "-"], Some(raw))?;
        let undo = self.command(env, seat, &["remove", "-s", "user", name], None)?;
        tx.run(add, Some(undo), format!("用官方命令把 {name} 加到「{}」的用户级配置", seat.name));
        tx.warn("Claude 新开会话后生效");
        Ok(())
    }

    /// Claude 没有全局停用开关，停用等于移除；定义留在应用自己的 MCP 列表里，可随时再开
    fn set_enabled(&self, env: &Env, seat: &Seat, name: &str, enabled: bool, fallback: Option<&Value>, tx: &mut TxBuilder) -> Result<()> {
        if enabled {
            self.upsert(env, seat, name, fallback.context("没有找到这个 MCP 的配置")?, tx)
        } else {
            tx.warn("Claude 新开会话后生效");
            self.remove(env, seat, name, tx)
        }
    }

    fn remove(&self, env: &Env, seat: &Seat, name: &str, tx: &mut TxBuilder) -> Result<()> {
        let Some(old) = self.list(env, seat)?.into_iter().find(|e| e.name == name) else { return Ok(()) };
        let cmd = self.command(env, seat, &["remove", "-s", "user", name], None)?;
        let undo = self.command(env, seat, &["add-json", "-s", "user", name, "-"], Some(&old.raw))?;
        tx.run(cmd, Some(undo), format!("用官方命令从「{}」的用户级配置移除 {name}", seat.name));
        Ok(())
    }
}

impl Claude {
    /// 定义可能带密钥，经 stdin 传，不进进程列表
    fn command(&self, env: &Env, seat: &Seat, args: &[&str], stdin: Option<&Value>) -> Result<RunSpec> {
        Ok(RunSpec {
            program: find_binary(&env.home, "claude").context("没有找到 claude 命令")?,
            args: std::iter::once("mcp").chain(args.iter().copied()).map(String::from).collect(),
            env: self.launch_env(env, seat),
            stdin: stdin.map(Value::to_string),
        })
    }
}

fn to_definition(raw: &Value) -> McpDefinition {
    let mut def = json_definition(raw);
    if let Some(kind) = raw.get("type").and_then(Value::as_str) {
        def.transport = kind.into();
    }
    def
}
