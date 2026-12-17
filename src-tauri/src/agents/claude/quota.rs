use std::path::PathBuf;

use serde_json::{Map, Value};

use super::{read_state, Claude};
use crate::agents::parse_ts;
use crate::core::*;
use crate::infra::env::Env;
use crate::usage::samples::{LIMIT_HIT, RESET_JITTER};

pub fn snapshot_file(env: &Env, seat: &Seat) -> PathBuf {
    env.quota_dir().join(format!("claude-{}.json", seat.id))
}

impl QuotaReader for Claude {
    fn read(&self, env: &Env, seat: &Seat, _observed: Option<QuotaObservation>) -> QuotaReport {
        let snapshot = std::fs::read(snapshot_file(env, seat)).ok().and_then(|b| from_snapshot(&b));
        let cached = read_state(env, seat).and_then(|s| from_cache(&s));
        // 快照优先；只有快照比官方缓存还旧（例如用户关掉了 statusline）才用缓存
        let picked = match (snapshot, cached) {
            (Some(s), Some(c)) if c.captured_at > s.captured_at => Some((c, "来自 Claude 自己保存的额度，会比实际晚几分钟")),
            (Some(s), _) => Some((s, "来自 Claude 终端状态栏，实时更新")),
            (None, Some(c)) => Some((c, "来自 Claude 自己保存的额度，会比实际晚几分钟")),
            (None, None) => None,
        };
        match picked {
            Some((q, source)) => QuotaReport {
                windows: q.windows,
                updated_at: Some(q.captured_at),
                source: source.into(),
                plan: q.plan,
                ..Default::default()
            },
            None => QuotaReport {
                source: "打开一次 Claude 会话，收到回复后就会显示".into(),
                note: Some("还没有额度数据".into()),
                ..Default::default()
            },
        }
    }

    /// 快照和官方缓存都采：快照勤但只有通用额度，缓存里还有单个模型的额度和各产品占比
    fn samples(&self, env: &Env, seat: &Seat) -> Vec<QuotaObservation> {
        let mut snapshot = std::fs::read(snapshot_file(env, seat)).ok().and_then(|b| from_snapshot(&b));
        let cached = read_state(env, seat).and_then(|s| from_cache(&s));
        if let (Some(s), Some(c)) = (&mut snapshot, &cached) {
            share_extra(&mut s.windows, &c.windows);
        }
        cached.into_iter().chain(snapshot).collect()
    }

    fn counts_toward(&self, group: Option<&str>, model: &str) -> bool {
        let model = model.to_ascii_lowercase();
        model.starts_with("claude") && group.is_none_or(|g| model.contains(&g.to_ascii_lowercase()))
    }
}

/// 同一个周期的旁证两边保持一致，否则交替写入时每次都像是变了
fn share_extra(windows: &mut [QuotaWindow], known: &[QuotaWindow]) {
    for w in windows {
        let same = known.iter().find(|k| {
            (&k.group, &k.kind) == (&w.group, &w.kind) && k.resets_at.zip(w.resets_at).is_some_and(|(a, b)| (a - b).abs() <= RESET_JITTER)
        });
        w.extra = same.and_then(|k| k.extra.clone());
    }
}

/// 某个模型单独的周额度
fn model_window(name: &str, used: f64, resets_at: Option<i64>) -> QuotaWindow {
    QuotaWindow {
        label: format!("7 天 {name}"),
        used_percent: Some(used),
        resets_at,
        group: Some(name.into()),
        kind: Some(KIND_WEEKLY.into()),
        ..Default::default()
    }
}

fn main_window(kind: &str, used: f64, resets_at: Option<i64>) -> QuotaWindow {
    let label = if kind == KIND_5H { "5 小时" } else { "7 天" };
    QuotaWindow { label: label.into(), used_percent: Some(used), resets_at, kind: Some(kind.into()), ..Default::default() }
}

