use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};
use chrono::{Datelike, Days, Local, NaiveDate};
use rusqlite::params_from_iter;
use serde::{Deserialize, Serialize};

use super::pricing::PriceTable;
use super::store::Store;
use crate::core::{StepTiming, Tokens};

#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
pub enum Range {
    #[serde(rename = "today")]
    Today,
    #[serde(rename = "7d")]
    Week,
    #[serde(rename = "30d")]
    Month,
    #[serde(rename = "all")]
    All,
    #[serde(rename = "custom")]
    Custom(DaySpan),
}

/// 用户选的起止日期，两头都算在内
#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(try_from = "RawSpan")]
pub struct DaySpan {
    from: NaiveDate,
    to: NaiveDate,
}

#[derive(Deserialize)]
struct RawSpan {
    from: String,
    to: String,
}

/// 趋势图每天一格，再长就没法看，也避免手滑输成公元 2 年
const MAX_SPAN_DAYS: i64 = 3660;

impl TryFrom<RawSpan> for DaySpan {
    type Error = anyhow::Error;

    fn try_from(raw: RawSpan) -> Result<Self> {
        let day = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").with_context(|| format!("日期不合法：{s}"));
        let (from, to) = (day(&raw.from)?, day(&raw.to)?);
        ensure!(from <= to, "开始日期不能晚于结束日期");
        ensure!((to - from).num_days() < MAX_SPAN_DAYS, "日期范围太长，最多 10 年");
        Ok(Self { from, to })
    }
}

#[derive(Deserialize, Clone, Debug)]
pub struct Filter {
    pub agent: Option<String>,
    pub seat: Option<String>,
    pub range: Range,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct Sum {
    pub requests: i64,
    pub input: i64,
    pub cache_read: i64,
    pub cache_write_short: i64,
    pub cache_write_long: i64,
    pub output: i64,
    pub subagent_output: i64,
    pub total: i64,
    pub cost: f64,
    /// 没有公开单价、未计入费用的 token
    pub unpriced: i64,
}

/// 趋势图的一格。键是 `agent/model`，和模型排行用同一套颜色
#[derive(Serialize, Clone, Debug, Default)]
pub struct Bucket {
    pub key: String,
    pub models: BTreeMap<String, Sum>,
    /// 只有测到耗时的模型才有
    pub speeds: BTreeMap<String, f64>,
}

#[derive(Serialize, Clone, Debug)]
pub struct Speed {
    /// 没有可靠计时的是 None，不拿别的数字顶替
    pub tok_per_sec: Option<f64>,
    /// 耗时里含首字等待，真实速度只会更快
    pub is_lower_bound: bool,
    pub avg_duration_sec: Option<f64>,
    pub timed_samples: i64,
}

#[derive(Serialize, Clone, Debug)]
pub struct ModelSpeed {
    pub agent: String,
    pub model: String,
    pub requests: i64,
    #[serde(flatten)]
    pub speed: Speed,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct HeatDay {
    pub day: String,
    pub tokens: i64,
    pub requests: i64,
    pub cost: f64,
}

#[derive(Serialize, Clone, Debug)]
pub struct Group {
    pub agent: String,
    pub name: String,
    pub sum: Sum,
    pub priced: bool,
}

#[derive(Serialize, Clone, Debug)]
pub struct Dashboard {
    pub totals: Sum,
    pub sessions: i64,
    pub hit_rate: Option<f64>,
    pub granularity: &'static str,
    pub series: Vec<Bucket>,
    pub speed: Speed,
    pub speeds: Vec<ModelSpeed>,
    pub models: Vec<Group>,
    pub agents: Vec<Group>,
    pub seats: Vec<Group>,
    pub first_day: Option<String>,
    pub last_scan: Option<i64>,
    pub prices_checked_at: String,
}

#[derive(Serialize, Clone, Debug)]
pub struct ActiveWindow {
    pub label: &'static str,
    pub requests: i64,
    pub sessions: i64,
    pub total: i64,
    pub output: i64,
}

struct Row {
    day: String,
    hour: u32,
    agent: String,
    seat: String,
    model: String,
    long: bool,
    requests: i64,
    tokens: Tokens,
    subagent_output: i64,
}

impl Sum {
    fn add(&mut self, row: &Row, cost: Option<f64>) {
        self.merge(row.requests, &row.tokens, row.subagent_output, cost);
    }

