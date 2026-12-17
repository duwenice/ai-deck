use std::path::PathBuf;

use anyhow::{Context, Result};
use toml_edit::{DocumentMut, Item};

use super::{config_file, Codex};
use crate::agents::{links, proxy_vars};
use crate::core::*;
use crate::infra::env::Env;
use crate::infra::fs_tx::{ChangePlan, TxBuilder};

/// 新席位不带走的段：里面有 bearer token，或是只对原目录有效的信任记录
const NOT_INHERITED: [&str; 5] = ["model_provider", "model_providers", "projects", "hooks", "mcp_servers"];

impl SeatProvider for Codex {
    fn default_seat(&self, env: &Env) -> Seat {
        Seat { agent: "codex".into(), id: DEFAULT_SEAT.into(), name: "默认账号".into(), home: env.home.join(".codex"), builtin: true }
    }

    fn isolated_root(&self, env: &Env) -> Option<PathBuf> {
        Some(env.home.join(".codex-seats"))
    }

    fn launch_env(&self, _env: &Env, seat: &Seat) -> Vec<(String, String)> {
        if seat.builtin {
            return vec![];
        }
        vec![("CODEX_HOME".into(), seat.home.display().to_string())]
    }

    fn login_args(&self) -> &'static [&'static str] {
        &["login"]
    }

    /// auth.json 里是 token，只看它在不在，不读内容
    fn profile(&self, _env: &Env, seat: &Seat) -> SeatProfile {
        let doc = read_config(seat);
        let text = |key: &str| doc.as_ref().and_then(|d| d.get(key)).and_then(Item::as_str).map(String::from);
        let mut facts = vec![];
        for (key, label) in [("approval_policy", "执行确认"), ("sandbox_mode", "文件权限"), ("model_provider", "模型来源")] {
            if let Some(v) = text(key) {
                facts.push((label.into(), v));
            }
        }
        SeatProfile {
            installed: seat.home.is_dir(),
            logged_in: Some(seat.home.join("auth.json").is_file()),
            model: text("model"),
            facts,
            ..Default::default()
        }
    }

    fn read_config(&self, _env: &Env, seat: &Seat) -> SeatConfig {
        let doc = read_config(seat);
        let model = doc.as_ref().and_then(|d| d.get("model")).and_then(Item::as_str).map(String::from);
        SeatConfig {
            model,
            proxy: None,
            supports_proxy: false,
            model_presets: vec!["gpt-6.3-astra".into(), "gpt-6.2-astra".into(), "gpt-6.2-sol".into()],
        }
    }

    fn plan_update_config(&self, _env: &Env, seat: &Seat, model: Option<&str>, _proxy: Option<&str>, tx: &mut TxBuilder) -> Result<()> {
        let Some(m) = model else { return Ok(()) };
        let m = m.trim().to_string();
        tx.edit(&config_file(seat), |text| {
            let mut doc: DocumentMut = text.parse().context("不是合法的 TOML，已停止修改")?;
            if m.is_empty() {
                doc.remove("model");
            } else {
                doc["model"] = toml_edit::value(m);
            }
            Ok(doc.to_string())
        })
    }

    fn plan_create(&self, env: &Env, seat: &Seat, tx: &mut TxBuilder) -> Result<()> {
        let base = self.default_seat(env);
        tx.mkdir(&seat.home);
        if let Some(text) = tx.read(&config_file(&base))? {
            let mut doc: DocumentMut = text.parse().context("默认账号的 config.toml 格式有误")?;
            for key in NOT_INHERITED {
                doc.remove(key);
            }
            tx.write(&config_file(seat), doc.to_string())?;
        }
        if let Some(hooks) = tx.read(&base.home.join("hooks.json"))? {
            tx.write(&seat.home.join("hooks.json"), hooks)?;
            tx.warn("第一次启动时，Codex 会请你重新确认一遍安全规则");
        }
        for name in links::skill_names(&env.skill_truth()) {
            links::ensure_direct(env, &seat.home.join("skills"), &name, tx)?;
        }
        tx.describe("新建一个独立的 Codex 账号，沿用默认账号的设置和技能。创建后点「登录」即可使用。");
        Ok(())
    }
}

fn read_config(seat: &Seat) -> Option<DocumentMut> {
    std::fs::read_to_string(config_file(seat)).ok()?.parse().ok()
}

