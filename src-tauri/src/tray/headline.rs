//! 菜单栏图标旁的文字和悬停提示。
use serde::Serialize;

use crate::app::App;
use crate::core::{AgentInfo, QuotaWindow, KIND_5H, KIND_WEEKLY};
use crate::quota;
use crate::settings::TrayDisplay;
use crate::usage::query::{Filter, Range};

const APP_NAME: &str = "ai-deck";

#[derive(Debug, PartialEq)]
pub struct Headline {
    pub title: Option<String>,
    pub tooltip: String,
}

impl Headline {
    fn icon_only() -> Self {
        Self { title: None, tooltip: APP_NAME.into() }
    }
}

#[derive(Serialize, Debug, PartialEq)]
pub struct TrayOption {
    pub value: TrayDisplay,
    pub label: String,
}

pub fn current(app: &App) -> Headline {
    match app.settings().tray_display {
        TrayDisplay::Icon => Headline::icon_only(),
        TrayDisplay::TodayTokens => {
            let today = app.usage.dashboard(&Filter { agent: None, seat: None, range: Range::Today });
            today.map_or_else(|_| Headline::icon_only(), |d| today_tokens(d.totals.total))
        }
        TrayDisplay::TodayCost => {
            let today = app.usage.dashboard(&Filter { agent: None, seat: None, range: Range::Today });
            today.map_or_else(|_| Headline::icon_only(), |d| today_cost(d.totals.cost))
        }
        TrayDisplay::PrimaryQuota => {
            let primary = crate::workflows::load_roles(&app.env).primary.agent;
            let found = windows(app).into_iter().find(|(info, _)| info.id == primary);
            let picked = found.as_ref().and_then(|(info, all)| {
                let w = pick(all, KIND_5H).or_else(|| pick(all, KIND_WEEKLY))?;
                Some((info, w))
            });
            picked.map_or_else(Headline::icon_only, |(info, w)| quota_used(info, w, chrono::Utc::now().timestamp()))
        }
        TrayDisplay::Quota { agent, window } => {
            let found = windows(app).into_iter().find(|(info, _)| info.id == agent);
            let picked = found.as_ref().and_then(|(info, all)| Some((info, pick(all, &window)?)));
            picked.map_or_else(Headline::icon_only, |(info, w)| quota_used(info, w, chrono::Utc::now().timestamp()))
        }
    }
}

/// 有额度的 Agent 才给选项，每家一个，优先 5 小时窗口
pub fn options(app: &App) -> Vec<TrayOption> {
    let fixed = [
        (TrayDisplay::Icon, "仅图标"),
        (TrayDisplay::TodayTokens, "今日 Token"),
        (TrayDisplay::TodayCost, "今日费用"),
        (TrayDisplay::PrimaryQuota, "跟随主模型额度"),
    ];
    let mut out: Vec<_> = fixed.into_iter().map(|(value, label)| TrayOption { value, label: label.into() }).collect();
    out.extend(windows(app).iter().filter_map(|(info, all)| {
        let kind = [KIND_5H, KIND_WEEKLY].into_iter().find(|k| pick(all, k).is_some())?;
        Some(quota_option(info, kind))
    }));
    // 已选的那一项暂时没有数据时也要留在列表里，否则看着像没选
    if let TrayDisplay::Quota { agent, window } = app.settings().tray_display {
        let missing = !out.iter().any(|o| matches!(&o.value, TrayDisplay::Quota { agent: a, window: w } if *a == agent && *w == window));
        if let Some(info) = app.registry.get(&agent).ok().filter(|_| missing).map(|a| a.info()) {
            out.push(quota_option(&info, &window));
        }
    }
    out
}

fn quota_option(info: &AgentInfo, kind: &str) -> TrayOption {
    let span = if kind == KIND_WEEKLY { "7 天" } else { "5 小时" };
    TrayOption { value: TrayDisplay::Quota { agent: info.id.into(), window: kind.into() }, label: format!("{} {span}", info.name) }
}

/// 各家默认账号的额度窗口
fn windows(app: &App) -> Vec<(AgentInfo, Vec<QuotaWindow>)> {
    let seats = app.seat_list();
    seats
        .iter()
        .filter(|s| s.builtin && s.home.is_dir())
        .filter_map(|s| Some((app.registry.get(&s.agent).ok()?.info(), quota::report(&app.env, &app.registry, s, &app.usage)?.windows)))
        .collect()
}

fn pick<'a>(windows: &'a [QuotaWindow], kind: &str) -> Option<&'a QuotaWindow> {
    windows.iter().find(|w| w.kind.as_deref() == Some(kind))
}

