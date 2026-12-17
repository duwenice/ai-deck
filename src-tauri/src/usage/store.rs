use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

use anyhow::{Context, Result};
use chrono::{Local, TimeZone, Timelike};
use rusqlite::{params, Connection};
use serde_json::Value;

use super::pricing::PriceTable;
use super::projects::{locate, Project, TEMPORARY};
use super::samples;
use crate::core::registry::AgentRegistry;
use crate::core::{QuotaObservation, SessionOrigin, StepTiming, UsageEvent};
use crate::infra::env::Env;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS log_files(
  path TEXT PRIMARY KEY, agent TEXT NOT NULL, seat TEXT NOT NULL,
  size INTEGER NOT NULL, mtime_ns INTEGER NOT NULL, offset INTEGER NOT NULL,
  head TEXT NOT NULL, state TEXT NOT NULL
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS usage_events(
  key TEXT PRIMARY KEY, agent TEXT NOT NULL, seat TEXT NOT NULL, model TEXT NOT NULL,
  ts INTEGER NOT NULL, day TEXT NOT NULL, hour INTEGER NOT NULL, session TEXT NOT NULL,
  subagent INTEGER NOT NULL, long INTEGER NOT NULL,
  input INTEGER NOT NULL, cache_read INTEGER NOT NULL, cache_write_short INTEGER NOT NULL,
  cache_write_long INTEGER NOT NULL, output INTEGER NOT NULL
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS idx_events_day ON usage_events(day, agent, seat);
DROP INDEX IF EXISTS idx_events_ts;
CREATE INDEX IF NOT EXISTS idx_events_seat_ts ON usage_events(agent, seat, ts);
CREATE TABLE IF NOT EXISTS usage_hourly(
  day TEXT NOT NULL, hour INTEGER NOT NULL, agent TEXT NOT NULL, seat TEXT NOT NULL,
  model TEXT NOT NULL, long INTEGER NOT NULL, requests INTEGER NOT NULL,
  input INTEGER NOT NULL, cache_read INTEGER NOT NULL, cache_write_short INTEGER NOT NULL,
  cache_write_long INTEGER NOT NULL, output INTEGER NOT NULL, subagent_output INTEGER NOT NULL,
  PRIMARY KEY(day, hour, agent, seat, model, long)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS usage_timings(
  key TEXT PRIMARY KEY, duration_ms INTEGER NOT NULL, tool_calls INTEGER NOT NULL
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS dirty_days(day TEXT PRIMARY KEY) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS quota_observations(
  agent TEXT NOT NULL, seat TEXT NOT NULL, captured_at INTEGER NOT NULL, data TEXT NOT NULL,
  PRIMARY KEY(agent, seat)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS quota_samples(
  agent TEXT NOT NULL, seat TEXT NOT NULL, grp TEXT NOT NULL, kind TEXT NOT NULL,
  resets_at INTEGER NOT NULL, captured_at INTEGER NOT NULL, used_percent REAL NOT NULL,
  plan TEXT, extra_json TEXT
);
CREATE INDEX IF NOT EXISTS idx_quota_samples ON quota_samples(agent, seat, grp, kind, resets_at, captured_at);
CREATE TABLE IF NOT EXISTS session_projects(
  agent TEXT NOT NULL, seat TEXT NOT NULL, session TEXT NOT NULL,
  repo TEXT NOT NULL, worktree TEXT NOT NULL, updated_at INTEGER NOT NULL,
  PRIMARY KEY(agent, seat, session)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
";

/// 解析器开始从日志里多取一种数据时 +1：旧库会把日志从头重读一遍补齐，用量按去重键不会重复计
/// 2：保留全部额度记录、撞到限额的时刻和会话所在目录
const PARSER_VERSION: i64 = 2;
/// 库结构和内容的版本，写在 `user_version`。不用重读日志的一次性修正也在这里 +1
/// 3：早先按随机目录名记的临时目录会话归到一起
const DATA_VERSION: i64 = 3;

#[derive(Clone, Debug, PartialEq)]
pub struct FileMark {
    pub size: u64,
    pub mtime_ns: i64,
    pub offset: u64,
    /// 文件开头一小段的指纹，用来发现“同名文件被整份重写”
    pub head: String,
    pub state: Value,
}

/// 一个文件本次扫描的产出。事件和偏移在同一事务里提交，中途退出不会漏也不会重。
pub struct FileBatch {
    pub path: String,
    pub agent: String,
    pub seat: String,
    pub mark: FileMark,
    pub events: Vec<UsageEvent>,
    pub timings: Vec<StepTiming>,
    pub quota: Vec<QuotaObservation>,
    pub projects: Vec<SessionProject>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SessionProject {
    pub session: String,
    pub project: Project,
    pub inferred: bool,
}

impl SessionProject {
    pub fn of(env: &Env, origin: SessionOrigin) -> Self {
        Self { project: locate(&env.home, &origin.cwd), session: origin.session, inferred: origin.inferred }
    }
}

pub struct Store {
    pub(super) conn: Mutex<Connection>,
}

impl Store {
    pub fn open(env: &Env, registry: &AgentRegistry) -> Result<Self> {
        std::fs::create_dir_all(&env.app_data)?;
        let path = env.app_data.join("usage.db");
        let mut conn = Connection::open(&path).with_context(|| format!("打开 {} 失败", path.display()))?;
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA busy_timeout=5000;")?;
        conn.execute_batch(SCHEMA)?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version < DATA_VERSION {
            let tx = conn.transaction()?;
            if version < PARSER_VERSION {
                // 有些日志已经被 Agent 清理，重读也读不到了，它们属于哪个项目只剩路径这一条线索
                keep_origins(&tx, env, registry)?;
                tx.execute_batch("DELETE FROM log_files;")?;
            }
            merge_temporary(&tx, env, registry)?;
            tx.execute_batch(&format!("PRAGMA user_version={DATA_VERSION};"))?;
            tx.commit()?;
        }
        Ok(Self { conn: Mutex::new(conn) })
    }

    pub(super) fn lock(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn marks(&self) -> Result<HashMap<String, FileMark>> {
        let conn = self.lock();
        let mut stmt = conn.prepare("SELECT path,size,mtime_ns,offset,head,state FROM log_files")?;
        let rows = stmt.query_map([], |r| {
            let state: String = r.get(5)?;
            let mark = FileMark {
                size: r.get::<_, i64>(1)? as u64,
                mtime_ns: r.get(2)?,
                offset: r.get::<_, i64>(3)? as u64,
                head: r.get(4)?,
                state: serde_json::from_str(&state).unwrap_or_default(),
            };
            Ok((r.get(0)?, mark))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn save(&self, batch: &[FileBatch], prices: &PriceTable) -> Result<usize> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let mut changed = 0;
        {
            // 同一次响应会分多行、跨文件出现；极少数后写的行 output 更大，取最大的那条
            let mut insert = tx.prepare_cached(
                "INSERT INTO usage_events VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)
                 ON CONFLICT(key) DO UPDATE SET input=excluded.input, cache_read=excluded.cache_read,
                   cache_write_short=excluded.cache_write_short, cache_write_long=excluded.cache_write_long,
                   output=excluded.output, long=excluded.long
                 WHERE excluded.output > usage_events.output",
            )?;
            // 会话被复制时历史会带着新时间戳重放，取更长的那次
            let mut timing = tx.prepare_cached(
                "INSERT INTO usage_timings VALUES(?1,?2,?3)
                 ON CONFLICT(key) DO UPDATE SET duration_ms=max(duration_ms,excluded.duration_ms),
                   tool_calls=max(tool_calls,excluded.tool_calls)",
            )?;
            let mut dirty = tx.prepare_cached("INSERT OR IGNORE INTO dirty_days VALUES(?1)")?;
            let mut mark = tx.prepare_cached("INSERT OR REPLACE INTO log_files VALUES(?1,?2,?3,?4,?5,?6,?7,?8)")?;
            let mut quota = tx.prepare_cached(
                "INSERT INTO quota_observations VALUES(?1,?2,?3,?4)
                 ON CONFLICT(agent,seat) DO UPDATE SET captured_at=excluded.captured_at, data=excluded.data
                 WHERE excluded.captured_at >= quota_observations.captured_at",
            )?;
            for file in batch {
                for e in &file.events {
                    let Some((day, hour)) = local_day_hour(e.ts_ms) else { continue };
                    let t = &e.tokens;
                    let n = insert.execute(params![
                        e.key, file.agent, file.seat, e.model, e.ts_ms, day, hour, e.session, e.subagent,
                        prices.is_long(&e.model, t.prompt()),
                        t.input, t.cache_read, t.cache_write_short, t.cache_write_long, t.output
                    ])?;
                    if n > 0 {
                        changed += n;
                        // 重复行可能落在另一天，聚合按库里那条的日期重算，两天都标脏没有坏处
                        dirty.execute([&day])?;
                    }
                }
                for t in &file.timings {
                    timing.execute(params![t.key, t.duration_ms, t.tool_calls])?;
                }
                if let Some(q) = file.quota.last() {
                    quota.execute(params![file.agent, file.seat, q.captured_at, serde_json::to_string(q)?])?;
                }
                for q in &file.quota {
                    samples::record(&tx, &file.agent, &file.seat, q)?;
                }
                assign(&tx, &file.agent, &file.seat, &file.projects)?;
                let m = &file.mark;
                mark.execute(params![
                    file.path, file.agent, file.seat, m.size as i64, m.mtime_ns, m.offset as i64, m.head, m.state.to_string()
                ])?;
            }
        }
        tx.commit()?;
        Ok(changed)
    }

    pub fn assign_projects(&self, agent: &str, seat: &str, projects: &[SessionProject]) -> Result<()> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        assign(&tx, agent, seat, projects)?;
        tx.commit()?;
        Ok(())
    }

    /// 本机最近一次用量的时间（秒）
    pub fn last_activity(&self, agent: &str, seat: &str) -> Option<i64> {
        self.lock()
            .query_row("SELECT max(ts)/1000 FROM usage_events WHERE agent=?1 AND seat=?2", [agent, seat], |r| r.get(0))
            .ok()
            .flatten()
    }

    /// 重算有变化的日期。标记存在库里，上次中断留下的也会在这里补上。
    pub fn rollup(&self) -> Result<()> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        tx.execute_batch(
            "DELETE FROM usage_hourly WHERE day IN (SELECT day FROM dirty_days);
             INSERT INTO usage_hourly
               SELECT day,hour,agent,seat,model,long,count(*),sum(input),sum(cache_read),sum(cache_write_short),
                      sum(cache_write_long),sum(output),sum(CASE WHEN subagent THEN output ELSE 0 END)
               FROM usage_events WHERE day IN (SELECT day FROM dirty_days)
               GROUP BY day,hour,agent,seat,model,long;
             DELETE FROM dirty_days;",
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn quota_observation(&self, agent: &str, seat: &str) -> Option<QuotaObservation> {
        self.lock()
            .query_row("SELECT data FROM quota_observations WHERE agent=?1 AND seat=?2", [agent, seat], |r| r.get::<_, String>(0))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.lock().execute("INSERT OR REPLACE INTO meta VALUES(?1,?2)", [key, value])?;
        Ok(())
    }

    pub fn meta(&self, key: &str) -> Option<String> {
        self.lock().query_row("SELECT value FROM meta WHERE key=?1", [key], |r| r.get(0)).ok()
    }
}

/// 推断出来的归属，用 0 时刻标记，日后读到确切目录就换掉
const INFERRED_AT: i64 = 0;

/// 一个会话归到它最先落脚的仓库；一开始不在仓库里的，进了仓库再改归属
fn assign(conn: &Connection, agent: &str, seat: &str, projects: &[SessionProject]) -> Result<()> {
    let mut upsert = conn.prepare_cached(
        "INSERT INTO session_projects VALUES(?1,?2,?3,?4,?5,?6)
         ON CONFLICT(agent,seat,session) DO UPDATE SET repo=excluded.repo, worktree=excluded.worktree, updated_at=excluded.updated_at
         WHERE excluded.updated_at > 0
           AND (session_projects.updated_at = 0 OR session_projects.repo LIKE '~%' OR session_projects.repo LIKE '/%' OR session_projects.repo = ?7)",
    )?;
    let now = chrono::Utc::now().timestamp();
    for p in projects.iter().filter(|p| !p.session.is_empty()) {
        let at = if p.inferred { INFERRED_AT } else { now };
        upsert.execute(params![agent, seat, p.session, p.project.repo, p.project.worktree, at, TEMPORARY])?;
    }
    Ok(())
}

fn keep_origins(conn: &Connection, env: &Env, registry: &AgentRegistry) -> Result<()> {
    let mut stmt = conn.prepare("SELECT agent,seat,path FROM log_files")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?;
    for row in rows {
        let (agent, seat, path) = row?;
        let collector = registry.get(&agent).ok().and_then(|a| a.usage());
        let origin = collector.and_then(|c| c.origin_of_log(env, Path::new(&path)));
        if let Some(origin) = origin {
            assign(conn, &agent, &seat, &[SessionProject::of(env, origin)])?;
        }
    }
    Ok(())
}

/// 目录删掉后库里只剩随机名，认不出是临时目录，要回会话索引里查原来的路径
fn merge_temporary(conn: &Connection, env: &Env, registry: &AgentRegistry) -> Result<()> {
    let mut merge = conn.prepare("UPDATE session_projects SET repo=?1, worktree='' WHERE agent=?2 AND session=?3")?;
    for agent in registry.iter() {
        let Some(collector) = agent.usage() else { continue };
        let origins = collector.session_origins(env, &agent.seats().default_seat(env));
        for p in origins.into_iter().map(|o| SessionProject::of(env, o)).filter(|p| p.project.repo == TEMPORARY) {
            merge.execute([TEMPORARY, agent.info().id, &p.session])?;
        }
    }
    let mut paths = conn.prepare("SELECT DISTINCT repo FROM session_projects WHERE repo LIKE '/%'")?;
    let shown = paths.query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    for path in shown.iter().filter(|p| locate(&env.home, Path::new(p)).repo == TEMPORARY) {
        conn.execute("UPDATE session_projects SET repo=?1, worktree='' WHERE repo=?2", [TEMPORARY, path])?;
    }
    Ok(())
}

pub fn local_day_hour(ts_ms: i64) -> Option<(String, u32)> {
    day_hour_in(&Local, ts_ms)
}

fn day_hour_in<Tz: TimeZone>(tz: &Tz, ts_ms: i64) -> Option<(String, u32)>
where
    Tz::Offset: std::fmt::Display,
{
    let t = tz.timestamp_millis_opt(ts_ms).single()?;
    Some((t.format("%Y-%m-%d").to_string(), t.hour()))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn env(dir: &Path) -> Env {
        Env { home: dir.into(), app_data: dir.join("data") }
    }

    pub fn open(dir: &Path) -> Store {
        Store::open(&env(dir), &AgentRegistry::builtin()).unwrap()
    }

    fn count(s: &Store, table: &str) -> i64 {
        s.lock().query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn 旧库升级后日志从头重读_已有用量保留() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(dir.path());
        store
            .lock()
            .execute_batch(
                "INSERT INTO log_files VALUES('a','claude','default',1,1,1,'h','null');
                 INSERT INTO usage_events VALUES('k','claude','default','m',0,'2026-01-01',0,'s',0,0,1,0,0,0,1);
                 PRAGMA user_version=0;",
            )
            .unwrap();
        drop(store);
        let store = open(dir.path());
        assert_eq!((count(&store, "log_files"), count(&store, "usage_events")), (0, 1));
        store.lock().execute_batch("INSERT INTO log_files VALUES('a','claude','default',1,1,1,'h','null')").unwrap();
        drop(store);
        assert_eq!(count(&open(dir.path()), "log_files"), 1);
    }

    #[test]
    fn 重读日志时用新解析结果替换同一时刻的旧读数_更早的不覆盖() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(dir.path());
        let prices = PriceTable::load(Path::new("/nonexistent"));
        let save = |captured_at: i64, kind: Option<&str>| {
            let window = crate::core::QuotaWindow { label: "7 天".into(), kind: kind.map(Into::into), ..Default::default() };
            let quota = vec![QuotaObservation { captured_at, windows: vec![window], plan: None }];
            let mark = FileMark { size: 1, mtime_ns: 1, offset: 1, head: "h".into(), state: Default::default() };
            let batch = FileBatch { path: "a".into(), agent: "codex".into(), seat: "default".into(), mark, events: vec![], timings: vec![], quota, projects: vec![] };
            store.save(&[batch], &prices).unwrap();
            store.quota_observation("codex", "default").unwrap().windows[0].kind.clone()
        };
        assert_eq!(save(10, None), None);
        assert_eq!(save(10, Some("weekly")).as_deref(), Some("weekly"));
        assert_eq!(save(9, None).as_deref(), Some("weekly"));
    }

    fn projects(s: &Store) -> Vec<(String, String, String)> {
        let conn = s.lock();
        let mut stmt = conn.prepare("SELECT session,repo,worktree FROM session_projects ORDER BY session").unwrap();
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
        rows.map(|r| r.unwrap()).collect()
    }

    #[test]
    fn 升级清空日志进度前_先从旧路径留住会话归属() {
        let dir = tempfile::tempdir().unwrap();
        let home = std::fs::canonicalize(dir.path()).unwrap();
        std::fs::create_dir_all(home.join("orca/workspaces/demo-repo/feature-2")).unwrap();
        let store = open(&home);
        let encode = |p: &str| home.join(p).display().to_string().replace(|c: char| !c.is_ascii_alphanumeric(), "-");
        let log = |p: &str, rest: &str| format!("{}/.claude/projects/{}/{rest}", home.display(), encode(p));
        for path in [
            log("orca/workspaces/demo-repo/feature-2", "s1.jsonl"),
            log("orca/workspaces/demo-repo/removed-tree", "s2/subagents/agent-1.jsonl"),
        ] {
            store.lock().execute("INSERT INTO log_files VALUES(?1,'claude','default',1,1,1,'h','null')", [path]).unwrap();
        }
        store.lock().execute_batch("PRAGMA user_version=1;").unwrap();
        drop(store);
        let store = open(&home);
        assert_eq!(count(&store, "log_files"), 0);
        let row = |s: &str, w: &str| (s.to_string(), "demo-repo".to_string(), w.to_string());
        assert_eq!(projects(&store), [row("s1", "feature-2"), row("s2", "removed-tree")]);
    }

    #[test]
    fn 升级时把早先按随机名记的临时目录归到一起_不重读日志() {
        let dir = tempfile::tempdir().unwrap();
        let index = dir.path().join(".gemini/antigravity-cli/conversation_summaries.db");
        std::fs::create_dir_all(index.parent().unwrap()).unwrap();
        Connection::open(&index)
            .unwrap()
            .execute_batch(
                r#"CREATE TABLE conversation_summaries(conversation_id TEXT, workspace_uris TEXT NOT NULL);
                   INSERT INTO conversation_summaries VALUES('a','["file:///private/var/folders/7y/T/run-xkal32"]'),('b','["file:///w/run-real"]');"#,
            )
            .unwrap();
        let store = open(dir.path());
        store
            .lock()
            .execute_batch(
                "INSERT INTO log_files VALUES('a','antigravity','default',1,1,1,'h','null');
                 INSERT INTO session_projects VALUES('antigravity','default','a','run-xkal32','',9),('antigravity','default','b','run-real','',9),
                   ('claude','default','c','/private/tmp','',9),('claude','default','d','/opt/x','',9);
                 PRAGMA user_version=2;",
            )
            .unwrap();
        drop(store);
        let store = open(dir.path());
        assert_eq!(projects(&store).iter().map(|p| p.1.as_str()).collect::<Vec<_>>(), [TEMPORARY, "run-real", TEMPORARY, "/opt/x"]);
        assert_eq!(count(&store, "log_files"), 1);
    }

    #[test]
    fn 确切目录顶掉推断的_进了仓库顶掉散目录_之后不再变() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(dir.path());
        let set = |repo: &str, inferred: bool| {
            let project = Project { repo: repo.into(), worktree: String::new() };
            store.assign_projects("claude", "default", &[SessionProject { session: "s".into(), project, inferred }]).unwrap();
            projects(&store)[0].1.clone()
        };
        assert_eq!(set("guess", true), "guess");
        assert_eq!(set("~/Documents/git", false), "~/Documents/git");
        assert_eq!(set("guess", true), "~/Documents/git");
        assert_eq!(set(TEMPORARY, false), TEMPORARY);
        assert_eq!(set("repo-a", false), "repo-a");
        assert_eq!(set("repo-b", false), "repo-a");
    }

    #[test]
    fn utc_时间戳按本地时区归到正确日期() {
        let ts = crate::agents::parse_ts("2026-12-15T16:30:00.000Z").unwrap();
        let beijing = chrono::FixedOffset::east_opt(8 * 3600).unwrap();
        assert_eq!(day_hour_in(&beijing, ts), Some(("2026-12-16".into(), 0)));
        assert_eq!(day_hour_in(&chrono::Utc, ts), Some(("2026-12-15".into(), 16)));
    }
}
