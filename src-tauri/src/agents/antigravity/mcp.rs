use std::path::PathBuf;

use anyhow::{Context, Result};
use serde_json::{json, Value};

use super::Antigravity;
use crate::agents::{bridge_sse, json_definition, json_pairs, BRIDGE_NOTE};
use crate::core::*;
use crate::infra::env::Env;
use crate::infra::fs_tx::TxBuilder;
use crate::infra::json_doc;

impl McpAdapter for Antigravity {
    fn transports(&self) -> &'static [&'static str] {
        &["stdio", "http"]
    }

    fn list(&self, _env: &Env, seat: &Seat) -> Result<Vec<McpEntry>> {
        let config = json_doc::parse(&std::fs::read_to_string(config_file(seat)).unwrap_or_default())?;
        let servers = config.get("mcpServers").and_then(Value::as_object).cloned().unwrap_or_default();
        Ok(servers
            .into_iter()
            .map(|(name, mut raw)| {
                let disabled = raw.as_object_mut().and_then(|m| m.shift_remove("disabled"));
                McpEntry { name, enabled: disabled != Some(Value::Bool(true)), def: json_definition(&raw), raw }
            })
            .collect())
    }

    fn to_native(&self, def: &McpDefinition) -> NativeMcp {
        match def.transport.as_str() {
            "sse" => NativeMcp { note: Some(BRIDGE_NOTE.into()), ..self.to_native(&bridge_sse(def)) },
            "stdio" => {
                let mut raw = json!({"command": def.command, "args": def.args});
                if !def.env.is_empty() {
                    raw["env"] = json_pairs(&def.env);
                }
                NativeMcp { raw, note: None }
            }
            _ => {
                let mut raw = json!({"url": def.url});
                if !def.headers.is_empty() {
                    raw["headers"] = json_pairs(&def.headers);
                }
                let note = (!def.headers.is_empty()).then(|| "Antigravity 官方没有说明请求头怎么写，开启后请确认能连上".into());
                NativeMcp { raw, note }
            }
        }
    }

    fn upsert(&self, _env: &Env, seat: &Seat, name: &str, raw: &Value, tx: &mut TxBuilder) -> Result<()> {
        tx.edit(&config_file(seat), |text| {
            json_doc::patch(text, |doc| {
                json_doc::object_entry(doc, "mcpServers")?.insert(name.into(), raw.clone());
                Ok(())
            })
        })
    }

    /// 停用写 `"disabled": true`，与 `agy mcp disable` 的结果一致（已实测）
    fn set_enabled(&self, env: &Env, seat: &Seat, name: &str, enabled: bool, fallback: Option<&Value>, tx: &mut TxBuilder) -> Result<()> {
        if !self.list(env, seat)?.iter().any(|e| e.name == name) {
            return if enabled { self.upsert(env, seat, name, fallback.context("没有找到这个 MCP 的配置")?, tx) } else { Ok(()) };
        }
        tx.edit(&config_file(seat), |text| {
            json_doc::patch(text, |doc| {
                let server = json_doc::object_entry(json_doc::object_entry(doc, "mcpServers")?, name)?;
                if enabled {
                    server.shift_remove("disabled");
                } else {
                    server.insert("disabled".into(), true.into());
                }
                Ok(())
            })
        })
    }

    fn remove(&self, _env: &Env, seat: &Seat, name: &str, tx: &mut TxBuilder) -> Result<()> {
        if tx.read(&config_file(seat))?.is_none() {
            return Ok(());
        }
        tx.edit(&config_file(seat), |text| {
            json_doc::patch(text, |doc| {
                json_doc::object_entry(doc, "mcpServers")?.shift_remove(name);
                Ok(())
            })
        })
    }
}

fn config_file(seat: &Seat) -> PathBuf {
    seat.home.join("config/mcp_config.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 停用再启用_未知字段和原文都保留() {
        let d = tempfile::tempdir().unwrap();
        let env = Env { home: std::fs::canonicalize(d.path()).unwrap(), app_data: d.path().join("data") };
        let seat = Antigravity.default_seat(&env);
        let src = "{\n  \"keep\": 1,\n  \"mcpServers\": {\n    \"a\": {\n      \"command\": \"x\",\n      \"futureField\": 2\n    }\n  }\n}\n";
        std::fs::create_dir_all(seat.home.join("config")).unwrap();
        std::fs::write(config_file(&seat), src).unwrap();
        let mut tx = TxBuilder::new(&env, "t");
        Antigravity.set_enabled(&env, &seat, "a", false, None, &mut tx).unwrap();
        let off: Value = serde_json::from_str(&tx.read(&config_file(&seat)).unwrap().unwrap()).unwrap();
        assert_eq!(off, json!({"keep": 1, "mcpServers": {"a": {"command": "x", "futureField": 2, "disabled": true}}}));
        Antigravity.set_enabled(&env, &seat, "a", true, None, &mut tx).unwrap();
        assert_eq!(tx.read(&config_file(&seat)).unwrap().unwrap(), src);
    }
}