fn quota_used(info: &AgentInfo, w: &QuotaWindow, now: i64) -> Headline {
    let name = format!("{} {}额度", info.name, w.label);
    if w.resets_at.is_some_and(|t| t <= now) {
        return Headline { title: None, tooltip: format!("{name}已重置") };
    }
    let Some(used) = w.used_percent else { return Headline { title: None, tooltip: format!("{name}未知") } };
    let reset = w.resets_at.map(|t| format!("，{}后重置", span(t - now))).unwrap_or_default();
    Headline { title: Some(format!("{} {used:.0}%", info.short)), tooltip: format!("{name}已用 {used:.0}%{reset}") }
}

fn today_tokens(total: i64) -> Headline {
    Headline { title: Some(tokens(total)), tooltip: format!("今日已用 {} Token", tokens(total)) }
}

fn today_cost(cost: f64) -> Headline {
    let text = if cost >= 1000.0 { format!("${cost:.0}") } else { format!("${cost:.2}") };
    Headline { title: Some(text.clone()), tooltip: format!("今日估算费用 {text}") }
}

fn tokens(n: i64) -> String {
    let n = n as f64;
    match n {
        n if n >= 1e9 => format!("{:.2}B", n / 1e9),
        n if n >= 1e8 => format!("{:.0}M", n / 1e6),
        n if n >= 1e6 => format!("{:.1}M", n / 1e6),
        n if n >= 1e3 => format!("{:.0}K", n / 1e3),
        n => format!("{n:.0}"),
    }
}

fn span(secs: i64) -> String {
    match (secs + 30) / 60 {
        m if m < 60 => format!("{m} 分钟"),
        m if m < 1440 => format!("{} 小时 {} 分", m / 60, m % 60),
        m => format!("{} 天 {} 小时", m / 1440, m % 1440 / 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INFO: AgentInfo = AgentInfo { id: "claude", name: "Claude Code", short: "Claude", color: "", binary: "" };

    fn window(used_percent: Option<f64>, resets_at: Option<i64>) -> QuotaWindow {
        QuotaWindow { label: "5 小时".into(), used_percent, resets_at, kind: Some(KIND_5H.into()), ..Default::default() }
    }

    #[test]
    fn 标题带名字_提示写全含义() {
        let h = quota_used(&INFO, &window(Some(39.2), Some(4500)), 0);
        assert_eq!(h.title.as_deref(), Some("Claude 39%"));
        assert_eq!(h.tooltip, "Claude Code 5 小时额度已用 39%，1 小时 15 分后重置");
        assert_eq!(today_tokens(474_200_000).title.as_deref(), Some("474M"));
    }

    #[test]
    fn 已重置或没有数字时不显示百分比() {
        assert_eq!(quota_used(&INFO, &window(Some(90.0), Some(100)), 100).title, None);
        assert_eq!(quota_used(&INFO, &window(None, None), 0).title, None);
    }

    #[test]
    fn 默认只显示图标_选项跟着有额度的_agent_走() {
        let d = tempfile::tempdir().unwrap();
        let env = crate::infra::env::Env { home: d.path().into(), app_data: d.path().join("data") };
        std::fs::create_dir_all(env.home.join(".claude")).unwrap();
        std::fs::create_dir_all(env.home.join(".codex")).unwrap();
        std::fs::create_dir_all(env.quota_dir()).unwrap();
        std::fs::write(env.quota_dir().join("claude-default.json"), r#"{"captured_at":1,"rate_limits":{"five_hour":{"used_percentage":8,"resets_at":99999999999}}}"#).unwrap();
        let app = App::new(env).unwrap();
        assert_eq!(current(&app), Headline::icon_only());
        let labels = |app: &App| options(app).into_iter().map(|o| o.label).collect::<Vec<_>>();
        assert_eq!(labels(&app), ["仅图标", "今日 Token", "今日费用", "跟随主模型额度", "Claude Code 5 小时"]);
        let chosen = |agent: &str| TrayDisplay::Quota { agent: agent.into(), window: KIND_5H.into() };
        app.save_settings(crate::settings::Settings { tray_display: chosen("claude"), ..app.settings() }).unwrap();
        assert_eq!(current(&app).title.as_deref(), Some("Claude 8%"));
        app.save_settings(crate::settings::Settings { tray_display: chosen("codex"), ..app.settings() }).unwrap();
        assert_eq!(current(&app), Headline::icon_only());
        assert_eq!(labels(&app).last().unwrap(), "Codex 5 小时");
    }
}
