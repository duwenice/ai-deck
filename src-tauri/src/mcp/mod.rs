//! MCP 统一管理。定义沉淀在自己的模板库里，开关时翻译成各家的原生写法。
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Mutex;

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::core::registry::AgentRegistry;
use crate::core::{McpAdapter, McpDefinition, McpEntry, Seat};
use crate::infra::env::Env;
use crate::infra::fs_tx::{atomic_write, Category, ChangePlan, TxBuilder};
use crate::infra::mask;

/// 由统一表单负责的字段；其余字段视为该 Agent 独有，编辑时保留
const MANAGED_KEYS: [&str; 8] = ["type", "command", "args", "env", "url", "serverUrl", "headers", "http_headers"];

#[derive(Serialize, Deserialize, Clone, Default)]
struct Template {
    def: McpDefinition,
    /// 各家的原生写法，键是 agent id
    #[serde(default)]
    variants: BTreeMap<String, Value>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
struct Catalog {
    #[serde(default)]
    servers: BTreeMap<String, Template>,
}

#[derive(Serialize)]
pub struct McpTarget {
    pub agent: String,
    pub seat: String,
    pub seat_name: String,
    pub transports: Vec<&'static str>,
    pub error: Option<String>,
}

#[derive(Serialize)]
pub struct McpRow {
    pub name: String,
    /// 已脱敏；明文要单独请求
    pub def: McpDefinition,
    pub has_secret: bool,
    pub uses_magpie: bool,
    /// `agent/seat` → on / off；没有这个键表示未配置
    pub states: BTreeMap<String, &'static str>,
}

#[derive(Serialize)]
pub struct McpOverview {
    pub catalog_file: String,
    pub targets: Vec<McpTarget>,
    pub servers: Vec<McpRow>,
}

pub struct McpService {
    env: Env,
    catalog: Mutex<()>,
}

impl McpService {
    pub fn new(env: Env) -> Self {
        Self { env, catalog: Mutex::new(()) }
    }

    fn file(&self) -> PathBuf {
        self.env.app_data.join("mcp-catalog.json")
    }

    fn load(&self) -> Result<Catalog> {
        match std::fs::read(self.file()) {
            Ok(bytes) => serde_json::from_slice(&bytes).context("MCP 列表文件损坏"),
            Err(_) => Ok(Catalog::default()),
        }
    }

    fn save(&self, catalog: &Catalog) -> Result<()> {
        atomic_write(&self.file(), &serde_json::to_string_pretty(catalog)?)
    }

    /// 读各家现状并把见到的定义收进模板库。只写自己的数据目录。
    pub fn overview(&self, registry: &AgentRegistry, seats: &[Seat]) -> Result<McpOverview> {
        let _guard = self.catalog.lock().unwrap_or_else(|e| e.into_inner());
        let mut catalog = self.load()?;
        let before = serde_json::to_value(&catalog)?;
        let mut states: BTreeMap<String, BTreeMap<String, &'static str>> = BTreeMap::new();
        let mut targets = vec![];
        let mut defined = BTreeSet::new();
        for seat in seats.iter().filter(|s| s.home.is_dir()) {
            let Some(adapter) = registry.get(&seat.agent).ok().and_then(|a| a.mcp()) else { continue };
            let (entries, error) = match adapter.list(&self.env, seat) {
                Ok(entries) => (entries, None),
                Err(e) => (vec![], Some(format!("{e:#}"))),
            };
            for e in entries {
                let state = if e.enabled { "on" } else { "off" };
                states.entry(e.name.clone()).or_default().insert(format!("{}/{}", seat.agent, seat.id), state);
                absorb(&mut catalog, &mut defined, &seat.agent, e);
            }
            targets.push(McpTarget {
                agent: seat.agent.clone(),
                seat: seat.id.clone(),
                seat_name: seat.name.clone(),
                transports: adapter.transports().to_vec(),
                error,
            });
        }
        if serde_json::to_value(&catalog)? != before {
            self.save(&catalog)?;
        }
        let magpie = self.env.magpie_root().display().to_string();
        let servers = catalog
            .servers
            .into_iter()
            .map(|(name, t)| {
                let masked = mask_definition(&t.def);
                McpRow {
                    has_secret: masked != t.def,
                    uses_magpie: t.variants.values().any(|v| v.to_string().contains(&magpie)),
                    states: states.remove(&name).unwrap_or_default(),
                    def: masked,
                    name,
                }
            })
            .collect();
        Ok(McpOverview { catalog_file: self.env.tilde(&self.file()), targets, servers })
    }

