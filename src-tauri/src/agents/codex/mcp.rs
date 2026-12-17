use anyhow::{Context, Result};
use serde_json::{json, Map, Value};
use toml_edit::{value, Array, DocumentMut, InlineTable, Item, Table, Value as TomlValue};

use super::{config_file, Codex};
use crate::agents::{bridge_sse, json_definition, json_pairs, BRIDGE_NOTE};
use crate::core::*;
use crate::infra::env::Env;
use crate::infra::fs_tx::TxBuilder;

impl McpAdapter for Codex {
    fn transports(&self) -> &'static [&'static str] {
        &["stdio", "http"]
    }

    fn list(&self, _env: &Env, seat: &Seat) -> Result<Vec<McpEntry>> {
        let text = std::fs::read_to_string(config_file(seat)).unwrap_or_default();
        let doc: DocumentMut = text.parse().context("config.toml 不是合法的 TOML")?;
        let Some(servers) = doc.get("mcp_servers").and_then(Item::as_table_like) else { return Ok(vec![]) };
        Ok(servers
            .iter()
            .map(|(name, item)| {
                let mut raw = item_to_json(item);
                let enabled = raw.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                if let Some(map) = raw.as_object_mut() {
                    map.remove("enabled");
                }
                McpEntry { name: name.into(), enabled, def: json_definition(&raw), raw }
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
                    raw["http_headers"] = json_pairs(&def.headers);
                }
                NativeMcp { raw, note: None }
            }
        }
    }

    fn upsert(&self, _env: &Env, seat: &Seat, name: &str, raw: &Value, tx: &mut TxBuilder) -> Result<()> {
        tx.edit(&config_file(seat), |text| patch_servers(text, |servers| put(servers, name, raw)))
    }

    fn set_enabled(&self, env: &Env, seat: &Seat, name: &str, enabled: bool, fallback: Option<&Value>, tx: &mut TxBuilder) -> Result<()> {
        if !self.list(env, seat)?.iter().any(|e| e.name == name) {
            return if enabled { self.upsert(env, seat, name, fallback.context("没有找到这个 MCP 的配置")?, tx) } else { Ok(()) };
        }
        tx.edit(&config_file(seat), |text| {
            patch_servers(text, |servers| {
                let server = servers.get_mut(name).and_then(Item::as_table_like_mut).context("找不到这个 MCP")?;
                if enabled {
                    server.remove("enabled");
                } else {
                    server.insert("enabled", value(false));
                }
                Ok(())
            })
        })
    }

    fn remove(&self, _env: &Env, seat: &Seat, name: &str, tx: &mut TxBuilder) -> Result<()> {
        tx.edit(&config_file(seat), |text| {
            patch_servers(text, |servers| {
                servers.remove(name);
                Ok(())
            })
        })
    }
}

fn patch_servers(text: &str, edit: impl FnOnce(&mut Table) -> Result<()>) -> Result<String> {
    let mut doc: DocumentMut = text.parse().context("不是合法的 TOML，已停止修改")?;
    let servers = doc.entry("mcp_servers").or_insert_with(|| {
        let mut t = Table::new();
        t.set_implicit(true);
        Item::Table(t)
    });
    edit(servers.as_table_mut().context("mcp_servers 的写法不支持自动修改，请手动调整")?)?;
    Ok(doc.to_string())
}

/// 已有的段只换掉值，保留位置和注释；新段追加在末尾。
fn put(servers: &mut Table, name: &str, raw: &Value) -> Result<()> {
    let wanted = raw.as_object().context("MCP 定义必须是对象")?;
    let server = servers.entry(name).or_insert_with(|| Item::Table(Table::new()));
    let server = server.as_table_like_mut().context("这个 MCP 的写法不支持自动修改")?;
    let stale: Vec<String> = server.iter().map(|(k, _)| k.to_string()).filter(|k| k != "enabled" && !wanted.contains_key(k)).collect();
    for key in stale {
        server.remove(&key);
    }
    for (key, v) in wanted {
        if server.get(key).map(item_to_json).as_ref() == Some(v) {
            continue;
        }
        if let Some(v) = json_to_toml(v) {
            server.insert(key, Item::Value(v));
        }
    }
    Ok(())
}

