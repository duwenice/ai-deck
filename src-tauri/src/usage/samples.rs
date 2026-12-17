//! 额度采样：每个窗口的百分比随时间怎么变。只存官方给的数字，金额查询时现算。
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde_json::Value;

use super::store::Store;
use crate::core::{QuotaObservation, QuotaWindow};

/// 同一个窗口每次返回的重置时间会抖几十秒，差在这以内算同一个周期
pub const RESET_JITTER: i64 = 600;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    /// 通用额度为空串
    pub group: String,
    pub kind: String,
    pub resets_at: i64,
    pub captured_at: i64,
    pub used: f64,
    pub plan: Option<String>,
    pub extra: Option<Value>,
}

impl Sample {
    /// 没给百分比或重置时间的窗口归不进任何周期，不存
    pub fn of(window: &QuotaWindow, captured_at: i64, plan: Option<&str>) -> Option<Self> {
        Some(Self {
            group: window.group.clone().unwrap_or_default(),
            kind: window.kind.clone().unwrap_or_else(|| window.label.clone()),
            resets_at: window.resets_at.filter(|t| *t > captured_at)?,
            captured_at,
            used: window.used_percent?,
            plan: plan.map(Into::into),
            extra: window.extra.clone(),
        })
    }

    pub fn same_cycle(&self, resets_at: i64) -> bool {
        (self.resets_at - resets_at).abs() <= RESET_JITTER
    }

    /// 来自日志里「额度已用完」的提示，而不是官方给的百分比
    pub fn is_limit_hit(&self) -> bool {
        self.extra.as_ref().and_then(|e| e.get("source")).and_then(Value::as_str) == Some(LIMIT_HIT)
    }

    fn read(r: &Row) -> rusqlite::Result<Self> {
        Ok(Self {
            group: r.get(0)?,
            kind: r.get(1)?,
            resets_at: r.get(2)?,
            captured_at: r.get(3)?,
            used: r.get(4)?,
            plan: r.get(5)?,
            extra: r.get::<_, Option<String>>(6)?.and_then(|s| serde_json::from_str(&s).ok()),
        })
    }
}

pub const LIMIT_HIT: &str = "limit_hit";

const COLUMNS: &str = "grp,kind,resets_at,captured_at,used_percent,plan,extra_json";

/// 和同周期里上一条一样就不写。日志会乱序到达，所以「上一条」按采样时间找，不按写入顺序
pub(super) fn record(conn: &Connection, agent: &str, seat: &str, seen: &QuotaObservation) -> Result<usize> {
    let mut previous = conn.prepare_cached(
        "SELECT used_percent,extra_json FROM quota_samples
         WHERE agent=?1 AND seat=?2 AND grp=?3 AND kind=?4 AND resets_at BETWEEN ?5 AND ?6 AND captured_at <= ?7
         ORDER BY captured_at DESC LIMIT 1",
    )?;
    let mut insert = conn.prepare_cached("INSERT INTO quota_samples VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)")?;
    let mut added = 0;
    for s in seen.windows.iter().filter_map(|w| Sample::of(w, seen.captured_at, seen.plan.as_deref())) {
        let extra = s.extra.as_ref().map(Value::to_string);
        let last = previous
            .query_row(
                params![agent, seat, s.group, s.kind, s.resets_at - RESET_JITTER, s.resets_at + RESET_JITTER, s.captured_at],
                |r| Ok((r.get::<_, f64>(0)?, r.get::<_, Option<String>>(1)?)),
            )
            .optional()?;
        if last != Some((s.used, extra.clone())) {
            added += insert.execute(params![agent, seat, s.group, s.kind, s.resets_at, s.captured_at, s.used, s.plan, extra])?;
        }
    }
    Ok(added)
}

impl Store {
    pub fn record_quota(&self, agent: &str, seat: &str, seen: &[QuotaObservation]) -> Result<usize> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let added = seen.iter().map(|q| record(&tx, agent, seat, q)).sum::<Result<usize>>()?;
        tx.commit()?;
        Ok(added)
    }

    pub fn quota_samples(&self, agent: &str, seat: &str) -> Result<Vec<Sample>> {
        self.samples_since(agent, seat, 0)
    }

    /// 还没到重置时间的窗口
    pub fn open_samples(&self, agent: &str, seat: &str, now: i64) -> Result<Vec<Sample>> {
        self.samples_since(agent, seat, now)
    }

    fn samples_since(&self, agent: &str, seat: &str, resets_after: i64) -> Result<Vec<Sample>> {
        let conn = self.lock();
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT {COLUMNS} FROM quota_samples WHERE agent=?1 AND seat=?2 AND resets_at > ?3 ORDER BY captured_at, rowid"
        ))?;
        let rows = stmt.query_map(params![agent, seat, resets_after], Sample::read)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{KIND_5H, KIND_WEEKLY};

    fn seen(captured_at: i64, used: f64, resets_at: i64) -> QuotaObservation {
        let w = QuotaWindow { label: "7 天".into(), used_percent: Some(used), resets_at: Some(resets_at), kind: Some(KIND_WEEKLY.into()), ..Default::default() };
        QuotaObservation { captured_at, windows: vec![w], plan: None }
    }

    fn store() -> (tempfile::TempDir, Store) {
        let d = tempfile::tempdir().unwrap();
        let store = super::super::store::tests::open(d.path());
        (d, store)
    }

    #[test]
    fn 数值没变不写_重置时间抖动算同一周期_换周期照写() {
        let (_d, store) = store();
        let record = |q| store.record_quota("claude", "default", &[q]).unwrap();
        assert_eq!(record(seen(100, 20.0, 100_000)), 1);
        assert_eq!(record(seen(160, 20.0, 100_039)), 0, "抖动 39 秒");
        assert_eq!(record(seen(220, 21.0, 99_500)), 1);
        assert_eq!(record(seen(280, 21.0, 100_601 + 600)), 1, "超出容差就是新周期");
        assert_eq!(store.quota_samples("claude", "default").unwrap().len(), 3);
        assert!(store.quota_samples("codex", "default").unwrap().is_empty());
    }

    #[test]
    fn 旁证变了也写_乱序到达时和它前面那条比() {
        let (_d, store) = store();
        let mut q = seen(300, 20.0, 100_000);
        assert_eq!(store.record_quota("claude", "default", &[q.clone()]).unwrap(), 1);
        q.captured_at = 400;
        q.windows[0].extra = Some(serde_json::json!({"breakdown": {"chat": 5}}));
        assert_eq!(store.record_quota("claude", "default", &[q]).unwrap(), 1);
        // 比已有的都早，前面没有可比的
        assert_eq!(store.record_quota("claude", "default", &[seen(200, 20.0, 100_000)]).unwrap(), 1);
        let times: Vec<_> = store.quota_samples("claude", "default").unwrap().iter().map(|s| s.captured_at).collect();
        assert_eq!(times, [200, 300, 400]);
    }

    #[test]
    fn 缺数字_缺重置时间_已过期的窗口都不存() {
        let (_d, store) = store();
        let window = |used_percent, resets_at| QuotaWindow { label: "5 小时".into(), used_percent, resets_at, kind: Some(KIND_5H.into()), ..Default::default() };
        let q = QuotaObservation { captured_at: 500, windows: vec![window(None, Some(900)), window(Some(1.0), None), window(Some(1.0), Some(499))], plan: None };
        assert_eq!(store.record_quota("claude", "default", &[q]).unwrap(), 0);
    }
}