    /// 用户主动点“显示”时才返回明文
    pub fn reveal(&self, name: &str) -> Result<McpDefinition> {
        Ok(self.load()?.servers.get(name).context("没有找到这个 MCP 的配置")?.def.clone())
    }

    pub fn plan_toggle(&self, registry: &AgentRegistry, seat: &Seat, name: &str, enabled: bool) -> Result<ChangePlan> {
        let agent = registry.get(&seat.agent)?;
        let adapter = agent.mcp().context("这个 Agent 不支持 MCP 管理")?;
        let action = if enabled { "启用" } else { "停用" };
        let mut tx = TxBuilder::new(&self.env, format!("{}：{action} MCP {name}", seat.label(agent.info().name)));
        tx.categorize(Category::Mcp);
        let catalog = self.load()?;
        let native = catalog.servers.get(name).map(|t| {
            let translated = adapter.to_native(&t.def);
            let raw = t.variants.get(&seat.agent).cloned().unwrap_or_else(|| translated.raw.clone());
            let note = translated.note.filter(|_| raw == translated.raw);
            (raw, note)
        });
        if let Some((_, Some(note))) = native.as_ref().filter(|_| enabled) {
            tx.warn(note.clone());
        }
        adapter.set_enabled(&self.env, seat, name, enabled, native.as_ref().map(|(raw, _)| raw), &mut tx)?;
        Ok(tx.finish())
    }

    /// 新增或编辑：写进选中的目标；没选目标就只进模板库
    pub fn plan_save(&self, registry: &AgentRegistry, name: &str, def: &McpDefinition, seats: &[Seat]) -> Result<ChangePlan> {
        validate(name, def)?;
        let mut tx = TxBuilder::new(&self.env, format!("保存 MCP {name}"));
        tx.categorize(Category::Mcp);
        tx.describe(format!("把 {name} 写入选中的 {} 个账号，其它配置不变。", seats.len()));
        for seat in seats {
            let adapter = registry.get(&seat.agent)?.mcp().context("这个 Agent 不支持 MCP 管理")?;
            let native = adapter.to_native(def);
            if let Some(note) = native.note {
                tx.warn(format!("{}：{note}", registry.get(&seat.agent)?.info().name));
            }
            let raw = merge_native(self.current(adapter, seat, name)?, native.raw);
            adapter.upsert(&self.env, seat, name, &raw, &mut tx)?;
        }
        Ok(tx.finish())
    }

    pub fn save_template(&self, registry: &AgentRegistry, name: &str, def: &McpDefinition) -> Result<()> {
        validate(name, def)?;
        let _guard = self.catalog.lock().unwrap_or_else(|e| e.into_inner());
        let mut catalog = self.load()?;
        let adapters = registry.iter().filter_map(|a| Some((a.info().id.to_string(), a.mcp()?)));
        let variants = adapters.map(|(id, mcp)| (id, mcp.to_native(def).raw)).collect();
        catalog.servers.insert(name.into(), Template { def: def.clone(), variants });
        self.save(&catalog)
    }

    pub fn plan_remove(&self, registry: &AgentRegistry, seats: &[Seat], name: &str) -> Result<ChangePlan> {
        let mut tx = TxBuilder::new(&self.env, format!("删除 MCP {name}"));
        tx.categorize(Category::Mcp);
        let mut affected = vec![];
        for seat in seats.iter().filter(|s| s.home.is_dir()) {
            let agent = registry.get(&seat.agent)?;
            let Some(adapter) = agent.mcp() else { continue };
            if self.current(adapter, seat, name)?.is_some() {
                adapter.remove(&self.env, seat, name, &mut tx)?;
                affected.push(seat.label(agent.info().name));
            }
        }
        tx.describe(format!(
            "会同时从这些 Agent 里删除 {name}：{}。它仍会留在列表里，方便以后重新开启；再删一次就会彻底移除。",
            affected.join("、")
        ));
        Ok(tx.finish())
    }