/// 官方字段名 → 窗口。认不出的不猜
fn window_named(name: &str, used: f64, resets_at: Option<i64>) -> Option<QuotaWindow> {
    Some(match name {
        "five_hour" => main_window(KIND_5H, used, resets_at),
        "seven_day" => main_window(KIND_WEEKLY, used, resets_at),
        "seven_day_opus" => model_window("Opus", used, resets_at),
        "seven_day_sonnet" => model_window("Sonnet", used, resets_at),
        "seven_day_fable" => model_window("Fable", used, resets_at),
        _ => return None,
    })
}

fn from_snapshot(bytes: &[u8]) -> Option<QuotaObservation> {
    let v: Value = serde_json::from_slice(bytes).ok()?;
    let limits = v.get("rate_limits")?.as_object()?;
    let mut windows: Vec<_> = limits
        .iter()
        .filter_map(|(name, w)| window_named(name, w.get("used_percentage")?.as_f64()?, w.get("resets_at").and_then(Value::as_i64)))
        .collect();
    windows.sort_by_key(|w| (w.group.is_some(), w.kind.as_deref() != Some(KIND_5H)));
    (!windows.is_empty()).then_some(QuotaObservation { captured_at: v.get("captured_at")?.as_i64()?, windows, plan: None })
}

fn from_cache(state: &Value) -> Option<QuotaObservation> {
    let cache = state.get("cachedUsageUtilization")?;
    let usage = cache.get("utilization")?;
    let reset = |w: &Value| w.get("resets_at").and_then(Value::as_str).and_then(parse_ts).map(|ms| ms / 1000);
    let mut windows: Vec<_> = ["five_hour", "seven_day"]
        .iter()
        .filter_map(|name| {
            let w = usage.get(*name)?;
            let used = w.get("utilization_precise").and_then(Value::as_f64).or_else(|| w.get("utilization")?.as_f64())?;
            let window = window_named(name, used, reset(w))?;
            Some(QuotaWindow { extra: (*name == "seven_day").then(|| breakdown(usage)).flatten(), ..window })
        })
        .collect();
    // 按模型单独计的周额度，例如 Fable
    for limit in usage.get("limits").and_then(Value::as_array).into_iter().flatten() {
        let name = limit.pointer("/scope/model/display_name").and_then(Value::as_str);
        let used = limit.get("percent_precise").or_else(|| limit.get("percent")).and_then(Value::as_f64);
        if let (Some(name), Some(used)) = (name, used) {
            windows.push(model_window(name, used, reset(limit)));
        }
    }
    (!windows.is_empty()).then_some(QuotaObservation {
        captured_at: cache.get("fetchedAtMs")?.as_i64()? / 1000,
        windows,
        plan: None,
    })
}

/// 周额度里 Claude Code、网页聊天等各占多少。本机日志只看得到 Claude Code 那部分
fn breakdown(usage: &Value) -> Option<Value> {
    let rows = usage.pointer("/seven_day_breakdown/rows")?.as_array()?;
    let shares = rows.iter().filter_map(|r| Some((r.get("key")?.as_str()?.to_string(), r.get("percent")?.clone())));
    let used: Map<String, Value> = shares.filter(|(_, percent)| percent.as_f64().is_some_and(|p| p > 0.0)).collect();
    (!used.is_empty()).then(|| serde_json::json!({ "breakdown": used }))
}

