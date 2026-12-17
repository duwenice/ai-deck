//! 反推官方限额，并给每个周期贴上「为什么和上次不一样」的标签。
//! 一条原则：样本不够就不给数字，拿不准就不下结论。
use serde::Serialize;

use super::cycles::Cycle;
use crate::core::KIND_WEEKLY;
use crate::usage::consumption::ModelUse;

/// 官方给的多是整数百分比，5% 以下取整误差太大，不推算
const MIN_USED: f64 = 5.0;
/// 5%–15% 误差仍有 ±3%～±10%，只作参考
const SOLID_USED: f64 = 15.0;
/// 周额度和 5 小时额度的比值要用够才稳定
const MIN_SHORT_USED: f64 = 30.0;
const EARLY_RESET: i64 = 6 * 86400;
/// 反推值变化超过这么多才提示
const NOTABLE_CHANGE: f64 = 0.25;
/// 反推值低到同类周期中位数的这个比例以下，说明多半有本机看不到的消耗
const FAR_BELOW: f64 = 0.35;

#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Tag {
    EarlyReset,
    ModelChanged,
    OutsideUsage,
    SmallSample,
    LogReplay,
    Adjusted,
}

/// 周额度相当于多少个 5 小时窗口。不用单价，也不怕漏日志
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct WeekRatio {
    pub short_used: f64,
    pub ratio: f64,
    /// 1 周 ≈ 多少个用满的 5 小时窗口
    pub windows: f64,
}

#[derive(Serialize, Clone, Debug)]
pub struct CycleView {
    pub start: i64,
    /// 实际结束：提前重置的会早于 `resets_at`
    pub end: i64,
    pub resets_at: i64,
    pub last_captured_at: i64,
    pub current: bool,
    pub used: f64,
    /// 从周期开始到最后一次采样的本机消耗
    pub cost: f64,
    pub tokens: i64,
    pub unpriced: i64,
    /// 按消耗反推的 100% 限额；样本不够时为空
    pub limit_usd: Option<f64>,
    pub limit_tokens: Option<i64>,
    pub week_ratio: Option<WeekRatio>,
    /// 花费从高到低
    pub models: Vec<ModelUse>,
    pub plan: Option<String>,
    pub tags: Vec<Tag>,
    /// 反推值相对上一个有效周期的变化
    pub change: Option<f64>,
    /// 排除了已知原因后变化仍然很大
    pub maybe_changed: bool,
}

impl CycleView {
    fn new(cycle: &Cycle, end: i64, models: Vec<ModelUse>, now: i64) -> Self {
        let used = cycle.used();
        let cost = models.iter().fold(0.0, |total, m| total + m.sum.cost);
        let tokens: i64 = models.iter().map(|m| m.sum.total).sum();
        let enough = used >= MIN_USED && tokens > 0;
        let mut tags = vec![];
        if (MIN_USED..SOLID_USED).contains(&used) {
            tags.push(Tag::SmallSample);
        }
        if cycle.is_replayed() {
            tags.push(Tag::LogReplay);
        }
        if cycle.adjusted {
            tags.push(Tag::Adjusted);
        }
        if cycle.samples.iter().any(seen_elsewhere) || (used >= MIN_USED && tokens == 0) {
            tags.push(Tag::OutsideUsage);
        }
        Self {
            start: cycle.start,
            end,
            resets_at: cycle.resets_at,
            last_captured_at: cycle.last_captured_at(),
            current: cycle.is_open(now) && end == cycle.resets_at,
            used,
            cost,
            tokens,
            unpriced: models.iter().map(|m| m.sum.unpriced).sum(),
            limit_usd: (enough && cost > 0.0).then(|| cost / (used / 100.0)),
            limit_tokens: enough.then(|| (tokens as f64 / (used / 100.0)) as i64),
            week_ratio: None,
            models,
            plan: cycle.samples.iter().rev().find_map(|s| s.plan.clone()),
            tags,
            change: None,
            maybe_changed: false,
        }
    }

    fn main_model(&self) -> Option<&str> {
        self.models.first().map(|m| m.model.as_str())
    }

    fn tag(&mut self, tag: Tag) {
        if !self.tags.contains(&tag) {
            self.tags.push(tag);
        }
    }

    fn is_solid(&self) -> bool {
        self.used >= SOLID_USED && self.limit_usd.is_some()
    }
}

/// Claude 会给出周额度里各产品的占比，除 Claude Code 外还有别的就是本机外消耗
fn seen_elsewhere(s: &crate::usage::samples::Sample) -> bool {
    let shares = s.extra.as_ref().and_then(|e| e.get("breakdown")).and_then(|b| b.as_object());
    shares.is_some_and(|b| b.iter().any(|(product, _)| product != "claude_code"))
}

