use std::time::Duration;

use anyhow::{bail, Context, Result};
use serde::Deserialize;

use super::{seats, Antigravity};
use crate::agents::parse_ts;
use crate::core::*;
use crate::infra::env::Env;
use crate::infra::shell::{self, RunSpec};
use crate::quota::snapshot;

/// 上游对查询频率敏感，自动查询至少隔 10 分钟
const MIN_INTERVAL: Duration = Duration::from_secs(600);
/// 本机半小时没用过时，额度基本不会变
const IDLE_INTERVAL: Duration = Duration::from_secs(1800);
/// 从 Finder 启动的精简环境下实测要 10 秒以上
const TIMEOUT: Duration = Duration::from_secs(45);

impl QuotaReader for Antigravity {
    /// 只读上一次查询留下的文件，不在这里发起查询
    fn read(&self, env: &Env, seat: &Seat, _observed: Option<QuotaObservation>) -> QuotaReport {
        let saved = snapshot::load(env, seat);
        let note = match (&saved.captured_at, seats::logged_in(seat)) {
            (Some(_), _) => None,
            (None, true) => Some("还没有额度数据，点右上角刷新".into()),
            (None, false) => Some("登录 Antigravity 后就能看到额度".into()),
        };
        QuotaReport {
            windows: saved.windows,
            updated_at: saved.captured_at,
            source: "来自官方命令 agy usage".into(),
            plan: saved.plan,
            note,
            error: saved.error,
        }
    }

    /// 上一次查成功的结果。查询时已经入库，重启后再补一遍也不会重复
    fn samples(&self, env: &Env, seat: &Seat) -> Vec<QuotaObservation> {
        let saved = snapshot::load(env, seat);
        let observed = saved.captured_at.map(|captured_at| QuotaObservation { captured_at, windows: saved.windows, plan: saved.plan });
        observed.into_iter().collect()
    }

    fn counts_toward(&self, group: Option<&str>, model: &str) -> bool {
        let model = model.to_ascii_lowercase();
        let gemini = model.starts_with("gemini");
        match group {
            Some(GEMINI) => gemini,
            Some(THIRD_PARTY) => model.starts_with("claude") || model.starts_with("gpt"),
            _ => false,
        }
    }
}

const GEMINI: &str = "Gemini";
const THIRD_PARTY: &str = "Claude/GPT";

impl QuotaFetcher for Antigravity {
    fn min_interval(&self) -> Duration {
        MIN_INTERVAL
    }

    fn idle_interval(&self) -> Duration {
        IDLE_INTERVAL
    }

    fn available(&self, _env: &Env, seat: &Seat) -> bool {
        seat.builtin && seats::logged_in(seat)
    }

    fn fetch(&self, env: &Env, _seat: &Seat) -> Result<QuotaObservation> {
        let program = shell::find_binary(&env.home, "agy").context("没有找到 agy 命令")?;
        let spec = RunSpec { program, args: vec!["usage".into(), "--json".into()], ..Default::default() };
        parse(&shell::run(&env.home, &spec, TIMEOUT)?, chrono::Utc::now().timestamp())
    }
}

#[derive(Deserialize)]
struct Output {
    command: Command,
}

#[derive(Deserialize)]
struct Command {
    data: Data,
}

#[derive(Deserialize)]
struct Data {
    #[serde(default)]
    groups: Vec<Group>,
}

#[derive(Deserialize)]
struct Group {
    #[serde(default)]
    buckets: Vec<Bucket>,
}

#[derive(Deserialize)]
struct Bucket {
    id: String,
    #[serde(default)]
    window: String,
    remaining_fraction: Option<f64>,
    reset_time: Option<String>,
}

impl Bucket {
    /// 按 id 认，不按显示名认：显示名随版本和语言变
    fn window(&self) -> Option<QuotaWindow> {
        let group = match self.id.split_once('-')?.0 {
            "gemini" => GEMINI,
            "3p" => THIRD_PARTY,
            _ => return None,
        };
        let (kind, span) = match self.window.as_str() {
            "5h" => (KIND_5H, "5 小时"),
            "weekly" => (KIND_WEEKLY, "7 天"),
            _ => return None,
        };
        Some(QuotaWindow {
            label: format!("{group} {span}"),
            // 官方给的是剩余，界面统一说已用
            used_percent: self.remaining_fraction.map(|left| (1.0 - left).clamp(0.0, 1.0) * 100.0),
            resets_at: self.reset_time.as_deref().and_then(parse_ts).map(|ms| ms / 1000),
            group: Some(group.into()),
            kind: Some(kind.into()),
            ..Default::default()
        })
    }
}

