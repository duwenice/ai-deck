//! 某段精确时间里的本机用量：按模型、按项目、按会话。
//! 额度周期常从 09:36 这样的时刻开始，所以直接查明细，不用整点汇总表。
use std::collections::{BTreeMap, HashMap};

use anyhow::Result;
use rusqlite::{params, Row};
use serde::Serialize;

use super::pricing::PriceTable;
use super::query::Sum;
use super::store::Store;
use crate::core::Tokens;

/// 查哪个账号、哪段时间（秒，两头都含）、哪些模型
pub struct Scope<'a> {
    pub agent: &'a str,
    pub seat: &'a str,
    pub from: i64,
    pub to: i64,
    pub counts: &'a dyn Fn(&str) -> bool,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct ModelUse {
    pub model: String,
    pub sum: Sum,
}

const TOKEN_SUMS: &str =
    "count(*),sum(input),sum(cache_read),sum(cache_write_short),sum(cache_write_long),sum(output),sum(CASE WHEN subagent THEN output ELSE 0 END)";

struct Usage {
    requests: i64,
    tokens: Tokens,
    subagent_output: i64,
}

impl Usage {
    fn read(r: &Row, at: usize) -> rusqlite::Result<Self> {
        Ok(Self {
            requests: r.get(at)?,
            tokens: Tokens {
                input: r.get(at + 1)?,
                cache_read: r.get(at + 2)?,
                cache_write_short: r.get(at + 3)?,
                cache_write_long: r.get(at + 4)?,
                output: r.get(at + 5)?,
            },
            subagent_output: r.get(at + 6)?,
        })
    }

    fn add_to(&self, sum: &mut Sum, cost: Option<f64>) {
        sum.merge(self.requests, &self.tokens, self.subagent_output, cost);
    }
}

/// 同一个模型的不同推理强度单价相同，合成一个，否则换个强度也会被当成换模型
fn canonical(prices: &PriceTable, model: &str) -> String {
    prices.find(model).map_or_else(|| model.to_string(), |p| p.id.clone())
}

fn by_cost(a: &Sum, b: &Sum) -> std::cmp::Ordering {
    b.cost.total_cmp(&a.cost).then(b.total.cmp(&a.total))
}