    pub(super) fn merge(&mut self, requests: i64, t: &Tokens, subagent_output: i64, cost: Option<f64>) {
        self.requests += requests;
        self.input += t.input;
        self.cache_read += t.cache_read;
        self.cache_write_short += t.cache_write_short;
        self.cache_write_long += t.cache_write_long;
        self.output += t.output;
        self.subagent_output += subagent_output;
        self.total += t.total();
        match cost {
            Some(c) => self.cost += c,
            None => self.unpriced += t.total(),
        }
    }
}

/// 计时样本的合计。速度按“总输出 ÷ 总耗时”算，长回复权重更大，不被零碎样本带偏
#[derive(Clone, Copy, Debug, Default)]
struct Timed {
    samples: i64,
    output: i64,
    ms: i64,
}

impl Timed {
    fn add(&mut self, other: Timed) {
        self.samples += other.samples;
        self.output += other.output;
        self.ms += other.ms;
    }

    fn tok_per_sec(&self) -> Option<f64> {
        (self.ms > 0).then(|| self.output as f64 * 1000.0 / self.ms as f64)
    }

    fn speed(&self) -> Speed {
        Speed {
            tok_per_sec: self.tok_per_sec(),
            is_lower_bound: self.samples > 0,
            avg_duration_sec: (self.samples > 0).then(|| self.ms as f64 / 1000.0 / self.samples as f64),
            timed_samples: self.samples,
        }
    }
}

struct TimedRow {
    day: String,
    hour: u32,
    model: (String, String),
    timed: Timed,
}

impl Range {
    /// 只看一天时按小时画
    fn hourly(self) -> bool {
        match self {
            Range::Today => true,
            Range::Custom(span) => span.from == span.to,
            Range::Week | Range::Month | Range::All => false,
        }
    }

    fn bucket(self, day: &str, hour: u32) -> String {
        if self.hourly() { format!("{hour:02}:00") } else { day.to_string() }
    }

    fn since(self, today: NaiveDate) -> Option<NaiveDate> {
        match self {
            Range::Today => Some(today),
            Range::Week => today.checked_sub_days(Days::new(6)),
            Range::Month => today.checked_sub_days(Days::new(29)),
            Range::All => None,
            Range::Custom(span) => Some(span.from),
        }
    }