/// Codex 给它启动的命令设置的环境变量
pub fn proxies(seat: &Seat) -> Vec<(String, String)> {
    let doc = read_config(seat).unwrap_or_default();
    let vars = doc.get("shell_environment_policy").and_then(|p| p.get("set")).and_then(Item::as_table_like);
    proxy_vars(vars.into_iter().flat_map(|t| t.iter()).filter_map(|(k, v)| Some((k, v.as_str()?))))
}

pub fn health(env: &Env, seat: &Seat) -> Vec<HealthIssue> {
    let Some(doc) = read_config(seat) else { return vec![] };
    let mut out = vec![];
    if doc.get("model_providers").and_then(|p| p.get("magpie")).is_some() {
        let active = doc.get("model_provider").and_then(Item::as_str) == Some("magpie");
        out.push(HealthIssue {
            level: if active { "error" } else { "warn" },
            title: "Codex 里还留着 Magpie 的配置".into(),
            detail: format!(
                "{}（{} 里的 model_providers.magpie）",
                if active { "Codex 正在通过 Magpie 连接模型，卸载 Magpie 后会连不上" } else { "目前没有在用，可以放心清理" },
                env.tilde(&config_file(seat))
            ),
            fix: (!active).then_some("codex-magpie-provider"),
        });
    }
    out
}

pub fn plan_remove_magpie_provider(env: &Env, seats: &[Seat]) -> Result<ChangePlan> {
    let mut tx = TxBuilder::new(env, "清理 Codex 里的 Magpie 配置");
    tx.describe("删除 Codex 配置里已经不用的 Magpie 模型来源，其它设置不变。");
    for seat in seats.iter().filter(|s| s.agent == "codex") {
        if !health(env, seat).iter().any(|i| i.fix.is_some()) {
            continue;
        }
        tx.edit(&config_file(seat), |text| {
            let mut doc: DocumentMut = text.parse().context("不是合法的 TOML，已停止修改")?;
            if let Some(providers) = doc.get_mut("model_providers").and_then(Item::as_table_like_mut) {
                providers.remove("magpie");
            }
            Ok(doc.to_string())
        })?;
    }
    Ok(tx.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 新席位不继承_token_和信任记录() {
        let d = tempfile::tempdir().unwrap();
        let env = Env { home: d.path().into(), app_data: d.path().join("data") };
        let base = Codex.default_seat(&env);
        std::fs::create_dir_all(&base.home).unwrap();
        std::fs::write(config_file(&base), "model = \"gpt\"\nsandbox_mode = \"workspace-write\"\n[model_providers.x]\nexperimental_bearer_token = \"SECRET\"\n[projects.\"/a\"]\ntrust_level = \"trusted\"\n[features]\nm = true\n").unwrap();
        let seat = Seat { agent: "codex".into(), id: "b".into(), name: "b".into(), home: env.home.join(".codex-seats/b"), builtin: false };
        let mut tx = TxBuilder::new(&env, "t");
        Codex.plan_create(&env, &seat, &mut tx).unwrap();
        let text = tx.read(&config_file(&seat)).unwrap().unwrap();
        assert!(text.contains("workspace-write") && text.contains("[features]"));
        assert!(!text.contains("SECRET") && !text.contains("projects"));
    }

    #[test]
    fn 清理_magpie_只删这一段() {
        let d = tempfile::tempdir().unwrap();
        let env = Env { home: d.path().into(), app_data: d.path().join("data") };
        let seat = Codex.default_seat(&env);
        std::fs::create_dir_all(&seat.home).unwrap();
        std::fs::write(config_file(&seat), "a = 1 # 留\n\n[model_providers.custom]\nname = \"c\"\n\n[model_providers.magpie]\nname = \"magpie\"\n\n[tui]\nx = true\n").unwrap();
        let plan = plan_remove_magpie_provider(&env, std::slice::from_ref(&seat)).unwrap();
        crate::infra::fs_tx::ChangeService::new(env.clone()).execute(&plan).unwrap();
        let text = std::fs::read_to_string(config_file(&seat)).unwrap();
        assert_eq!(text, "a = 1 # 留\n\n[model_providers.custom]\nname = \"c\"\n\n[tui]\nx = true\n");
    }
}
