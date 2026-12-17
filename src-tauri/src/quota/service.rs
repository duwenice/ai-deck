use std::collections::HashSet;
use std::sync::Mutex;

use anyhow::Result;
use serde::Serialize;

use super::snapshot;
use crate::core::{QuotaFetcher, Seat};
use crate::infra::env::Env;
use crate::infra::mask;

/// 连点刷新按钮时不重复打扰上游
const MANUAL_DEBOUNCE_SECS: u64 = 30;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Trigger {
    /// 定时检查和「立即刷新」：遵守该 Agent 的最小间隔；`idle` 表示本机近期没用过它，间隔更长
    Auto { idle: bool },
    /// 卡片上的刷新按钮：只防连点
    Manual,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum RefreshOutcome {
    Updated,
    Failed,
    /// 离上次查询太近
    TooSoon,
    /// 同一个账号正在查
    Running,
    /// 没登录或不支持主动查询
    Unavailable,
}

/// 主动查询额度的唯一入口。和日志扫描各走各的，互不等待。
pub struct QuotaService {
    env: Env,
    running: Mutex<HashSet<String>>,
}

impl QuotaService {
    pub fn new(env: Env) -> Self {
        Self { env, running: Mutex::default() }
    }

    pub fn refresh(&self, fetcher: &dyn QuotaFetcher, seat: &Seat, trigger: Trigger, now: i64) -> Result<RefreshOutcome> {
        if !fetcher.available(&self.env, seat) {
            return Ok(RefreshOutcome::Unavailable);
        }
        let Some(_flight) = Flight::start(&self.running, format!("{}/{}", seat.agent, seat.id)) else {
            return Ok(RefreshOutcome::Running);
        };
        let wait = match trigger {
            Trigger::Auto { idle: false } => fetcher.min_interval().as_secs(),
            Trigger::Auto { idle: true } => fetcher.idle_interval().as_secs(),
            Trigger::Manual => MANUAL_DEBOUNCE_SECS,
        };
        let saved = snapshot::load(&self.env, seat);
        if saved.elapsed(now).is_some_and(|secs| secs < wait) {
            return Ok(RefreshOutcome::TooSoon);
        }
        // 先记下这次尝试：查到一半应用被退出，重开后也不会马上再查
        let saved = saved.attempting(now);
        snapshot::save(&self.env, seat, &saved)?;
        let (next, outcome) = match fetcher.fetch(&self.env, seat) {
            Ok(q) => (saved.succeeded(q), RefreshOutcome::Updated),
            Err(e) => (saved.failed(mask::text(&format!("{e:#}"))), RefreshOutcome::Failed),
        };
        snapshot::save(&self.env, seat, &next)?;
        Ok(outcome)
    }
}

/// 占住一个账号，离开作用域自动放开
struct Flight<'a> {
    running: &'a Mutex<HashSet<String>>,
    key: String,
}

impl<'a> Flight<'a> {
    fn start(running: &'a Mutex<HashSet<String>>, key: String) -> Option<Self> {
        let added = running.lock().unwrap_or_else(|e| e.into_inner()).insert(key.clone());
        added.then_some(Self { running, key })
    }
}

