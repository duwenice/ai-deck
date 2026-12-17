//! 把一条条额度采样还原成官方的一个个周期。按官方给的重置时间分，绝不按自然周切。
use crate::core::window_span;
use crate::usage::samples::{Sample, RESET_JITTER};

#[derive(Clone, Debug, PartialEq)]
pub struct Cycle {
    pub start: i64,
    pub resets_at: i64,
    /// 已去掉旧会话写回的数字，按时间排，用量只增不减
    pub samples: Vec<Sample>,
    /// 用量中途变小并从新的低点继续涨：官方上调或重置过额度。`samples` 只含调整之后的
    pub adjusted: bool,
}

/// 不同来源的取整方式不同（19.5 与 20），差一个点以内不算回落
const ROUNDING: f64 = 1.0;
/// 回落之后至少这么多次采样、这么久还在从低点往上涨，才认定是官方调整
const SETTLED_SAMPLES: usize = 3;
const SETTLED_SECS: i64 = 1800;

impl Cycle {
    /// 同一个窗口（组 + 类型）的采样。没用过的周期不返回：官方会让它的重置时间一直往后漂
    pub fn split(samples: Vec<Sample>) -> Vec<Cycle> {
        let (mut used, idle): (Vec<_>, Vec<_>) = samples.into_iter().partition(|s| s.used > 0.0);
        used.sort_by_key(|s| s.resets_at);
        let mut clusters: Vec<Vec<Sample>> = vec![];
        for s in used {
            match clusters.last_mut().filter(|c| c[0].same_cycle(s.resets_at)) {
                Some(cluster) => cluster.push(s),
                None => clusters.push(vec![s]),
            }
        }
        for s in idle {
            if let Some(cluster) = clusters.iter_mut().find(|c| c[0].same_cycle(s.resets_at)) {
                cluster.push(s);
            }
        }
        clusters.into_iter().filter_map(Cycle::of).collect()
    }

    fn of(mut samples: Vec<Sample>) -> Option<Cycle> {
        samples.sort_by_key(|s| s.captured_at);
        let (samples, adjusted) = settle(samples);
        let last = samples.last()?;
        let (resets_at, span) = (last.resets_at, window_span(&last.kind)?);
        Some(Cycle { start: resets_at - span, resets_at, samples, adjusted })
    }

    pub fn used(&self) -> f64 {
        self.samples.iter().map(|s| s.used).fold(0.0, f64::max)
    }

    pub fn last_captured_at(&self) -> i64 {
        self.samples.last().map_or(self.start, |s| s.captured_at)
    }

    pub fn is_open(&self, now: i64) -> bool {
        self.resets_at > now
    }

    /// 只从「额度已用完」的日志里认出来的周期
    pub fn is_replayed(&self) -> bool {
        self.samples.iter().all(Sample::is_limit_hit)
    }

    /// 那一刻之前最近一次采到的用量；还没有采样时为空
    pub fn used_at(&self, at: i64) -> Option<f64> {
        self.samples.iter().rev().find(|s| s.captured_at <= at).map(|s| s.used)
    }
}

/// 去掉回落的采样。额度在一个周期里只会越用越多，变小只有两种可能：
/// - 闲置会话写回自己手里的旧数字：它不会再涨，或者很快又被原来的高位盖过 → 丢掉
/// - 官方上调限额：从低点稳稳往上涨，再没回到原来的高位 → 从低点重新算起
fn settle(samples: Vec<Sample>) -> (Vec<Sample>, bool) {
    let mut kept: Vec<Sample> = vec![];
    let mut peak = f64::MIN;
    for (i, s) in samples.iter().enumerate() {
        if s.used >= peak - ROUNDING {
            peak = peak.max(s.used);
            kept.push(s.clone());
            continue;
        }
        let rest = &samples[i..];
        let recovered = rest.iter().any(|later| later.used >= peak - ROUNDING);
        if !recovered && climbs(rest) {
            return (settle(rest.to_vec()).0, true);
        }
    }
    (kept, false)
}

fn climbs(samples: &[Sample]) -> bool {
    let (Some(first), Some(last)) = (samples.first(), samples.last()) else { return false };
    samples.len() >= SETTLED_SAMPLES
        && last.captured_at - first.captured_at >= SETTLED_SECS
        && last.used > first.used
        && samples.windows(2).all(|pair| pair[1].used >= pair[0].used - ROUNDING)
}

