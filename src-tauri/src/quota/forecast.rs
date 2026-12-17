//! 按当前节奏，什么时候用完。
use super::cycles::Cycle;
use crate::core::{Forecast, KIND_5H};

/// 用得太少时速度没有代表性，不给倒计时
const MIN_USED: f64 = 10.0;
/// 5 小时窗口看最近一小时的速度
const RECENT: i64 = 3600;
/// 窗口刚开始几分钟时，别把一次大请求外推成全程速度
const MIN_ELAPSED: i64 = 600;

pub fn of(kind: &str, cycle: &Cycle, now: i64) -> Option<Forecast> {
    let used = cycle.used();
    if !(MIN_USED..100.0).contains(&used) || !cycle.is_open(now) {
        return None;
    }
    let (since, before) = baseline(kind, cycle, now);
    let per_sec = (used - before) / (now - since).max(MIN_ELAPSED) as f64;
    if per_sec <= 0.0 {
        return Some(Forecast::Lasts);
    }
    // 速度可以小到浮点误差那么一点点，算出来的秒数会超出整数范围
    let at = now.saturating_add(((100.0 - used) / per_sec) as i64);
    Some(if at < cycle.resets_at { Forecast::RunsOut { at } } else { Forecast::Lasts })
}

/// 从哪一刻、多少用量开始算速度
fn baseline(kind: &str, cycle: &Cycle, now: i64) -> (i64, f64) {
    // 限额中途调过的，只看调整之后
    if let Some(first) = cycle.samples.first().filter(|_| cycle.adjusted) {
        return (first.captured_at, first.used);
    }
    let recent = now - RECENT;
    match cycle.used_at(recent) {
        Some(used) if kind == KIND_5H && recent > cycle.start => (recent, used),
        _ => (cycle.start, 0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::KIND_WEEKLY;
    use crate::quota::cycles::tests::{weekly, WEEK};
    use crate::usage::samples::Sample;

    const SPAN: i64 = 5 * 3600;

    fn five_hour(list: &[(i64, f64)], now_minutes: i64) -> Option<Forecast> {
        let samples = list.iter().map(|(m, used)| Sample { kind: KIND_5H.into(), resets_at: SPAN, ..weekly(*m, *used) }).collect();
        of(KIND_5H, &Cycle::split(samples)[0], now_minutes * 60)
    }

    #[test]
    fn 五小时窗口看最近一小时() {
        // 前两小时 40%，最近一小时又用了 30%：剩下 30% 还要一小时
        assert_eq!(five_hour(&[(60, 20.0), (120, 40.0), (150, 60.0), (180, 70.0)], 180), Some(Forecast::RunsOut { at: 4 * 3600 }));
        // 最近一小时没怎么用
        assert_eq!(five_hour(&[(60, 70.0), (170, 71.0)], 180), Some(Forecast::Lasts));
        assert_eq!(five_hour(&[(60, 70.0)], 180), Some(Forecast::Lasts), "停下来了就不会用完");
        // 窗口开了不到一小时，从窗口开始算
        assert_eq!(five_hour(&[(30, 25.0)], 30), Some(Forecast::RunsOut { at: 2 * 3600 }));
    }

    #[test]
    fn 周窗口看本周期平均速度() {
        let week = |used, hours: i64| of(KIND_WEEKLY, &Cycle::split(vec![weekly(hours * 60, used)])[0], hours * 3600);
        // 30.8 小时用了 19.5%（设计时的真实例子），约 158 小时用完，早于 168 小时的重置
        let Some(Forecast::RunsOut { at }) = week(19.5, 31) else { panic!("应该会提前用完") };
        assert!((155..160).contains(&(at / 3600)) && at < WEEK);
        assert_eq!(week(19.5, 48), Some(Forecast::Lasts));
    }

    #[test]
    fn 涨幅只有浮点误差那么大时_不溢出_当作不会用完() {
        let almost = f64::from_bits(50f64.to_bits() - 1);
        assert_eq!(five_hour(&[(60, almost), (170, 50.0)], 180), Some(Forecast::Lasts));
    }

    #[test]
    fn 用得太少_已经用完_已经重置都不预估() {
        assert_eq!(five_hour(&[(30, 9.9)], 30), None);
        assert_eq!(five_hour(&[(30, 100.0)], 30), None);
        assert_eq!(five_hour(&[(30, 50.0)], 301), None);
    }
}