impl Drop for Flight<'_> {
    fn drop(&mut self) {
        self.running.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.key);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Barrier};
    use std::time::Duration;

    use super::*;
    use crate::core::{QuotaObservation, QuotaWindow, DEFAULT_SEAT};

    const AUTO: Trigger = Trigger::Auto { idle: false };

    #[derive(Default)]
    struct Fake {
        calls: AtomicUsize,
        broken: bool,
        gate: Option<(Arc<Barrier>, Arc<Barrier>)>,
    }

    impl QuotaFetcher for Fake {
        fn min_interval(&self) -> Duration {
            Duration::from_secs(600)
        }
        fn idle_interval(&self) -> Duration {
            Duration::from_secs(1800)
        }
        fn available(&self, _env: &Env, _seat: &Seat) -> bool {
            true
        }
        fn fetch(&self, _env: &Env, _seat: &Seat) -> Result<QuotaObservation> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if let Some((entered, leave)) = &self.gate {
                entered.wait();
                leave.wait();
            }
            anyhow::ensure!(!self.broken, "网络不通");
            let w = QuotaWindow { label: "5 小时".into(), used_percent: Some(40.0), ..Default::default() };
            Ok(QuotaObservation { captured_at: 1000, windows: vec![w], plan: None })
        }
    }

    fn fixture() -> (tempfile::TempDir, Env, Seat) {
        let d = tempfile::tempdir().unwrap();
        let env = Env { home: d.path().into(), app_data: d.path().join("data") };
        let seat = Seat { agent: "x".into(), id: DEFAULT_SEAT.into(), name: "x".into(), home: d.path().into(), builtin: true };
        (d, env, seat)
    }

    #[test]
    fn 自动查询隔十分钟_按落盘时间算_重启也有效() {
        let (_d, env, seat) = fixture();
        let fake = Fake::default();
        // 每次都新建 service，等同于应用重启
        let auto = |now| QuotaService::new(env.clone()).refresh(&fake, &seat, AUTO, now).unwrap();
        assert_eq!(auto(1000), RefreshOutcome::Updated);
        assert_eq!(auto(1599), RefreshOutcome::TooSoon);
        assert_eq!(auto(1600), RefreshOutcome::Updated);
        assert_eq!(auto(10), RefreshOutcome::Updated, "系统时间往回拨不会卡死");
        assert_eq!(fake.calls.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn 本机没在用时降到半小时一次() {
        let (_d, env, seat) = fixture();
        let fake = Fake::default();
        let service = QuotaService::new(env);
        let idle = |now| service.refresh(&fake, &seat, Trigger::Auto { idle: true }, now).unwrap();
        assert_eq!((idle(1000), idle(2799), idle(2800)), (RefreshOutcome::Updated, RefreshOutcome::TooSoon, RefreshOutcome::Updated));
        assert_eq!(service.refresh(&fake, &seat, AUTO, 3400).unwrap(), RefreshOutcome::Updated, "重新用起来后恢复十分钟");
    }

    #[test]
    fn 失败保留旧数字_记下原因和时间_照样节流() {
        let (_d, env, seat) = fixture();
        let service = QuotaService::new(env.clone());
        service.refresh(&Fake::default(), &seat, AUTO, 1000).unwrap();
        let broken = Fake { broken: true, ..Fake::default() };
        assert_eq!(service.refresh(&broken, &seat, AUTO, 2000).unwrap(), RefreshOutcome::Failed);
        let saved = snapshot::load(&env, &seat);
        assert_eq!((saved.windows[0].used_percent, saved.captured_at), (Some(40.0), Some(1000)));
        assert_eq!((saved.attempted_at, saved.error.as_deref()), (Some(2000), Some("网络不通")));
        assert_eq!(service.refresh(&broken, &seat, AUTO, 2100).unwrap(), RefreshOutcome::TooSoon);
        service.refresh(&Fake::default(), &seat, AUTO, 3000).unwrap();
        assert_eq!(snapshot::load(&env, &seat).error, None, "成功后清掉旧错误");
    }

    #[test]
    fn 手动刷新只防三十秒内的连点() {
        let (_d, env, seat) = fixture();
        let fake = Fake::default();
        let service = QuotaService::new(env);
        let manual = |now| service.refresh(&fake, &seat, Trigger::Manual, now).unwrap();
        assert_eq!((manual(1000), manual(1029), manual(1030)), (RefreshOutcome::Updated, RefreshOutcome::TooSoon, RefreshOutcome::Updated));
    }

    #[test]
    fn 同一账号同时只查一次() {
        let (_d, env, seat) = fixture();
        let (entered, leave) = (Arc::new(Barrier::new(2)), Arc::new(Barrier::new(2)));
        let fake = Fake { gate: Some((entered.clone(), leave.clone())), ..Fake::default() };
        let service = QuotaService::new(env);
        std::thread::scope(|s| {
            let first = s.spawn(|| service.refresh(&fake, &seat, Trigger::Manual, 1000).unwrap());
            entered.wait();
            assert_eq!(service.refresh(&fake, &seat, Trigger::Manual, 2000).unwrap(), RefreshOutcome::Running);
            leave.wait();
            assert_eq!(first.join().unwrap(), RefreshOutcome::Updated);
        });
        assert_eq!(fake.calls.load(Ordering::SeqCst), 1);
    }
}
