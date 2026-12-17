//! 「额度」页：一个账号的各个周期，以及某段时间钱花在哪。
use std::collections::BTreeMap;

use anyhow::Result;
use serde::Serialize;

use super::cycles::Cycle;
use super::estimate::{self, CycleView};
use crate::core::registry::AgentRegistry;
use crate::core::{KIND_5H, KIND_WEEKLY};
use crate::usage::consumption::{self, Attribution, Scope};
use crate::usage::samples::Sample;
use crate::usage::UsageService;

#[derive(Serialize)]
pub struct QuotaHistory {
    /// 最早和最近一次采样
    pub first_sample_at: Option<i64>,
    pub last_sample_at: Option<i64>,
    pub groups: Vec<GroupHistory>,
}

/// 一组分开计的额度，例如 Gemini 与 Claude/GPT。周期从早到晚
#[derive(Serialize)]
pub struct GroupHistory {
    /// 通用额度为空
    pub group: Option<String>,
    pub weekly: Vec<CycleView>,
    pub five_hour: Vec<CycleView>,
}

pub fn history(usage: &UsageService, registry: &AgentRegistry, agent: &str, seat: &str, now: i64) -> Result<QuotaHistory> {
    let samples = usage.store.quota_samples(agent, seat)?;
    let mut windows: BTreeMap<String, BTreeMap<String, Vec<Sample>>> = BTreeMap::new();
    let (first_sample_at, last_sample_at) = (samples.first().map(|s| s.captured_at), samples.last().map(|s| s.captured_at));
    for s in samples {
        windows.entry(s.group.clone()).or_default().entry(s.kind.clone()).or_default().push(s);
    }
    let groups = windows
        .into_iter()
        .map(|(group, mut kinds)| {
            let group = Some(group).filter(|g| !g.is_empty());
            let mut views = |kind: &str| -> Result<Vec<CycleView>> {
                let cycles = Cycle::split(kinds.remove(kind).unwrap_or_default());
                let mut failed = None;
                let views = estimate::evaluate(kind, &cycles, now, |from, to| {
                    let span = Span { agent, seat, group: group.as_deref(), from, to };
                    span.by_model(usage, registry).unwrap_or_else(|e| {
                        failed = Some(e);
                        vec![]
                    })
                });
                failed.map_or(Ok(views), Err)
            };
            let (mut weekly, five_hour) = (views(KIND_WEEKLY)?, views(KIND_5H)?);
            estimate::relate(&mut weekly, &five_hour);
            Ok(GroupHistory { group, weekly, five_hour })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(QuotaHistory { first_sample_at, last_sample_at, groups: groups.into_iter().filter(|g| !g.weekly.is_empty() || !g.five_hour.is_empty()).collect() })
}

/// 某组额度的一段时间（秒）
pub struct Span<'a> {
    pub agent: &'a str,
    pub seat: &'a str,
    pub group: Option<&'a str>,
    pub from: i64,
    pub to: i64,
}

impl Span<'_> {
    fn query<R>(&self, registry: &AgentRegistry, run: impl FnOnce(&Scope) -> Result<R>) -> Result<R> {
        let reader = registry.get(self.agent)?.quota();
        let counts = |model: &str| reader.is_none_or(|r| r.counts_toward(self.group, model));
        run(&Scope { agent: self.agent, seat: self.seat, from: self.from, to: self.to, counts: &counts })
    }

    fn by_model(&self, usage: &UsageService, registry: &AgentRegistry) -> Result<Vec<consumption::ModelUse>> {
        self.query(registry, |scope| consumption::by_model(&usage.store, &usage.prices(), scope))
    }

    pub fn attribution(&self, usage: &UsageService, registry: &AgentRegistry) -> Result<Attribution> {
        self.query(registry, |scope| consumption::attribution(&usage.store, &usage.prices(), scope))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{QuotaObservation, QuotaWindow};
    use crate::infra::env::Env;
    use crate::usage::consumption::tests::event;

    const T0: i64 = 1_790_000_000;

    fn fixture() -> (tempfile::TempDir, AgentRegistry, UsageService) {
        let d = tempfile::tempdir().unwrap();
        let env = Env { home: d.path().into(), app_data: d.path().join("data") };
        let registry = AgentRegistry::builtin();
        let usage = UsageService::open(&env, &registry).unwrap();
        (d, registry, usage)
    }

    fn sample(usage: &UsageService, agent: &str, group: Option<&str>, used: f64, at: i64) {
        let w = QuotaWindow { used_percent: Some(used), resets_at: Some(T0 + 7 * 86400), group: group.map(Into::into), kind: Some(KIND_WEEKLY.into()), ..Default::default() };
        usage.store.record_quota(agent, "default", &[QuotaObservation { captured_at: at, windows: vec![w], plan: None }]).unwrap();
    }

    #[test]
    fn 第三方模型和采样之后的用量不进反推() {
        let (_d, registry, usage) = fixture();
        for (model, at) in [("gpt-6.2-sol", T0 + 10), ("deepseek-v4-flash", T0 + 20), ("gpt-6.2-sol", T0 - 10), ("gpt-6.2-sol", T0 + 999)] {
            event(&usage.store, "codex", "s", model, at, 0);
        }
        sample(&usage, "codex", None, 50.0, T0 + 100);
        let h = history(&usage, &registry, "codex", "default", T0 + 1000).unwrap();
        let week = &h.groups[0].weekly[0];
        assert_eq!((week.tokens, week.limit_tokens, week.current), (1_000_000, Some(2_000_000), true));
        assert!((week.limit_usd.unwrap() - week.cost * 2.0).abs() < 1e-9);
        let span = Span { agent: "codex", seat: "default", group: None, from: T0, to: T0 + 1000 };
        assert_eq!(span.attribution(&usage, &registry).unwrap().total.requests, 2);
    }

    #[test]
    fn 各组额度互不串() {
        let (_d, registry, usage) = fixture();
        event(&usage.store, "antigravity", "s", "gemini-4-neon-high", T0 + 10, 0);
        event(&usage.store, "antigravity", "s", "claude-opus-5-5-medium", T0 + 10, 7);
        sample(&usage, "antigravity", Some("Gemini"), 50.0, T0 + 100);
        sample(&usage, "antigravity", Some("Claude/GPT"), 50.0, T0 + 100);
        let h = history(&usage, &registry, "antigravity", "default", T0 + 1000).unwrap();
        let tokens: Vec<_> = h.groups.iter().map(|g| (g.group.as_deref().unwrap(), g.weekly[0].tokens)).collect();
        assert_eq!(tokens, [("Claude/GPT", 1_000_007), ("Gemini", 1_000_000)]);
    }
}