    pub fn forget(&self, registry: &AgentRegistry, seats: &[Seat], name: &str) -> Result<()> {
        for seat in seats.iter().filter(|s| s.home.is_dir()) {
            let Some(adapter) = registry.get(&seat.agent)?.mcp() else { continue };
            if self.current(adapter, seat, name)?.is_some() {
                bail!("{} 还在「{}」里使用，请先移除", name, seat.name);
            }
        }
        let _guard = self.catalog.lock().unwrap_or_else(|e| e.into_inner());
        let mut catalog = self.load()?;
        catalog.servers.remove(name);
        self.save(&catalog)
    }

    fn current(&self, adapter: &dyn McpAdapter, seat: &Seat, name: &str) -> Result<Option<Value>> {
        Ok(adapter.list(&self.env, seat)?.into_iter().find(|e| e.name == name).map(|e| e.raw))
    }
}

/// 各家原生写法分别保存；通用定义取注册顺序最靠前、且确实和库里不一样的那一家。
/// 写法没变就不动通用定义，否则 SSE 会被别家的 mcp-remote 转接写法盖掉。
fn absorb(catalog: &mut Catalog, defined: &mut BTreeSet<String>, agent: &str, entry: McpEntry) {
    let first = defined.insert(entry.name.clone());
    let known = catalog.servers.contains_key(&entry.name);
    let template = catalog.servers.entry(entry.name).or_default();
    let unchanged = template.variants.get(agent).is_some_and(|v| managed(v) == managed(&entry.raw));
    if !known || (first && !unchanged) {
        template.def = entry.def;
    }
    template.variants.insert(agent.into(), entry.raw);
}

fn managed(raw: &Value) -> BTreeMap<&str, &Value> {
    let fields = raw.as_object().into_iter().flatten();
    fields.map(|(k, v)| (k.as_str(), v)).filter(|(k, _)| MANAGED_KEYS.contains(k)).collect()
}

fn merge_native(current: Option<Value>, wanted: Value) -> Value {
    let (Some(Value::Object(mut base)), Value::Object(wanted)) = (current, wanted.clone()) else { return wanted };
    base.retain(|k, _| !MANAGED_KEYS.contains(&k.as_str()));
    let mut out = wanted;
    out.extend(base);
    Value::Object(out)
}

fn validate(name: &str, def: &McpDefinition) -> Result<()> {
    let ok = !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    ensure!(ok, "MCP 名称只能用字母、数字、下划线和连字符");
    match def.transport.as_str() {
        "stdio" => ensure!(!def.command.trim().is_empty(), "请填写启动命令"),
        "http" | "sse" => {
            ensure!(def.url.starts_with("http://") || def.url.starts_with("https://"), "地址必须以 http:// 或 https:// 开头")
        }
        other => bail!("不支持的连接方式：{other}"),
    }
    Ok(())
}

fn mask_definition(def: &McpDefinition) -> McpDefinition {
    // env 和请求头里什么都可能放，值一律遮住
    let hide = |items: &[(String, String)]| items.iter().map(|(k, _)| (k.clone(), mask::MASK.to_string())).collect();
    McpDefinition {
        transport: def.transport.clone(),
        command: mask::text(&def.command),
        args: mask_args(&def.args),
        env: hide(&def.env),
        url: mask::text(&def.url),
        headers: hide(&def.headers),
    }
}

/// `--token xxx`、`--header K:V` 这类参数，密钥在下一个参数里
fn mask_args(args: &[String]) -> Vec<String> {
    let sensitive = |flag: &str| {
        let flag = flag.to_ascii_lowercase();
        flag.starts_with('-') && !flag.contains('=') && ["token", "key", "secret", "password", "header"].iter().any(|w| flag.contains(w))
    };
    let mut hide_next = false;
    args.iter()
        .map(|arg| {
            let hidden = std::mem::replace(&mut hide_next, sensitive(arg));
            if hidden { mask::MASK.into() } else { mask::text(arg) }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn 密钥默认打码() {
        let def = McpDefinition {
            transport: "stdio".into(),
            command: "node".into(),
            args: vec!["--token".into(), "abc".into(), "postgresql://u:pw@h/db".into()],
            env: vec![("ANY".into(), "v".into())],
            ..Default::default()
        };
        let m = serde_json::to_string(&mask_definition(&def)).unwrap();
        assert!(!m.contains("abc") && !m.contains(":pw@") && !m.contains("\"v\""));
    }

    #[test]
    fn 编辑时保留该家独有字段() {
        let merged = merge_native(Some(json!({"command": "old", "env": {"A": "1"}, "startup_timeout_sec": 9})), json!({"command": "new", "args": []}));
        assert_eq!(merged, json!({"command": "new", "args": [], "startup_timeout_sec": 9}));
    }

    #[test]
    fn 通用定义以_claude_为准_不被别家的转接写法盖掉() {
        let d = tempfile::tempdir().unwrap();
        let env = Env { home: d.path().into(), app_data: d.path().join("data") };
        std::fs::create_dir_all(d.path().join(".claude")).unwrap();
        std::fs::create_dir_all(d.path().join(".gemini/config")).unwrap();
        std::fs::write(d.path().join(".claude.json"), r#"{"mcpServers":{"idea":{"type":"sse","url":"http://h/sse"}}}"#).unwrap();
        std::fs::write(d.path().join(".gemini/config/mcp_config.json"), r#"{"mcpServers":{"idea":{"command":"npx","args":["mcp-remote"]}}}"#).unwrap();
        let registry = AgentRegistry::builtin();
        let seats: Vec<Seat> = registry.iter().map(|a| a.seats().default_seat(&env)).collect();
        let svc = McpService::new(env);
        for _ in 0..2 {
            assert_eq!(svc.overview(&registry, &seats).unwrap().servers[0].def.transport, "sse");
        }
        let edited = McpDefinition { transport: "sse".into(), url: "http://new/sse".into(), ..Default::default() };
        svc.save_template(&registry, "only-agy", &edited).unwrap();
        assert_eq!(svc.reveal("only-agy").unwrap(), edited);
    }

    #[test]
    fn 汇总三家现状_坏掉的一家不影响其它家() {
        let d = tempfile::tempdir().unwrap();
        let env = Env { home: d.path().into(), app_data: d.path().join("data") };
        for dir in [".claude", ".codex", ".gemini/config"] {
            std::fs::create_dir_all(d.path().join(dir)).unwrap();
        }
        std::fs::write(d.path().join(".claude.json"), r#"{"mcpServers":{"idea":{"type":"sse","url":"http://h/sse"}}}"#).unwrap();
        std::fs::write(d.path().join(".codex/config.toml"), "这不是 toml").unwrap();
        std::fs::write(d.path().join(".gemini/config/mcp_config.json"), r#"{"mcpServers":{"pg":{"command":"x","disabled":true}}}"#).unwrap();
        let registry = AgentRegistry::builtin();
        let seats: Vec<Seat> = registry.iter().map(|a| a.seats().default_seat(&env)).collect();
        let svc = McpService::new(env.clone());
        let o = svc.overview(&registry, &seats).unwrap();
        assert!(o.targets.iter().any(|t| t.agent == "codex" && t.error.is_some()));
        let state = |n: &str| o.servers.iter().find(|s| s.name == n).unwrap().states.clone();
        assert_eq!(state("idea")["claude/default"], "on");
        assert_eq!(state("pg")["antigravity/default"], "off");
        let plan = svc.plan_toggle(&registry, &seats[2], "idea", true).unwrap();
        assert!(plan.warnings.iter().any(|w| w.contains("mcp-remote")));
        let remove = svc.plan_remove(&registry, &seats[2..], "pg").unwrap();
        assert!(remove.summary.contains("Antigravity"), "删除前要说清影响哪些 Agent");
    }
}
