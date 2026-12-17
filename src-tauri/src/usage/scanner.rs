use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Instant;

use anyhow::Result;
use serde::Serialize;

use super::pricing::PriceTable;
use super::store::{FileBatch, FileMark, SessionProject, Store};
use crate::core::registry::AgentRegistry;
use crate::core::{ParseOutput, Seat, UsageCollector};
use crate::infra::env::Env;

const BATCH: usize = 64;
const HEAD_BYTES: u64 = 256;

#[derive(Serialize, Clone, Debug, Default)]
pub struct ScanProgress {
    pub done: usize,
    pub total: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct ScanReport {
    pub files: usize,
    pub changed_files: usize,
    pub new_events: usize,
    pub bytes_read: u64,
    pub elapsed_ms: u64,
    pub errors: Vec<String>,
}

struct Job<'a> {
    env: &'a Env,
    agent: &'static str,
    seat: &'a str,
    collector: &'a dyn UsageCollector,
    path: PathBuf,
    size: u64,
    mtime_ns: i64,
    mark: Option<FileMark>,
}

pub fn scan(
    env: &Env,
    registry: &AgentRegistry,
    seats: &[Seat],
    store: &Store,
    prices: &PriceTable,
    progress: &(dyn Fn(ScanProgress) + Sync),
) -> Result<ScanReport> {
    let started = Instant::now();
    let mut report = ScanReport::default();
    let jobs = plan_jobs(env, registry, seats, store.marks()?, &mut report);
    let total = ScanProgress { total: jobs.len(), bytes_total: jobs.iter().map(Job::pending_bytes).sum(), ..Default::default() };
    progress(total.clone());

    let next = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    let (send, recv) = mpsc::sync_channel::<(String, u64, Result<FileBatch>)>(BATCH);
    std::thread::scope(|scope| -> Result<()> {
        for _ in 0..workers {
            let (send, jobs, next) = (send.clone(), &jobs, &next);
            scope.spawn(move || {
                while let Some(job) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    // 单个文件的意外不能拖垮整次扫描
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job.read()))
                        .unwrap_or_else(|_| Err(anyhow::anyhow!("解析时异常")));
                    if send.send((job.path.display().to_string(), job.pending_bytes(), result)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(send);
        let mut batch = Vec::with_capacity(BATCH);
        let mut now = total;
        for (path, bytes, result) in recv {
            now.done += 1;
            now.bytes_done += bytes;
            match result {
                Ok(file) => batch.push(file),
                Err(e) => report.errors.push(format!("{path}：{e:#}")),
            }
            if batch.len() == BATCH {
                report.new_events += store.save(&batch, prices)?;
                batch.clear();
            }
            progress(now.clone());
        }
        report.new_events += store.save(&batch, prices)?;
        report.bytes_read = now.bytes_done;
        Ok(())
    })?;
    store.rollup()?;
    for seat in seats {
        let Some(collector) = registry.get(&seat.agent).ok().and_then(|a| a.usage()) else { continue };
        let found: Vec<_> = collector.session_origins(env, seat).into_iter().map(|o| SessionProject::of(env, o)).collect();
        store.assign_projects(&seat.agent, &seat.id, &found)?;
    }
    report.changed_files = jobs.len();
    report.elapsed_ms = started.elapsed().as_millis() as u64;
    store.set_meta("last_scan", &chrono::Utc::now().timestamp().to_string())?;
    Ok(report)
}

fn plan_jobs<'a>(
    env: &'a Env,
    registry: &'a AgentRegistry,
    seats: &'a [Seat],
    mut marks: HashMap<String, FileMark>,
    report: &mut ScanReport,
) -> Vec<Job<'a>> {
    let mut jobs = vec![];
    for agent in registry.iter() {
        let Some(collector) = agent.usage() else { continue };
        let id = agent.info().id;
        for seat in seats.iter().filter(|s| s.agent == id) {
            for path in collector.log_files(env, seat) {
                let Ok(meta) = path.metadata() else { continue };
                report.files += 1;
                let mark = marks.remove(path.to_string_lossy().as_ref());
                let mtime_ns = meta.mtime() * 1_000_000_000 + meta.mtime_nsec();
                if mark.as_ref().is_some_and(|m| m.size == meta.len() && m.mtime_ns == mtime_ns) {
                    continue;
                }
                jobs.push(Job { env, agent: id, seat: &seat.id, collector, path, size: meta.len(), mtime_ns, mark });
            }
        }
    }
    // 大文件先跑，避免收尾时只剩一个线程在啃
    jobs.sort_by_key(|j| std::cmp::Reverse(j.pending_bytes()));
    jobs
}

impl Job<'_> {
    fn pending_bytes(&self) -> u64 {
        self.size.saturating_sub(self.mark.as_ref().map_or(0, |m| m.offset))
    }

    fn read(&self) -> Result<FileBatch> {
        let mut file = File::open(&self.path)?;
        let head = head_of(&mut file)?;
        // 文件变短或开头变了，说明被重写过，从头再来；事件有去重键，不会重复计
        let resume = self.mark.as_ref().filter(|m| m.offset <= self.size && (m.offset < HEAD_BYTES || m.head == head));
        let start = resume.map_or(0, |m| m.offset);
        let mut parser = self.collector.parser(&self.path, resume.map(|m| m.state.clone()));
        let mut out = ParseOutput::default();
        let offset = start + feed_lines(&mut file, start, |line| parser.feed(line, &mut out))?;
        Ok(FileBatch {
            path: self.path.display().to_string(),
            agent: self.agent.into(),
            seat: self.seat.into(),
            mark: FileMark { size: self.size, mtime_ns: self.mtime_ns, offset, head, state: parser.state() },
            events: out.events,
            timings: out.timings,
            quota: out.quota,
            projects: out.origins.into_iter().map(|o| SessionProject::of(self.env, o)).collect(),
        })
    }
}

