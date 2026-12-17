//! 额度：读各家留在本机的记录，没有记录的去问官方命令。
mod cycles;
mod estimate;
mod forecast;
pub mod history;
mod service;
pub mod snapshot;

use serde::Serialize;

pub use service::{QuotaService, RefreshOutcome, Trigger};

use crate::core::registry::AgentRegistry;
use crate::core::{QuotaReport, QuotaWindow, Seat};
use crate::infra::env::Env;
use crate::usage::query::{active_windows, ActiveWindow};
use crate::usage::samples::Sample;
use crate::usage::UsageService;

#[derive(Serialize)]
pub struct QuotaCard {
    pub agent: String,
    pub seat: String,
    pub seat_name: String,
    pub report: QuotaReport,
    pub local: Vec<ActiveWindow>,
    /// 可以点按钮主动查询
    pub refreshable: bool,
}

pub fn report(env: &Env, registry: &AgentRegistry, seat: &Seat, usage: &UsageService) -> Option<QuotaReport> {
    let reader = registry.get(&seat.agent).ok()?.quota()?;
    let report = reader.read(env, seat, usage.store.quota_observation(&seat.agent, &seat.id));
    let now = chrono::Utc::now().timestamp();
    let samples = usage.store.open_samples(&seat.agent, &seat.id, now).unwrap_or_default();
    Some(QuotaReport { windows: report.windows.iter().map(|w| settled(w, report.updated_at, &samples, now)).collect(), ..report })
}

/// 用采样历史校正刚读到的数字（闲置会话会写回旧值），并算出预计用完时间
fn settled(window: &QuotaWindow, updated_at: Option<i64>, samples: &[Sample], now: i64) -> QuotaWindow {
    let Some(kind) = &window.kind else { return window.clone() };
    let group = window.group.as_deref().unwrap_or_default();
    let own = samples.iter().filter(|s| s.group == group && s.kind == *kind).cloned().collect();
    let reading = updated_at.and_then(|at| Sample::of(window, at, None));
    match cycles::current(own, reading, now) {
        Some(cycle) => QuotaWindow {
            used_percent: Some(cycle.used()),
            resets_at: Some(cycle.resets_at),
            forecast: forecast::of(kind, &cycle, now),
            ..window.clone()
        },
        None => window.clone(),
    }
}

pub fn overview(env: &Env, registry: &AgentRegistry, seats: &[Seat], usage: &UsageService) -> Vec<QuotaCard> {
    seats
        .iter()
        .filter(|s| s.home.is_dir())
        .filter_map(|seat| {
            let fetcher = registry.get(&seat.agent).ok()?.quota_fetcher();
            Some(QuotaCard {
                agent: seat.agent.clone(),
                seat: seat.id.clone(),
                seat_name: seat.name.clone(),
                report: report(env, registry, seat, usage)?,
                local: active_windows(&usage.store, &seat.agent, &seat.id).unwrap_or_default(),
                refreshable: fetcher.is_some_and(|f| f.available(env, seat)),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{Forecast, QuotaObservation, KIND_5H};

    #[test]
    fn 卡片上的数字不被闲置会话带偏_并带上预计用完时间() {
        let d = tempfile::tempdir().unwrap();
        let env = Env { home: d.path().into(), app_data: d.path().join("data") };
        let registry = AgentRegistry::builtin();
        let usage = UsageService::open(&env, &registry).unwrap();
        let seat = registry.get("claude").unwrap().seats().default_seat(&env);
        let now = chrono::Utc::now().timestamp();
        let reset = now + 2 * 3600;
        let window = |used| QuotaWindow { label: "5 小时".into(), used_percent: Some(used), resets_at: Some(reset), kind: Some(KIND_5H.into()), ..Default::default() };
        let seen = |at, used| QuotaObservation { captured_at: at, windows: vec![window(used)], plan: None };
        usage.store.record_quota("claude", "default", &[seen(now - 3700, 40.0), seen(now - 60, 80.0)]).unwrap();
        std::fs::create_dir_all(env.quota_dir()).unwrap();
        std::fs::write(env.quota_dir().join("claude-default.json"), format!(r#"{{"captured_at":{now},"session_id":"idle","rate_limits":{{"five_hour":{{"used_percentage":12,"resets_at":{reset}}}}}}}"#)).unwrap();
        let w = report(&env, &registry, &seat, &usage).unwrap().windows.remove(0);
        assert_eq!(w.used_percent, Some(80.0));
        let Some(Forecast::RunsOut { at }) = w.forecast else { panic!("一小时用了 40%，剩 20% 只够半小时") };
        assert!((1700..1900).contains(&(at - now)));
    }
}