/// 一个窗口的全部周期，按时间从早到晚。`consumed` 查某段时间（秒）的本机用量
pub fn evaluate(kind: &str, cycles: &[Cycle], now: i64, mut consumed: impl FnMut(i64, i64) -> Vec<ModelUse>) -> Vec<CycleView> {
    let mut views: Vec<CycleView> = vec![];
    for (i, cycle) in cycles.iter().enumerate() {
        let next = cycles.get(i + 1).map_or(i64::MAX, |n| n.start);
        let end = cycle.resets_at.min(next.max(cycle.start));
        let mut view = CycleView::new(cycle, end, consumed(cycle.start, cycle.last_captured_at().min(end)), now);
        if kind == KIND_WEEKLY && next.saturating_sub(cycle.start) < EARLY_RESET && view.used < 100.0 {
            view.tag(Tag::EarlyReset);
        }
        views.push(view);
    }
    mark_far_below(&mut views);
    compare(&mut views);
    views
}

/// 同一主力模型里明显偏低的，多半是在别的电脑或网页上也用了
fn mark_far_below(views: &mut [CycleView]) {
    let solid: Vec<(String, f64)> = views.iter().filter(|v| v.is_solid()).filter_map(|v| Some((v.main_model()?.to_string(), v.limit_usd?))).collect();
    for v in views.iter_mut().filter(|v| v.is_solid()) {
        let mut peers: Vec<f64> = solid.iter().filter(|(m, _)| Some(m.as_str()) == v.main_model()).map(|(_, limit)| *limit).collect();
        peers.sort_by(f64::total_cmp);
        if peers.len() >= 3 && v.limit_usd.is_some_and(|limit| limit < peers[peers.len() / 2] * FAR_BELOW) {
            v.tag(Tag::OutsideUsage);
        }
    }
}

/// 和上一个有效周期比。换了模型、样本太小时变化不说明限额变了，只有都排除后才提示
fn compare(views: &mut [CycleView]) {
    let mut previous: Option<usize> = None;
    for i in 0..views.len() {
        let Some(limit) = views[i].limit_usd else { continue };
        if let Some(p) = previous {
            let (before, after) = (&views[p], &views[i]);
            let change = before.limit_usd.map(|b| limit / b - 1.0);
            let same_model = before.main_model() == after.main_model();
            let notable = same_model && before.is_solid() && after.is_solid() && change.is_some_and(|c| c.abs() > NOTABLE_CHANGE);
            let view = &mut views[i];
            (view.change, view.maybe_changed) = (change, notable);
            if !same_model {
                view.tag(Tag::ModelChanged);
            }
        }
        previous = Some(i);
    }
}

