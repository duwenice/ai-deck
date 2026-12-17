//! 各家 Agent 的适配器。彼此不引用，公共小工具放这里。
pub mod antigravity;
pub mod claude;
pub mod codex;
pub mod hooks;
pub mod links;

use serde_json::{Map, Value};

use crate::core::McpDefinition;

pub fn parse_ts(raw: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(raw).ok().map(|t| t.timestamp_millis())
}

/// 环境变量表里的 HTTP(S) 代理。大小写两种写法是同一件事，合成一个
fn proxy_vars<'a>(vars: impl Iterator<Item = (&'a str, &'a str)>) -> Vec<(String, String)> {
    let known = |name: &str| ["HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY"].into_iter().find(|k| name.eq_ignore_ascii_case(k));
    let found: std::collections::BTreeMap<_, _> = vars.filter(|(_, v)| !v.is_empty()).filter_map(|(k, v)| Some((known(k)?, v))).collect();
    found.into_iter().map(|(k, v)| (k.into(), v.into())).collect()
}

fn string_pairs(v: Option<&Value>) -> Vec<(String, String)> {
    let Some(map) = v.and_then(Value::as_object) else { return vec![] };
    map.iter().map(|(k, v)| (k.clone(), v.as_str().map_or_else(|| v.to_string(), Into::into))).collect()
}

fn json_pairs(items: &[(String, String)]) -> Value {
    Value::Object(items.iter().map(|(k, v)| (k.clone(), v.clone().into())).collect::<Map<_, _>>())
}

/// 三家的字段名大体一致：command/args/env 或 url/headers
fn json_definition(raw: &Value) -> McpDefinition {
    let text = |key: &str| raw.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let url = [text("url"), text("serverUrl")].into_iter().find(|u| !u.is_empty()).unwrap_or_default();
    let args = raw.get("args").and_then(Value::as_array);
    McpDefinition {
        transport: if url.is_empty() { "stdio".into() } else { "http".into() },
        command: text("command"),
        args: args.into_iter().flatten().filter_map(|a| a.as_str().map(Into::into)).collect(),
        env: string_pairs(raw.get("env")),
        headers: string_pairs(raw.get("headers").or_else(|| raw.get("http_headers"))),
        url,
    }
}

/// Codex 和 Antigravity 官方只支持 Streamable HTTP；SSE 服务用 mcp-remote 转成 stdio。
fn bridge_sse(def: &McpDefinition) -> McpDefinition {
    let mut args = vec!["-y".into(), "mcp-remote".into(), def.url.clone(), "--transport".into(), "sse-only".into()];
    for (k, v) in &def.headers {
        args.extend(["--header".into(), format!("{k}:{v}")]);
    }
    McpDefinition { transport: "stdio".into(), command: "npx".into(), args, env: def.env.clone(), ..Default::default() }
}

const BRIDGE_NOTE: &str = "不直接支持 SSE，已自动通过 mcp-remote 转接";