fn json_to_toml(v: &Value) -> Option<TomlValue> {
    Some(match v {
        Value::Null => return None,
        Value::Bool(b) => (*b).into(),
        Value::Number(n) => match n.as_i64() {
            Some(i) => i.into(),
            None => n.as_f64()?.into(),
        },
        Value::String(s) => s.as_str().into(),
        Value::Array(items) => items.iter().filter_map(json_to_toml).collect::<Array>().into(),
        Value::Object(map) => {
            map.iter().filter_map(|(k, v)| Some((k.as_str(), json_to_toml(v)?))).collect::<InlineTable>().into()
        }
    })
}

fn item_to_json(item: &Item) -> Value {
    if let Some(v) = item.as_value() {
        return value_to_json(v);
    }
    if let Some(list) = item.as_array_of_tables() {
        return list.iter().map(|t| table_to_json(t.iter())).collect();
    }
    item.as_table_like().map_or(Value::Null, |t| table_to_json(t.iter()))
}

fn table_to_json<'a>(items: impl Iterator<Item = (&'a str, &'a Item)>) -> Value {
    Value::Object(items.map(|(k, v)| (k.to_string(), item_to_json(v))).collect::<Map<_, _>>())
}

fn value_to_json(v: &TomlValue) -> Value {
    match v {
        TomlValue::String(s) => s.value().as_str().into(),
        TomlValue::Integer(i) => (*i.value()).into(),
        TomlValue::Float(f) => (*f.value()).into(),
        TomlValue::Boolean(b) => (*b.value()).into(),
        TomlValue::Datetime(d) => d.value().to_string().into(),
        TomlValue::Array(a) => a.iter().map(value_to_json).collect(),
        TomlValue::InlineTable(t) => Value::Object(t.iter().map(|(k, v)| (k.to_string(), value_to_json(v))).collect()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "# 顶部注释\nmodel = \"gpt\"\n\n[model_providers.magpie]\nname = \"magpie\" # 保留\n\n[mcp_servers]\n\n[mcp_servers.idea]\nurl = \"http://127.0.0.1/sse\"\n\n[unknown_future]\nx = [1, 2]\n";

    #[test]
    fn 新增和删除_mcp_保留注释与未知段() {
        let raw = json!({"command": "node", "args": ["a b"], "env": {"K": "1"}});
        let added = patch_servers(SRC, |s| put(s, "pg", &raw)).unwrap();
        for keep in ["# 顶部注释", "name = \"magpie\" # 保留", "[unknown_future]\nx = [1, 2]", "[mcp_servers.idea]"] {
            assert!(added.contains(keep), "丢了 {keep}");
        }
        let doc: DocumentMut = added.parse().unwrap();
        assert_eq!(item_to_json(&doc["mcp_servers"]["pg"]), raw);
        let removed = patch_servers(&added, |s| { s.remove("pg"); Ok(()) }).unwrap();
        assert_eq!(removed, SRC);
    }

    #[test]
    fn 停用走官方_enabled_开关_独有字段不丢() {
        let d = tempfile::tempdir().unwrap();
        let env = Env { home: d.path().into(), app_data: d.path().join("data") };
        let seat = Codex.default_seat(&env);
        std::fs::create_dir_all(&seat.home).unwrap();
        std::fs::write(config_file(&seat), "[mcp_servers.a]\ncommand = \"x\"\nstartup_timeout_sec = 30\n").unwrap();
        let mut tx = TxBuilder::new(&env, "t");
        Codex.set_enabled(&env, &seat, "a", false, None, &mut tx).unwrap();
        assert_eq!(tx.read(&config_file(&seat)).unwrap().unwrap(), "[mcp_servers.a]\ncommand = \"x\"\nstartup_timeout_sec = 30\nenabled = false\n");
    }

    #[test]
    fn sse_自动转成_mcp_remote() {
        let def = McpDefinition { transport: "sse".into(), url: "http://h/sse".into(), ..Default::default() };
        let native = Codex.to_native(&def);
        assert_eq!(native.raw["command"], "npx");
        assert!(native.note.is_some());
    }
}
