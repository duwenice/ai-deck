//! 环境检查：汇总各模块发现的问题。只读，不修。
mod hooks;
mod proxy;

use serde::Serialize;

use crate::agents::{antigravity, codex};
use crate::core::registry::AgentRegistry;
use crate::core::{HealthIssue, Seat};
use crate::infra::env::Env;
use crate::infra::fs_tx::{ChangePlan, TxBuilder};
use crate::{mcp, skills};

#[derive(Serialize)]
pub struct HealthReport {
    pub issues: Vec<HealthIssue>,
}

pub fn check(env: &Env, registry: &AgentRegistry, seats: &[Seat], mcp: &mcp::McpService) -> HealthReport {
    let mut issues = vec![];
    let magpie = skills::magpie_links(env, registry, seats);
    if !magpie.is_empty() {
        let fixable = magpie.iter().filter(|l| l.repairable).count();
        issues.push(HealthIssue {
            level: "warn",
            title: format!("{} 个技能软链经由 Magpie 中转", magpie.len()),
            detail: format!("卸载 Magpie 后这些技能会失效，其中 {fixable} 个可以一键改为直连"),
            fix: (fixable > 0).then_some("magpie-links"),
        });
    }
    if let Ok(o) = mcp.overview(registry, seats) {
        let names: Vec<_> = o.servers.iter().filter(|s| s.uses_magpie && !s.states.is_empty()).map(|s| s.name.as_str()).collect();
        if !names.is_empty() {
            issues.push(HealthIssue {
                level: "warn",
                title: format!("{} 个 MCP 用到了 Magpie 里的程序", names.len()),
                detail: format!("{}。卸载 Magpie 前，请先在 MCP 页把它们换成自己的程序路径", names.join("、")),
                fix: None,
            });
        }
        for t in o.targets.iter().filter_map(|t| Some((t, t.error.as_ref()?))) {
            issues.push(HealthIssue { level: "error", title: format!("{} 的 MCP 配置读取失败", t.0.agent), detail: t.1.clone(), fix: None });
        }
    }
    for seat in seats.iter().filter(|s| s.home.is_dir()) {
        if let Ok(agent) = registry.get(&seat.agent) {
            issues.extend(agent.health(env, seat));
        }
    }
    issues.extend(proxy::check(env, registry, seats));
    issues.extend(hooks::check(env, registry, seats));
    HealthReport { issues }
}

pub fn plan_fix(env: &Env, registry: &AgentRegistry, seats: &[Seat], fix: &str) -> anyhow::Result<ChangePlan> {
    match fix {
        "magpie-links" => skills::plan_unbind_magpie(env, registry, seats),
        "codex-magpie-provider" => codex::plan_remove_magpie_provider(env, seats),
        "agy-excluded-links" => {
            let agent = registry.get("antigravity")?;
            let mut tx = TxBuilder::new(env, "彻底关闭 Antigravity 里已停用的技能");
            for seat in seats.iter().filter(|s| s.agent == "antigravity") {
                for name in antigravity::excluded_but_linked(env, seat) {
                    if let Some(adapter) = agent.skills() {
                        adapter.set_mode(seat, &name, "off", &mut tx, env)?;
                    }
                }
            }
            tx.describe("移除这些技能在 Antigravity 里的入口，技能内容不会删除。以后重新安装技能时，入口可能会再次出现。");
            Ok(tx.finish())
        }
        other => anyhow::bail!("未知的修复动作：{other}"),
    }
}