    /// 只有自定义范围会在今天之前结束
    fn until(self) -> Option<NaiveDate> {
        match self {
            Range::Custom(span) => Some(span.to),
            Range::Today | Range::Week | Range::Month | Range::All => None,
        }
    }
}

fn conditions(filter: &Filter) -> (String, Vec<String>) {
    let mut sql = String::from("1=1");
    let mut args = vec![];
    let since = filter.range.since(Local::now().date_naive()).map(|d| d.to_string());
    let until = filter.range.until().map(|d| d.to_string());
    for (clause, value) in [("day >= ?", &since), ("day <= ?", &until), ("agent = ?", &filter.agent), ("seat = ?", &filter.seat)] {
        if let Some(v) = value {
            sql.push_str(" AND ");
            sql.push_str(clause);
            args.push(v.clone());
        }
    }
    (sql, args)
}

fn rows(store: &Store, filter: &Filter) -> Result<Vec<Row>> {
    let (cond, args) = conditions(filter);
    let conn = store.lock();
    let mut stmt = conn.prepare(&format!(
        "SELECT day,hour,agent,seat,model,long,requests,input,cache_read,cache_write_short,cache_write_long,output,subagent_output
         FROM usage_hourly WHERE {cond} ORDER BY day,hour"
    ))?;
    let rows = stmt.query_map(params_from_iter(args), |r| {
        Ok(Row {
            day: r.get(0)?,
            hour: r.get(1)?,
            agent: r.get(2)?,
            seat: r.get(3)?,
            model: r.get(4)?,
            long: r.get(5)?,
            requests: r.get(6)?,
            tokens: Tokens {
                input: r.get(7)?,
                cache_read: r.get(8)?,
                cache_write_short: r.get(9)?,
                cache_write_long: r.get(10)?,
                output: r.get(11)?,
            },
            subagent_output: r.get(12)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn timed_rows(store: &Store, filter: &Filter) -> Result<Vec<TimedRow>> {
    let (cond, args) = conditions(filter);
    let conn = store.lock();
    let mut stmt = conn.prepare(&format!(
        "SELECT day,hour,agent,model,count(*),sum(output),sum(duration_ms)
         FROM usage_timings JOIN usage_events USING(key)
         WHERE tool_calls <= 1 AND duration_ms > 0 AND output >= {} AND {cond}
         GROUP BY day,hour,agent,model",
        StepTiming::MIN_OUTPUT
    ))?;
    let rows = stmt.query_map(params_from_iter(args), |r| {
        Ok(TimedRow {
            day: r.get(0)?,
            hour: r.get(1)?,
            model: (r.get(2)?, r.get(3)?),
            timed: Timed { samples: r.get(4)?, output: r.get(5)?, ms: r.get(6)? },
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// 最近 53 周每天的用量，从某个周一开始到今天，没有用量的日子补 0
pub fn heatmap(store: &Store, prices: &PriceTable, agent: Option<&str>) -> Result<Vec<HeatDay>> {
    let today = Local::now().date_naive();
    let monday = today - Days::new(today.weekday().num_days_from_monday().into());
    let start = monday - Days::new(52 * 7);
    let mut days: BTreeMap<String, HeatDay> = start
        .iter_days()
        .take_while(|d| *d <= today)
        .map(|d| (d.to_string(), HeatDay { day: d.to_string(), tokens: 0, requests: 0, cost: 0.0 }))
        .collect();
    let conn = store.lock();
    let mut stmt = conn.prepare(
        "SELECT day,model,long,sum(requests),sum(input),sum(cache_read),sum(cache_write_short),sum(cache_write_long),sum(output)
         FROM usage_hourly WHERE day >= ?1 AND (?2 IS NULL OR agent = ?2) GROUP BY day,model,long",
    )?;
    let mut rows = stmt.query(rusqlite::params![start.to_string(), agent])?;
    while let Some(r) = rows.next()? {
        let Some(day) = days.get_mut(&r.get::<_, String>(0)?) else { continue };
        let tokens = Tokens {
            input: r.get(4)?,
            cache_read: r.get(5)?,
            cache_write_short: r.get(6)?,
            cache_write_long: r.get(7)?,
            output: r.get(8)?,
        };
        day.tokens += tokens.total();
        day.requests += r.get::<_, i64>(3)?;
        day.cost += prices.cost(&r.get::<_, String>(1)?, r.get(2)?, &tokens).unwrap_or(0.0);
    }
    Ok(days.into_values().collect())
}

pub fn dashboard(store: &Store, prices: &PriceTable, filter: &Filter) -> Result<Dashboard> {
    let rows = rows(store, filter)?;
    let mut totals = Sum::default();
    let mut series: BTreeMap<String, Bucket> =
        empty_buckets(filter.range, rows.first().map(|r| r.day.as_str())).into_iter().map(|k| (k, Bucket::default())).collect();
    let mut models: BTreeMap<(String, String), Sum> = BTreeMap::new();
    let mut agents: BTreeMap<String, Sum> = BTreeMap::new();
    let mut seats: BTreeMap<(String, String), Sum> = BTreeMap::new();
    for row in &rows {
        let cost = prices.cost(&row.model, row.long, &row.tokens);
        let bucket = series.entry(filter.range.bucket(&row.day, row.hour)).or_default();
        totals.add(row, cost);
        bucket.models.entry(format!("{}/{}", row.agent, row.model)).or_default().add(row, cost);
        models.entry((row.agent.clone(), row.model.clone())).or_default().add(row, cost);
        agents.entry(row.agent.clone()).or_default().add(row, cost);
        seats.entry((row.agent.clone(), row.seat.clone())).or_default().add(row, cost);
    }
    let mut timed = Timed::default();
    let mut timed_models: BTreeMap<(String, String), Timed> = BTreeMap::new();
    let mut timed_buckets: BTreeMap<(String, String), Timed> = BTreeMap::new();
    for row in timed_rows(store, filter)? {
        let (agent, model) = &row.model;
        timed_buckets.entry((filter.range.bucket(&row.day, row.hour), format!("{agent}/{model}"))).or_default().add(row.timed);
        timed_models.entry(row.model).or_default().add(row.timed);
        timed.add(row.timed);
    }
    for ((bucket, model), t) in timed_buckets {
        if let Some(speed) = t.tok_per_sec() {
            series.entry(bucket).or_default().speeds.insert(model, speed);
        }
    }
    let mut speeds: Vec<ModelSpeed> = models
        .iter()
        .map(|(key, sum)| ModelSpeed {
            agent: key.0.clone(),
            model: key.1.clone(),
            requests: sum.requests,
            speed: timed_models.get(key).copied().unwrap_or_default().speed(),
        })
        .collect();
    speeds.sort_by(|a, b| b.speed.tok_per_sec.unwrap_or(0.0).total_cmp(&a.speed.tok_per_sec.unwrap_or(0.0)));
    let (cond, args) = conditions(filter);
    let sessions = store.lock().query_row(
        &format!("SELECT count(DISTINCT session) FROM usage_events WHERE {cond}"),
        params_from_iter(args),
        |r| r.get(0),
    )?;
    let prompt = totals.total - totals.output;
    let group = |agent: String, name: String, sum: Sum| Group { priced: sum.unpriced == 0, agent, name, sum };
    let sorted = |mut v: Vec<Group>| {
        v.sort_by_key(|g| std::cmp::Reverse(g.sum.total));
        v
    };
    Ok(Dashboard {
        hit_rate: (prompt > 0).then(|| totals.cache_read as f64 / prompt as f64),
        first_day: rows.first().map(|r| r.day.clone()),
        totals,
        sessions,
        granularity: if filter.range.hourly() { "hour" } else { "day" },
        series: series.into_iter().map(|(key, b)| Bucket { key, ..b }).collect(),
        speed: timed.speed(),
        speeds,
        models: sorted(models.into_iter().map(|((a, m), s)| group(a, m, s)).collect()),
        agents: sorted(agents.into_iter().map(|(a, s)| group(a.clone(), a, s)).collect()),
        seats: sorted(seats.into_iter().map(|((a, seat), s)| group(a, seat, s)).collect()),
        last_scan: store.meta("last_scan").and_then(|s| s.parse().ok()),
        prices_checked_at: prices.checked_at.clone(),
    })
}

/// 没有用量的时段也要占位，趋势图才不会把空档挤掉
fn empty_buckets(range: Range, first_day: Option<&str>) -> Vec<String> {
    if range.hourly() {
        return (0..24).map(|h| format!("{h:02}:00")).collect();
    }
    let today = Local::now().date_naive();
    let since = range.since(today).or_else(|| first_day?.parse().ok()).unwrap_or(today);
    let until = range.until().unwrap_or(today);
    since.iter_days().take_while(|d| *d <= until).map(|d| d.to_string()).collect()
}

/// 最近 5 小时 / 7 天的本机用量。只说明“用了多少”，推不出官方额度百分比。
pub fn active_windows(store: &Store, agent: &str, seat: &str) -> Result<Vec<ActiveWindow>> {
    let now = chrono::Utc::now().timestamp_millis();
    let conn = store.lock();
    let mut stmt = conn.prepare_cached(
        "SELECT count(*), count(DISTINCT session),
                coalesce(sum(input+cache_read+cache_write_short+cache_write_long+output),0), coalesce(sum(output),0)
         FROM usage_events WHERE ts >= ?1 AND agent=?2 AND seat=?3",
    )?;
    [("近 5 小时", 5), ("近 7 天", 7 * 24)]
        .into_iter()
        .map(|(label, hours)| {
            let since = now - hours * 3_600_000;
            Ok(stmt.query_row(rusqlite::params![since, agent, seat], |r| {
                Ok(ActiveWindow { label, requests: r.get(0)?, sessions: r.get(1)?, total: r.get(2)?, output: r.get(3)? })
            })?)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    const DAY_MS: i64 = 86_400_000;

    struct Fixture {
        _dir: tempfile::TempDir,
        store: Store,
        prices: PriceTable,
    }

    /// (键, 模型, 时间, 输出, 计时)；计时是 (耗时毫秒, 工具数)
    type Event<'a> = (&'a str, &'a str, i64, i64, Option<(i64, u32)>);

    impl Fixture {
        fn new(events: &[Event]) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let store = super::super::store::tests::open(dir.path());
            {
                let conn = store.lock();
                for (key, model, ts, output, timing) in events {
                    let (day, hour) = super::super::store::local_day_hour(*ts).unwrap();
                    conn.execute(
                        "INSERT INTO usage_events VALUES(?1,'claude','default',?2,?3,?4,?5,'s',0,0,100,0,0,0,?6)",
                        rusqlite::params![key, model, ts, day, hour, output],
                    )
                    .unwrap();
                    conn.execute("INSERT OR IGNORE INTO dirty_days VALUES(?1)", [day]).unwrap();
                    if let Some((ms, tools)) = timing {
                        conn.execute("INSERT INTO usage_timings VALUES(?1,?2,?3)", rusqlite::params![key, ms, tools]).unwrap();
                    }
                }
            }
            store.rollup().unwrap();
            Self { _dir: dir, store, prices: PriceTable::load(Path::new("/nonexistent")) }
        }

        fn dashboard(&self, range: Range) -> Dashboard {
            dashboard(&self.store, &self.prices, &Filter { agent: None, seat: None, range }).unwrap()
        }
    }

    fn now() -> i64 {
        chrono::Utc::now().timestamp_millis()
    }

    #[test]
    fn 速度按总输出除总耗时_并行工具和短输出不参与_没样本就是空() {
        let f = Fixture::new(&[
            ("a", "fast", now(), 1000, Some((10_000, 0))),
            ("b", "fast", now(), 5000, Some((20_000, 1))),
            ("c", "fast", now(), 9000, Some((1_000, 2))),
            ("d", "fast", now(), 999, Some((1_000, 1))),
            ("e", "untimed", now(), 5000, None),
        ]);
        let d = f.dashboard(Range::Today);
        assert_eq!((d.speed.tok_per_sec, d.speed.timed_samples, d.speed.is_lower_bound), (Some(200.0), 2, true));
        let got: Vec<_> = d.speeds.iter().map(|s| (s.model.as_str(), s.requests, s.speed.tok_per_sec, s.speed.avg_duration_sec)).collect();
        assert_eq!(got, [("fast", 4, Some(200.0), Some(15.0)), ("untimed", 1, None, None)]);
        assert!(!d.speeds[1].speed.is_lower_bound);
        let timed: Vec<_> = d.series.iter().filter(|b| !b.speeds.is_empty()).collect();
        assert_eq!(timed.len(), 1);
        assert_eq!(timed[0].speeds["claude/fast"], 200.0);
    }

    #[test]
    fn 今日按小时_其余按天且补齐空档() {
        let f = Fixture::new(&[("a", "m", now(), 10, None), ("b", "m", now() - 120 * DAY_MS, 10, None)]);
        let today = f.dashboard(Range::Today);
        assert_eq!((today.granularity, today.series.len()), ("hour", 24));
        assert_eq!((today.series[0].key.as_str(), today.series[23].key.as_str()), ("00:00", "23:00"));
        assert_eq!(f.dashboard(Range::Week).series.len(), 7);
        let all = f.dashboard(Range::All);
        assert_eq!((all.granularity, all.series.len()), ("day", 121));
    }

    fn custom(from: &str, to: &str) -> Result<Range, serde_json::Error> {
        serde_json::from_value(serde_json::json!({ "custom": { "from": from, "to": to } }))
    }

    #[test]
    fn 自定义单日按小时_多日按天_两头都包含() {
        let at = |s: &str| crate::agents::parse_ts(s).unwrap();
        let noon = |day: &str| {
            let local = day.parse::<NaiveDate>().unwrap().and_hms_opt(12, 0, 0).unwrap().and_local_timezone(Local).unwrap();
            at(&local.to_rfc3339())
        };
        let f = Fixture::new(&[
            ("a", "m", noon("2026-11-30"), 1, None),
            ("b", "m", noon("2026-12-01"), 2, None),
            ("c", "m", noon("2026-12-03"), 4, None),
            ("d", "m", noon("2026-12-04"), 8, None),
        ]);
        let one = f.dashboard(custom("2026-12-01", "2026-12-01").unwrap());
        assert_eq!((one.granularity, one.series.len(), one.totals.output), ("hour", 24, 2));
        assert_eq!(one.series.iter().find(|b| !b.models.is_empty()).unwrap().key, "12:00");
        let span = f.dashboard(custom("2026-12-01", "2026-12-03").unwrap());
        assert_eq!((span.granularity, span.totals.output), ("day", 6));
        let keys: Vec<_> = span.series.iter().map(|b| b.key.as_str()).collect();
        assert_eq!(keys, ["2026-12-01", "2026-12-02", "2026-12-03"]);
    }

    #[test]
    fn 自定义范围拒绝非法日期和颠倒的起止_预设仍是字符串() {
        assert!(custom("2026-02-30", "2026-03-01").is_err());
        assert!(custom("昨天", "2026-03-01").is_err());
        assert!(custom("2026-03-02", "2026-03-01").unwrap_err().to_string().contains("开始日期不能晚于结束日期"));
        assert!(custom("0002-03-02", "2026-03-01").is_err());
        assert_eq!(serde_json::from_str::<Range>("\"7d\"").unwrap(), Range::Week);
    }

    #[test]
    fn 热力图从周一开始覆盖_53_周_更早的不算() {
        let f = Fixture::new(&[
            ("a", "m", now(), 10, None),
            ("b", "m", now(), 20, None),
            ("c", "m", now() - 400 * DAY_MS, 10, None),
        ]);
        let days = heatmap(&f.store, &f.prices, None).unwrap();
        let first: NaiveDate = days[0].day.parse().unwrap();
        assert_eq!(first.weekday(), chrono::Weekday::Mon);
        assert_eq!(days.len().div_ceil(7), 53);
        let last = days.last().unwrap();
        assert_eq!((last.day.clone(), last.tokens, last.requests), (Local::now().date_naive().to_string(), 230, 2));
        assert_eq!(days.iter().map(|d| d.requests).sum::<i64>(), 2);
        assert!(heatmap(&f.store, &f.prices, Some("codex")).unwrap().iter().all(|d| d.tokens == 0));
    }
}