/// 给每个周周期补上它里面各个 5 小时窗口的用量合计
pub fn relate(weekly: &mut [CycleView], five_hour: &[CycleView]) {
    for week in weekly {
        let inside = five_hour.iter().filter(|s| (week.start..week.end).contains(&s.start));
        let short_used: f64 = inside.map(|s| s.used).sum();
        if week.used >= SOLID_USED && short_used >= MIN_SHORT_USED {
            week.week_ratio = Some(WeekRatio { short_used, ratio: week.used / short_used, windows: short_used / week.used });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::KIND_5H;
    use crate::quota::cycles::tests::{weekly, WEEK};
    use crate::usage::query::Sum;
    use crate::usage::samples::Sample;

    const DAY: i64 = 86400;

    fn used_by(model: &str, cost: f64) -> Vec<ModelUse> {
        vec![ModelUse { model: model.into(), sum: Sum { cost, total: 1000, ..Default::default() } }]
    }

    /// (周期开始的天数, 用量, 模型, 花费)
    fn weeks(list: &[(i64, f64, &str, f64)]) -> Vec<CycleView> {
        let samples = list.iter().map(|(day, used, ..)| Sample { resets_at: day * DAY + WEEK, captured_at: day * DAY + 3600, ..weekly(0, *used) });
        let cycles = Cycle::split(samples.collect());
        evaluate(KIND_WEEKLY, &cycles, 1000 * DAY, |from, _| {
            let (_, _, model, cost) = list.iter().find(|w| w.0 * DAY == from).unwrap();
            used_by(model, *cost)
        })
    }

    #[test]
    fn 不足百分之五不推算_十五以下标样本小() {
        let v = weeks(&[(0, 4.0, "a", 10.0), (7, 5.0, "a", 10.0), (14, 14.9, "a", 10.0), (21, 20.0, "a", 10.0)]);
        assert_eq!(v.iter().map(|v| v.limit_usd.map(|x| x.round())).collect::<Vec<_>>(), [None, Some(200.0), Some(67.0), Some(50.0)]);
        assert_eq!((v[0].limit_tokens, v[3].limit_tokens), (None, Some(5000)));
        let small: Vec<_> = v.iter().map(|v| v.tags.contains(&Tag::SmallSample)).collect();
        assert_eq!(small, [false, true, true, false]);
    }

    #[test]
    fn 间隔不到六天且没用满才算提前重置() {
        let early = |list| weeks(list).iter().map(|v| v.tags.contains(&Tag::EarlyReset)).collect::<Vec<_>>();
        assert_eq!(early(&[(0, 30.0, "a", 1.0), (2, 40.0, "a", 1.0), (9, 40.0, "a", 1.0)]), [true, false, false]);
        assert_eq!(early(&[(0, 100.0, "a", 1.0), (2, 40.0, "a", 1.0)]), [false, false]);
        let v = weeks(&[(0, 30.0, "a", 1.0), (2, 40.0, "a", 1.0)]);
        assert_eq!((v[0].end, v[1].end), (2 * DAY, 2 * DAY + WEEK), "提前重置的周期到下一个开始为止");
    }

    #[test]
    fn 换模型只打标签_不提示限额变化() {
        let v = weeks(&[(0, 50.0, "sol", 50.0), (7, 50.0, "astra", 30.0), (14, 50.0, "astra", 50.0), (21, 50.0, "astra", 52.0)]);
        assert_eq!(v.iter().map(|v| v.tags.contains(&Tag::ModelChanged)).collect::<Vec<_>>(), [false, true, false, false]);
        assert_eq!(v.iter().map(|v| v.maybe_changed).collect::<Vec<_>>(), [false, false, true, false]);
        assert!((v[1].change.unwrap() + 0.4).abs() < 1e-9 && v[0].change.is_none());
    }

    #[test]
    fn 样本小的周期不触发提示_没法推算的不参与比较() {
        let v = weeks(&[(0, 50.0, "a", 50.0), (7, 2.0, "b", 1.0), (14, 10.0, "a", 30.0), (21, 50.0, "a", 50.0)]);
        assert!(v.iter().all(|v| !v.maybe_changed && !v.tags.contains(&Tag::ModelChanged)));
        assert_eq!((v[1].change, v[2].change.map(|c| c.round())), (None, Some(2.0)));
    }

    #[test]
    fn 本机外消耗_看产品占比_也看反推值是否离谱() {
        let outside = |v: &[CycleView]| v.iter().map(|v| v.tags.contains(&Tag::OutsideUsage)).collect::<Vec<_>>();
        let v = weeks(&[(0, 50.0, "a", 50.0), (7, 50.0, "a", 60.0), (14, 98.0, "a", 0.2)]);
        assert_eq!(outside(&v), [false, false, true]);
        let shares = |extra| {
            let s = Sample { extra: Some(extra), ..weekly(60, 20.0) };
            outside(&evaluate(KIND_WEEKLY, &Cycle::split(vec![s]), 0, |_, _| used_by("a", 1.0)))[0]
        };
        assert!(shares(serde_json::json!({"breakdown": {"claude_code": 90, "chat": 10}})));
        assert!(!shares(serde_json::json!({"breakdown": {"claude_code": 100}})));
    }

    #[test]
    fn 撞顶日志认出的周期标日志回溯() {
        let s = Sample { extra: Some(serde_json::json!({"source": "limit_hit"})), ..weekly(60, 100.0) };
        let v = evaluate(KIND_WEEKLY, &Cycle::split(vec![s]), 0, |_, _| used_by("a", 150.0));
        assert_eq!((v[0].tags.as_slice(), v[0].limit_usd), ([Tag::LogReplay].as_slice(), Some(150.0)));
    }

    #[test]
    fn 一周相当于几个五小时窗口() {
        let short = |start: i64, used: f64| Sample { kind: KIND_5H.into(), resets_at: start + 5 * 3600, captured_at: start + 60, ..weekly(0, used) };
        let five = |list: &[(i64, f64)]| evaluate(KIND_5H, &Cycle::split(list.iter().map(|(s, u)| short(*s, *u)).collect()), 0, |_, _| vec![]);
        let mut week = weeks(&[(0, 30.0, "a", 1.0), (7, 10.0, "a", 1.0), (14, 30.0, "a", 1.0)]);
        relate(&mut week, &five(&[(DAY, 90.0), (2 * DAY, 100.0), (8 * DAY, 80.0), (15 * DAY, 20.0)]));
        let r = week[0].week_ratio.as_ref().unwrap();
        assert!((r.ratio - 30.0 / 190.0).abs() < 1e-9 && (r.windows - 190.0 / 30.0).abs() < 1e-9);
        assert_eq!((&week[1].week_ratio, &week[2].week_ratio), (&None, &None), "周用量或 5 小时用量不够都不给");
    }
}