fn head_of(file: &mut File) -> Result<String> {
    use sha2::{Digest, Sha256};
    let mut buf = Vec::new();
    file.take(HEAD_BYTES).read_to_end(&mut buf)?;
    Ok(Sha256::digest(&buf)[..8].iter().map(|b| format!("{b:02x}")).collect())
}

/// 逐行喂给解析器，返回已消费的字节数。末尾没写完的半行留到下次。
fn feed_lines(file: &mut File, start: u64, mut feed: impl FnMut(&[u8])) -> Result<u64> {
    file.seek(SeekFrom::Start(start))?;
    let mut reader = BufReader::with_capacity(1 << 20, file);
    let mut line = Vec::with_capacity(1 << 16);
    let mut consumed = 0;
    loop {
        line.clear();
        let n = reader.read_until(b'\n', &mut line)?;
        if n == 0 || line.last() != Some(&b'\n') {
            return Ok(consumed);
        }
        consumed += n as u64;
        feed(&line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::query::{dashboard, Filter, Range};
    use std::io::Write;
    use std::path::Path;

    struct Fixture {
        _dir: tempfile::TempDir,
        env: Env,
        registry: AgentRegistry,
        seats: Vec<Seat>,
        store: Store,
        prices: PriceTable,
    }

    impl Fixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let env = Env { home: dir.path().into(), app_data: dir.path().join("data") };
            let registry = AgentRegistry::builtin();
            let seats = registry.iter().map(|a| a.seats().default_seat(&env)).collect();
            let store = Store::open(&env, &registry).unwrap();
            let prices = PriceTable::load(Path::new("/nonexistent"));
            Self { _dir: dir, env, registry, seats, store, prices }
        }
        fn append(&self, rel: &str, text: &str) {
            let path = self.env.home.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap().write_all(text.as_bytes()).unwrap();
        }
        fn scan(&self) -> ScanReport {
            scan(&self.env, &self.registry, &self.seats, &self.store, &self.prices, &|_| {}).unwrap()
        }
        fn output_total(&self) -> i64 {
            dashboard(&self.store, &self.prices, &Filter { agent: None, seat: None, range: Range::All }).unwrap().totals.output
        }
    }

    fn line(id: &str, req: &str, output: i64) -> String {
        format!(
            "{{\"type\":\"assistant\",\"requestId\":\"{req}\",\"sessionId\":\"s\",\"timestamp\":\"2026-12-16T01:00:00Z\",\"message\":{{\"id\":\"{id}\",\"model\":\"claude-opus-5-5\",\"usage\":{{\"input_tokens\":1,\"output_tokens\":{output}}}}}}}\n"
        )
    }

    #[test]
    fn 跨文件去重_含子_agent_目录() {
        let f = Fixture::new();
        f.append(".claude/projects/p/a.jsonl", &(line("m1", "r1", 10) + &line("m1", "r1", 10)));
        f.append(".claude/projects/p/b.jsonl", &(line("m1", "r1", 10) + &line("m1", "r2", 5)));
        f.append(".claude/projects/p/s/subagents/agent-1.jsonl", &line("m2", "r3", 7));
        let r = f.scan();
        assert_eq!((r.files, r.new_events), (3, 3));
        assert_eq!(f.output_total(), 22);
    }

    #[test]
    fn 增量续读_只读新增字节_半行留到下次() {
        let f = Fixture::new();
        let path = ".claude/projects/p/a.jsonl";
        f.append(path, &line("m1", "r1", 10));
        f.scan();
        assert_eq!(f.scan().changed_files, 0);
        let (full, next) = (line("m2", "r2", 5), line("m3", "r3", 3));
        f.append(path, &(full.clone() + &next[..40]));
        let r = f.scan();
        assert_eq!(r.bytes_read as usize, full.len() + 40);
        assert_eq!(f.output_total(), 15);
        f.append(path, &next[40..]);
        f.scan();
        assert_eq!(f.output_total(), 18);
    }

    #[test]
    fn 日志被清理后历史仍在_文件重写不重复计() {
        let f = Fixture::new();
        let path = f.env.home.join(".claude/projects/p/a.jsonl");
        f.append(".claude/projects/p/a.jsonl", &(line("m1", "r1", 10) + &line("m2", "r2", 20)));
        f.scan();
        std::fs::write(&path, line("m2", "r2", 20)).unwrap();
        f.scan();
        assert_eq!(f.output_total(), 30);
        std::fs::remove_file(&path).unwrap();
        f.scan();
        assert_eq!(f.output_total(), 30);
    }

    #[test]
    fn 某家_agent_没安装不影响其它家() {
        let f = Fixture::new();
        f.append(".gemini/antigravity-cli/brain/c1/.system_generated/logs/transcript.jsonl",
            "{\"step_index\":1,\"created_at\":\"2026-12-16T01:00:00Z\",\"input_tokens\":5,\"output_tokens\":9,\"cache_read_tokens\":1,\"model\":\"gemini-4-neon-high\"}\n");
        let r = f.scan();
        assert!(r.errors.is_empty());
        assert_eq!(f.output_total(), 9);
    }
}