fn parse(text: &str, now: i64) -> Result<QuotaObservation> {
    let output: Output = serde_json::from_str(text).context("agy usage 返回的内容无法识别")?;
    let buckets = output.command.data.groups.iter().flat_map(|g| &g.buckets);
    let mut windows: Vec<_> = buckets.filter_map(Bucket::window).collect();
    if windows.is_empty() {
        bail!("agy usage 没有返回额度");
    }
    // 官方把周额度排在前面，这里和其它 Agent 一样先放 5 小时
    windows.sort_by_key(|w| (w.group.as_deref() != Some(GEMINI), w.kind.as_deref() != Some(KIND_5H)));
    Ok(QuotaObservation { captured_at: now, windows, plan: None })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(buckets: &str) -> String {
        format!(r#"{{"status":"SUCCESS","command":{{"name":"usage","data":{{"groups":[{{"name":"x","buckets":[{buckets}]}}]}}}}}}"#)
    }

    #[test]
    fn 完整数据_剩余换算成已用_五小时在前() {
        let text = output(
            r#"{"id":"3p-weekly","window":"weekly","remaining_fraction":1},
               {"id":"gemini-weekly","window":"weekly","remaining_fraction":0.51,"reset_time":"2026-12-21T01:23:36Z"},
               {"id":"gemini-5h","window":"5h","remaining_fraction":0.25,"reset_time":"2026-12-16T10:32:10Z"},
               {"id":"3p-5h","window":"5h","remaining_fraction":1},
               {"id":"future-5h","window":"5h","remaining_fraction":1}"#,
        );
        let q = parse(&text, 7).unwrap();
        let got: Vec<_> = q.windows.iter().map(|w| (w.label.as_str(), w.group.as_deref().unwrap(), w.kind.as_deref().unwrap())).collect();
        assert_eq!(
            got,
            [
                ("Gemini 5 小时", "Gemini", "5h"),
                ("Gemini 7 天", "Gemini", "weekly"),
                ("Claude/GPT 5 小时", "Claude/GPT", "5h"),
                ("Claude/GPT 7 天", "Claude/GPT", "weekly")
            ]
        );
        assert_eq!(q.captured_at, 7);
        assert_eq!(q.windows[0].used_percent, Some(75.0));
        assert_eq!(q.windows[0].resets_at, Some(1797417130));
        assert_eq!(q.windows[2].used_percent, Some(0.0));
    }

    #[test]
    fn 两组额度各算各的模型() {
        let counts = |group, model| Antigravity.counts_toward(Some(group), model);
        assert!(counts(GEMINI, "gemini-4-neon-high") && !counts(GEMINI, "claude-opus-5-5-medium") && !counts(GEMINI, "unknown"));
        assert!(counts(THIRD_PARTY, "claude-opus-5-5-medium") && counts(THIRD_PARTY, "gpt-6.2-sol") && !counts(THIRD_PARTY, "gemini-4-neon-high"));
    }

    #[test]
    fn 缺重置时间和缺剩余比例都不猜() {
        let q = parse(&output(r#"{"id":"gemini-5h","window":"5h"},{"id":"3p-5h","window":"5h","remaining_fraction":1.2}"#), 1).unwrap();
        assert_eq!((q.windows[0].used_percent, q.windows[0].resets_at), (None, None));
        assert_eq!(q.windows[1].used_percent, Some(0.0), "超出范围的值收进 0–100");
    }

    #[test]
    fn 坏_json_和没有额度都报错() {
        assert!(parse("please login first", 1).is_err());
        assert!(parse(r#"{"status":"ERROR"}"#, 1).is_err());
        assert!(parse(&output(""), 1).is_err());
    }
}