/// 花费从高到低
pub fn by_model(store: &Store, prices: &PriceTable, scope: &Scope) -> Result<Vec<ModelUse>> {
    let conn = store.lock();
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT model,long,{TOKEN_SUMS} FROM usage_events WHERE agent=?1 AND seat=?2 AND ts BETWEEN ?3 AND ?4 GROUP BY model,long"
    ))?;
    let mut rows = stmt.query(params![scope.agent, scope.seat, scope.from * 1000, scope.to * 1000])?;
    let mut models: BTreeMap<String, Sum> = BTreeMap::new();
    while let Some(r) = rows.next()? {
        let model: String = r.get(0)?;
        if (scope.counts)(&model) {
            let usage = Usage::read(r, 2)?;
            usage.add_to(models.entry(canonical(prices, &model)).or_default(), prices.cost(&model, r.get(1)?, &usage.tokens));
        }
    }
    let mut out: Vec<_> = models.into_iter().map(|(model, sum)| ModelUse { model, sum }).collect();
    out.sort_by(|a, b| by_cost(&a.sum, &b.sum));
    Ok(out)
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct WorktreeUse {
    /// 主工作区为空
    pub name: String,
    pub sessions: usize,
    pub sum: Sum,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct RepoUse {
    /// 认不出目录的会话归在空名下
    pub repo: String,
    pub sessions: usize,
    pub sum: Sum,
    pub worktrees: Vec<WorktreeUse>,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct SessionUse {
    pub session: String,
    pub repo: String,
    pub worktree: String,
    pub main_model: String,
    /// 平均每次请求带多少上下文
    pub avg_context: i64,
    pub hit_rate: Option<f64>,
    pub first_at: i64,
    pub last_at: i64,
    pub sum: Sum,
    #[serde(skip)]
    models: HashMap<String, f64>,
}

impl SessionUse {
    /// 查完一个会话的全部模型后才能算的几项
    fn finish(&mut self) {
        let prompt = self.sum.total - self.sum.output;
        self.avg_context = prompt / self.sum.requests.max(1);
        self.hit_rate = (prompt > 0).then(|| self.sum.cache_read as f64 / prompt as f64);
        let main = self.models.drain().max_by(|a, b| a.1.total_cmp(&b.1).then_with(|| b.0.cmp(&a.0)));
        self.main_model = main.map(|(m, _)| m).unwrap_or_default();
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct Attribution {
    pub total: Sum,
    pub session_count: usize,
    pub repos: Vec<RepoUse>,
    pub sessions: Vec<SessionUse>,
}

const TOP_SESSIONS: usize = 10;

pub fn attribution(store: &Store, prices: &PriceTable, scope: &Scope) -> Result<Attribution> {
    let mut sessions: BTreeMap<String, SessionUse> = BTreeMap::new();
    let mut total = Sum::default();
    {
        let conn = store.lock();
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT e.session,coalesce(p.repo,''),coalesce(p.worktree,''),e.model,e.long,min(e.ts)/1000,max(e.ts)/1000,{TOKEN_SUMS}
             FROM usage_events e LEFT JOIN session_projects p ON p.agent=e.agent AND p.seat=e.seat AND p.session=e.session
             WHERE e.agent=?1 AND e.seat=?2 AND e.ts BETWEEN ?3 AND ?4 GROUP BY e.session,e.model,e.long"
        ))?;
        let mut rows = stmt.query(params![scope.agent, scope.seat, scope.from * 1000, scope.to * 1000])?;
        while let Some(r) = rows.next()? {
            let model: String = r.get(3)?;
            if !(scope.counts)(&model) {
                continue;
            }
            let id: String = r.get(0)?;
            let (first_at, last_at): (i64, i64) = (r.get(5)?, r.get(6)?);
            let usage = Usage::read(r, 7)?;
            let cost = prices.cost(&model, r.get(4)?, &usage.tokens);
            let s = sessions.entry(id.clone()).or_insert_with(|| SessionUse { session: id, first_at, last_at, ..Default::default() });
            (s.repo, s.worktree) = (r.get(1)?, r.get(2)?);
            (s.first_at, s.last_at) = (s.first_at.min(first_at), s.last_at.max(last_at));
            // 没有单价的模型按 Token 排，给一个极小的权重，只在全都没有单价时起作用
            *s.models.entry(canonical(prices, &model)).or_default() += cost.unwrap_or(usage.tokens.total() as f64 * 1e-15);
            usage.add_to(&mut s.sum, cost);
            usage.add_to(&mut total, cost);
        }
    }
    let mut sessions: Vec<_> = sessions.into_values().collect();
    sessions.iter_mut().for_each(SessionUse::finish);
    sessions.sort_by(|a, b| by_cost(&a.sum, &b.sum));
    let (repos, session_count) = (repos(&sessions), sessions.len());
    sessions.truncate(TOP_SESSIONS);
    Ok(Attribution { total, session_count, repos, sessions })
}

impl Sum {
    fn plus(&mut self, o: &Sum) {
        self.requests += o.requests;
        self.input += o.input;
        self.cache_read += o.cache_read;
        self.cache_write_short += o.cache_write_short;
        self.cache_write_long += o.cache_write_long;
        self.output += o.output;
        self.subagent_output += o.subagent_output;
        self.total += o.total;
        self.cost += o.cost;
        self.unpriced += o.unpriced;
    }
}

fn repos(sessions: &[SessionUse]) -> Vec<RepoUse> {
    let mut repos: BTreeMap<&str, RepoUse> = BTreeMap::new();
    for s in sessions {
        let repo = repos.entry(&s.repo).or_insert_with(|| RepoUse { repo: s.repo.clone(), ..Default::default() });
        repo.sessions += 1;
        repo.sum.plus(&s.sum);
        let tree = match repo.worktrees.iter().position(|w| w.name == s.worktree) {
            Some(i) => &mut repo.worktrees[i],
            None => {
                repo.worktrees.push(WorktreeUse { name: s.worktree.clone(), ..Default::default() });
                repo.worktrees.last_mut().expect("刚加进去")
            }
        };
        tree.sessions += 1;
        tree.sum.plus(&s.sum);
    }
    let mut out: Vec<_> = repos.into_values().collect();
    out.iter_mut().for_each(|r| r.worktrees.sort_by(|a, b| by_cost(&a.sum, &b.sum)));
    out.sort_by(|a, b| by_cost(&a.sum, &b.sum));
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::usage::projects::Project;
    use crate::usage::store::SessionProject;
    use std::path::Path;

    /// 每条用量 100 万输入、`output` 输出
    pub fn event(store: &Store, agent: &str, session: &str, model: &str, at: i64, output: i64) {
        let key = format!("{agent}:{session}:{model}:{at}");
        let (day, hour) = crate::usage::store::local_day_hour(at * 1000).unwrap();
        store
            .lock()
            .execute(
                "INSERT INTO usage_events VALUES(?1,?2,'default',?3,?4,?5,?6,?7,0,0,1000000,0,0,0,?8)",
                params![key, agent, model, at * 1000, day, hour, session, output],
            )
            .unwrap();
    }

    pub fn prices() -> PriceTable {
        PriceTable::load(Path::new("/nonexistent"))
    }

    #[test]
    fn 按精确时间取_排除不占额度的模型_不同推理强度合并() {
        let d = tempfile::tempdir().unwrap();
        let store = crate::usage::store::tests::open(d.path());
        for (model, at) in [("gpt-6.2-sol", 99), ("gpt-6.2-sol", 100), ("gpt-6.2-sol-high", 200), ("deepseek-v4-flash", 150), ("gpt-6.2-sol", 201)] {
            event(&store, "codex", "s", model, at, 0);
        }
        let counts = |m: &str| m.starts_with("gpt");
        let got = by_model(&store, &prices(), &Scope { agent: "codex", seat: "default", from: 100, to: 200, counts: &counts }).unwrap();
        assert_eq!(got.iter().map(|m| (m.model.as_str(), m.sum.requests)).collect::<Vec<_>>(), [("gpt-6.2-sol", 2)]);
    }

    #[test]
    fn 同仓库的工作树合并成一行_会话按花费排() {
        let d = tempfile::tempdir().unwrap();
        let store = crate::usage::store::tests::open(d.path());
        for (session, output) in [("main", 0), ("tree", 1_000_000), ("other", 0), ("lost", 0)] {
            event(&store, "claude", session, "claude-opus-5-5", 100, output);
        }
        let assign = |session: &str, repo: &str, worktree: &str| {
            let project = Project { repo: repo.into(), worktree: worktree.into() };
            store.assign_projects("claude", "default", &[SessionProject { session: session.into(), project, inferred: false }]).unwrap();
        };
        assign("main", "server", "");
        assign("tree", "server", "feature-2");
        assign("other", "web", "");
        let got = attribution(&store, &prices(), &Scope { agent: "claude", seat: "default", from: 0, to: 1000, counts: &|_| true }).unwrap();
        assert_eq!((got.repos[0].repo.as_str(), got.repos[0].sessions, got.repos.len()), ("server", 2, 3));
        assert_eq!(got.repos[0].worktrees.iter().map(|w| w.name.as_str()).collect::<Vec<_>>(), ["feature-2", ""]);
        assert!(got.repos.iter().any(|r| r.repo.is_empty()), "认不出目录的也要列出来");
        let top = &got.sessions[0];
        assert_eq!((top.session.as_str(), top.main_model.as_str(), top.avg_context, top.hit_rate), ("tree", "claude-opus-5-5", 1_000_000, Some(0.0)));
        assert!((got.total.cost - got.repos.iter().map(|r| r.sum.cost).sum::<f64>()).abs() < 1e-9);
    }
}