/// 日志里「额度已用完」的提示：等于在那一刻采到一次 100%
pub fn limit_hit(line: &Value, at: i64) -> Option<QuotaObservation> {
    let limits = line.get("quotaLimits")?;
    if limits.get("status").and_then(Value::as_str) != Some("rejected") {
        return None;
    }
    let window = window_named(limits.get("rateLimitType")?.as_str()?, 100.0, limits.get("resetsAt").and_then(Value::as_i64))?;
    let window = QuotaWindow { extra: Some(serde_json::json!({ "source": LIMIT_HIT })), ..window };
    Some(QuotaObservation { captured_at: at, windows: vec![window], plan: None })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, Env, Seat) {
        let d = tempfile::tempdir().unwrap();
        let env = Env { home: d.path().into(), app_data: d.path().join("data") };
        let seat = Claude.default_seat(&env);
        std::fs::create_dir_all(env.quota_dir()).unwrap();
        (d, env, seat)
    }

    #[test]
    fn 快照优先_没有快照降级读缓存_都没有给提示() {
        let (_d, env, seat) = fixture();
        assert!(Claude.read(&env, &seat, None).note.is_some());
        std::fs::write(env.home.join(".claude.json"), r#"{"cachedUsageUtilization":{"fetchedAtMs":1797405884683,"utilization":{"five_hour":{"utilization":7,"utilization_precise":6.4,"resets_at":"2026-12-16T11:30:00.458607+00:00"},"seven_day":null}}}"#).unwrap();
        let q = Claude.read(&env, &seat, None);
        assert_eq!(q.windows.len(), 1);
        assert_eq!((q.windows[0].used_percent, q.windows[0].kind.as_deref()), (Some(6.4), Some(KIND_5H)));
        assert_eq!(q.windows[0].resets_at, Some(1797420600));
        std::fs::write(snapshot_file(&env, &seat), r#"{"captured_at":1797409999,"rate_limits":{"five_hour":{"used_percentage":8,"resets_at":1797420600}}}"#).unwrap();
        let q = Claude.read(&env, &seat, None);
        assert_eq!((q.source.as_str(), q.windows[0].used_percent), ("来自 Claude 终端状态栏，实时更新", Some(8.0)));
    }

    const CACHE: &str = r#"{"cachedUsageUtilization":{"fetchedAtMs":1797405884683,"utilization":{
        "seven_day":{"utilization_precise":19.5,"resets_at":"2026-12-22T05:00:00.441019+00:00"},
        "limits":[{"percent_precise":1.2,"resets_at":"2026-12-22T05:00:00Z","scope":{"model":{"display_name":"Fable"}}}],
        "seven_day_breakdown":{"rows":[{"key":"claude_code","percent":90},{"key":"chat","percent":10},{"key":"other","percent":0}]}}}}"#;

    #[test]
    fn 采样含单个模型的周额度和各产品占比_两个来源的旁证一致() {
        let (_d, env, seat) = fixture();
        std::fs::write(env.home.join(".claude.json"), CACHE).unwrap();
        std::fs::write(snapshot_file(&env, &seat), r#"{"captured_at":1797409999,"session_id":"s","rate_limits":{"seven_day":{"used_percentage":20,"resets_at":1797915600},"five_hour":{"used_percentage":8,"resets_at":1797420600}}}"#).unwrap();
        let got = Claude.samples(&env, &seat);
        let windows = |q: &QuotaObservation| q.windows.iter().map(|w| (w.group.clone(), w.kind.clone().unwrap())).collect::<Vec<_>>();
        assert_eq!(windows(&got[0]), [(None, "weekly".into()), (Some("Fable".into()), "weekly".into())]);
        assert_eq!(windows(&got[1]), [(None, "5h".to_string()), (None, "weekly".into())]);
        let extra = serde_json::json!({"breakdown": {"claude_code": 90, "chat": 10}});
        assert_eq!((got[0].windows[0].extra.as_ref(), got[1].windows[1].extra.as_ref()), (Some(&extra), Some(&extra)));
    }

    #[test]
    fn 单个模型的额度只算它自己的用量_第三方模型不算() {
        assert!(Claude.counts_toward(None, "claude-opus-5-5") && !Claude.counts_toward(None, "deepseek-v4-flash"));
        assert!(Claude.counts_toward(Some("Fable"), "claude-fable-5-2") && !Claude.counts_toward(Some("Fable"), "claude-opus-5-5"));
    }
}