/// 还没重置的那个周期。`reading` 是刚读到的数字，可能来自一个闲置会话
pub fn current(samples: Vec<Sample>, reading: Option<Sample>, now: i64) -> Option<Cycle> {
    let newest = reading.as_ref().map_or(0, |r| r.resets_at);
    let mut all = samples;
    all.extend(reading);
    let cycle = Cycle::split(all).into_iter().rfind(|c| c.is_open(now))?;
    // 刚读到的是更新的周期、只是还没用过，别拿旧周期盖它
    (cycle.resets_at + RESET_JITTER >= newest).then_some(cycle)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::core::{KIND_5H, KIND_WEEKLY};

    pub const WEEK: i64 = 7 * 86400;

    /// 从 0 时刻开始的周窗口
    pub fn weekly(minutes: i64, used: f64) -> Sample {
        Sample { kind: KIND_WEEKLY.into(), resets_at: WEEK, captured_at: minutes * 60, used, ..Default::default() }
    }

    fn of_week(list: &[(i64, f64)]) -> Cycle {
        Cycle::split(list.iter().map(|(minutes, used)| weekly(*minutes, *used)).collect()).remove(0)
    }

    fn used(c: &Cycle) -> Vec<f64> {
        c.samples.iter().map(|s| s.used).collect()
    }

    #[test]
    fn 重置时间抖动合并_不同重置时间分开_没用过的漂移窗口不算() {
        let at = |resets_at, captured_at, used| Sample { resets_at, captured_at, used, ..weekly(0, 0.0) };
        let cycles = Cycle::split(vec![
            at(WEEK + 39, 100, 5.0),
            at(WEEK, 50, 3.0),
            at(WEEK - 500, 10, 0.0),
            at(WEEK + 5000, 60, 0.0),
            at(2 * WEEK, WEEK + 100, 1.0),
        ]);
        assert_eq!(cycles.len(), 2);
        assert_eq!((used(&cycles[0]), cycles[0].start), (vec![0.0, 3.0, 5.0], 39));
        assert_eq!(cycles[1].start, WEEK);
        let five = Cycle::split(vec![Sample { kind: KIND_5H.into(), resets_at: 20_000, ..weekly(1, 5.0) }]);
        assert_eq!(five[0].start, 2_000);
        assert!(Cycle::split(vec![Sample { kind: "30 天".into(), ..weekly(1, 5.0) }]).is_empty());
    }

    #[test]
    fn 闲置会话写回旧数字_丢掉() {
        let back = of_week(&[(0, 20.0), (60, 45.0), (61, 20.0), (62, 45.0), (90, 46.0)]);
        assert_eq!((used(&back), back.adjusted), (vec![20.0, 45.0, 45.0, 46.0], false));
        // 之后没人再用，最后一条停在旧数字上
        let stopped = of_week(&[(0, 20.0), (60, 45.0), (61, 20.0)]);
        assert_eq!((stopped.used(), stopped.adjusted), (45.0, false));
        // 两个闲置会话轮流写
        let two = of_week(&[(0, 45.0), (10, 20.0), (40, 25.0), (70, 20.0), (100, 25.0)]);
        assert_eq!((two.used(), two.adjusted), (45.0, false));
        let rounding = of_week(&[(0, 20.0), (5, 19.5), (10, 21.0)]);
        assert_eq!(used(&rounding), [20.0, 19.5, 21.0], "取整误差不算回落");
    }

    #[test]
    fn 官方中途上调_从新的低点持续上涨才认() {
        let raised = [(0, 50.0), (60, 60.0), (70, 30.0), (90, 31.0), (120, 33.0)];
        let c = of_week(&raised);
        assert_eq!((used(&c), c.adjusted), (vec![30.0, 31.0, 33.0], true));
        let early = of_week(&raised[..4]);
        assert_eq!((early.used(), early.adjusted), (60.0, false), "时间还太短，先按旧数字看");
    }

    #[test]
    fn 当前周期_旧会话读数不覆盖_新周期读数不被旧周期覆盖() {
        let stored = vec![weekly(0, 20.0), weekly(60, 45.0)];
        let now = 3700;
        assert_eq!(current(stored.clone(), Some(weekly(61, 20.0)), now).unwrap().used(), 45.0);
        assert_eq!(current(stored.clone(), None, now).unwrap().used(), 45.0);
        let fresh = Sample { resets_at: WEEK + 7200, ..weekly(61, 0.0) };
        assert!(current(stored.clone(), Some(fresh), now).is_none());
        assert!(current(stored, None, WEEK).is_none(), "已经重置");
    }
}
