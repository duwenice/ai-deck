use std::borrow::Cow;
use std::path::{Path, PathBuf};

use memchr::memmem;
use serde::{de::IgnoredAny, Deserialize, Serialize};
use serde_json::Value;

use super::{quota, Claude};
use crate::agents::parse_ts;
use crate::core::*;
use crate::infra::env::Env;

impl UsageCollector for Claude {
    /// 必须整棵树扫：子 agent 日志在 `<project>/<session>/subagents/` 下
    fn log_files(&self, _env: &Env, seat: &Seat) -> Vec<PathBuf> {
        walkdir::WalkDir::new(seat.home.join("projects"))
            .into_iter()
            .flatten()
            .filter(|e| e.file_type().is_file() && e.path().extension().is_some_and(|x| x == "jsonl"))
            .map(|e| e.into_path())
            .collect()
    }

    fn parser(&self, file: &Path, state: Option<Value>) -> Box<dyn LineParser> {
        Box::new(ClaudeParser {
            subagent: file.components().any(|c| c.as_os_str() == "subagents"),
            state: state.and_then(|s| serde_json::from_value(s).ok()).unwrap_or_default(),
        })
    }

    /// `projects/<目录名编码>/<会话>.jsonl`，子 Agent 在 `<会话>/subagents/` 下
    fn origin_of_log(&self, env: &Env, file: &Path) -> Option<SessionOrigin> {
        let mut parts = file.components().map(|c| c.as_os_str().to_string_lossy()).skip_while(|c| c != "projects").skip(1);
        let (encoded, session) = (parts.next()?, parts.next()?);
        let session = session.strip_suffix(".jsonl").unwrap_or(&session).to_string();
        Some(SessionOrigin { session, cwd: decode_dir(&env.home, &encoded)?, inferred: true })
    }
}

/// Claude 把目录里除字母数字外的字符都换成 `-` 当日志目录名
fn encode_dir(path: &str) -> String {
    path.replace(|c: char| !c.is_ascii_alphanumeric(), "-")
}

/// 反推目录：每一级取磁盘上存在的最长名字，走不下去时剩下的当成一个已删除的目录名。
/// 只问路径在不在，不列目录：列「文稿」会弹系统授权，而升级时界面还没出来，没人点就一直卡着
fn decode_dir(home: &Path, encoded: &str) -> Option<PathBuf> {
    let mut rest = encoded.strip_prefix(&encode_dir(&home.to_string_lossy()))?.strip_prefix('-').unwrap_or_default();
    let mut dir = home.to_path_buf();
    while !rest.is_empty() {
        let ends = std::iter::once(rest.len()).chain(rest.rmatch_indices('-').map(|(i, _)| i)).filter(|end| *end > 0);
        let step = ends.into_iter().find_map(|end| {
            let name = &rest[..end];
            let hidden = name.strip_prefix('-').map(|n| format!(".{n}"));
            let child = dir.join(hidden.as_deref().unwrap_or(name));
            child.is_dir().then_some((child, end))
        });
        let Some((child, end)) = step else {
            dir.push(rest);
            break;
        };
        dir = child;
        rest = rest[end..].strip_prefix('-').unwrap_or_default();
    }
    Some(dir)
}

struct ClaudeParser {
    subagent: bool,
    state: State,
}

/// 测速用：回复行的 `requestRef` 指向发出请求时那条 `api-request` 的 id
#[derive(Serialize, Deserialize, Default)]
struct State {
    /// 最近发出的请求：id → 发出时间
    requests: Vec<(String, i64)>,
    /// 正在写的这步回复和它已经调用的工具数；一步回复按内容块分多行写
    step: String,
    tool_calls: u32,
    /// 最近一次上报过的会话目录，没变就不重复报
    #[serde(default)]
    cwd: String,
}

/// 标题生成之类的旁路请求会和主请求交错，多留几条才对得上
const RECENT_REQUESTS: usize = 16;

impl State {
    fn request_sent(&mut self, id: &str, ts_ms: i64) {
        if self.requests.len() == RECENT_REQUESTS {
            self.requests.remove(0);
        }
        self.requests.push((id.into(), ts_ms));
    }

    fn reply(&mut self, key: &str, request: Option<&str>, tool_calls: u32, ts_ms: i64) -> Option<StepTiming> {
        if self.step != key {
            self.step = key.into();
            self.tool_calls = 0;
        }
        self.tool_calls += tool_calls;
        let (_, sent) = self.requests.iter().find(|(id, _)| Some(id.as_str()) == request)?;
        Some(StepTiming { key: key.into(), duration_ms: ts_ms - sent, tool_calls: self.tool_calls })
    }
}

#[derive(Deserialize)]
struct Line<'a> {
    #[serde(rename = "type", borrow)]
    kind: Cow<'a, str>,
    #[serde(rename = "requestId", borrow)]
    request_id: Option<Cow<'a, str>>,
    #[serde(rename = "sessionId", borrow)]
    session_id: Option<Cow<'a, str>>,
    #[serde(borrow)]
    timestamp: Option<Cow<'a, str>>,
    #[serde(borrow)]
    uuid: Option<Cow<'a, str>>,
    /// 只有 `api-request` 行有
    #[serde(borrow)]
    id: Option<Cow<'a, str>>,
    #[serde(rename = "requestRef", borrow)]
    request_ref: Option<Cow<'a, str>>,
    #[serde(borrow)]
    cwd: Option<Cow<'a, str>>,
    #[serde(borrow)]
    message: Option<Message<'a>>,
}

#[derive(Deserialize)]
struct Message<'a> {
    #[serde(borrow)]
    id: Option<Cow<'a, str>>,
    #[serde(borrow)]
    model: Option<Cow<'a, str>>,
    usage: Option<Usage>,
    #[serde(borrow)]
    content: Option<Content<'a>>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Content<'a> {
    #[serde(borrow)]
    Blocks(Vec<Block<'a>>),
    Other(IgnoredAny),
}

#[derive(Deserialize)]
struct Block<'a> {
    #[serde(rename = "type", borrow)]
    kind: Cow<'a, str>,
}

impl Content<'_> {
    fn tool_calls(&self) -> u32 {
        match self {
            Content::Blocks(blocks) => blocks.iter().filter(|b| b.kind.ends_with("tool_use")).count() as u32,
            Content::Other(_) => 0,
        }
    }
}

#[derive(Deserialize)]
struct Usage {
    input_tokens: Option<i64>,
    output_tokens: Option<i64>,
    cache_read_input_tokens: Option<i64>,
    cache_creation_input_tokens: Option<i64>,
    cache_creation: Option<CacheCreation>,
}

#[derive(Deserialize)]
struct CacheCreation {
    ephemeral_1h_input_tokens: Option<i64>,
    ephemeral_5m_input_tokens: Option<i64>,
}

impl Usage {
    fn tokens(&self) -> Tokens {
        let detail = self.cache_creation.as_ref();
        let long = detail.and_then(|c| c.ephemeral_1h_input_tokens).unwrap_or(0);
        let short = detail.and_then(|c| c.ephemeral_5m_input_tokens).unwrap_or(0);
        let total = self.cache_creation_input_tokens.unwrap_or(0);
        Tokens {
            input: self.input_tokens.unwrap_or(0),
            cache_read: self.cache_read_input_tokens.unwrap_or(0),
            // 老版本日志没有分档明细，官方默认就是 5 分钟档
            cache_write_short: short.max(total - long),
            cache_write_long: long,
            output: self.output_tokens.unwrap_or(0),
        }
    }
}

impl LineParser for ClaudeParser {
    fn feed(&mut self, line: &[u8], out: &mut ParseOutput) {
        let request = memmem::find(&line[..line.len().min(200)], b"\"api-request\"").is_some();
        if !request && memmem::find(line, b"\"usage\"").is_none() {
            return;
        }
        let raw = line;
        let Ok(line) = serde_json::from_slice::<Line>(raw) else { return };
        if let ("api-request", Some(id), Some(ts)) = (line.kind.as_ref(), &line.id, line.timestamp.as_deref().and_then(parse_ts)) {
            self.state.request_sent(id, ts);
        }
        let Some(msg) = line.message.filter(|_| line.kind == "assistant") else { return };
        let (Some(usage), Some(model)) = (msg.usage, msg.model) else { return };
        let Some(ts_ms) = line.timestamp.as_deref().and_then(parse_ts) else { return };
        if model == "<synthetic>" {
            out.quota.extend(serde_json::from_slice(raw).ok().and_then(|v| quota::limit_hit(&v, ts_ms / 1000)));
            return;
        }
        if let (Some(cwd), Some(session)) = (&line.cwd, &line.session_id) {
            if self.state.cwd != *cwd {
                self.state.cwd = cwd.to_string();
                // 子 Agent 可能被放进临时 worktree，以主会话的目录为准
                out.origins.push(SessionOrigin { session: session.to_string(), cwd: cwd.as_ref().into(), inferred: self.subagent });
            }
        }
        let Some(id) = msg.id.or(line.uuid) else { return };
        let key = format!("claude:{id}:{}", line.request_id.as_deref().unwrap_or(""));
        let tokens = usage.tokens();
        let tool_calls = msg.content.map_or(0, |c| c.tool_calls());
        let timing = self.state.reply(&key, line.request_ref.as_deref(), tool_calls, ts_ms);
        out.timings.extend(timing.filter(|_| tokens.output >= StepTiming::MIN_OUTPUT));
        out.events.push(UsageEvent {
            key,
            model: model.into_owned(),
            ts_ms,
            session: line.session_id.unwrap_or_default().into_owned(),
            subagent: self.subagent,
            tokens,
        });
    }

    fn state(&self) -> Value {
        serde_json::to_value(&self.state).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(lines: &[&str]) -> Vec<UsageEvent> {
        let mut out = ParseOutput::default();
        let mut p = Claude.parser(Path::new("/p/subagents/a.jsonl"), None);
        lines.iter().for_each(|l| p.feed(l.as_bytes(), &mut out));
        out.events
    }

    #[test]
    fn 区分两档缓存写入_并识别子_agent() {
        let e = parse(&[r#"{"type":"assistant","requestId":"r1","sessionId":"s","timestamp":"2026-12-16T01:00:00.000Z","message":{"id":"m1","model":"claude-opus-5-5","usage":{"input_tokens":3,"output_tokens":7,"cache_read_input_tokens":11,"cache_creation_input_tokens":30,"cache_creation":{"ephemeral_5m_input_tokens":10,"ephemeral_1h_input_tokens":20}}}}"#]);
        assert_eq!(e[0].key, "claude:m1:r1");
        assert!(e[0].subagent);
        assert_eq!(e[0].tokens, Tokens { input: 3, cache_read: 11, cache_write_short: 10, cache_write_long: 20, output: 7 });
    }

    #[test]
    fn 没有分档明细时全部按_5_分钟档() {
        let e = parse(&[r#"{"type":"assistant","timestamp":"2026-12-16T01:00:00Z","message":{"id":"m","model":"x","usage":{"cache_creation_input_tokens":30}}}"#]);
        assert_eq!((e[0].tokens.cache_write_short, e[0].tokens.cache_write_long), (30, 0));
    }

    fn request(id: &str, second: u32) -> String {
        format!(r#"{{"type":"api-request","sessionId":"s","id":"{id}","timestamp":"2026-12-16T01:00:{second:02}Z"}}"#)
    }

    fn reply(message: &str, request: &str, second: u32, block: &str, output: i64) -> String {
        format!(
            r#"{{"type":"assistant","requestId":"r","requestRef":"{request}","timestamp":"2026-12-16T01:00:{second:02}Z","message":{{"id":"{message}","model":"claude-opus-5-5","content":[{{"type":"{block}"}}],"usage":{{"output_tokens":{output}}}}}}}"#
        )
    }

    fn last_timings(lines: &[String]) -> Vec<(String, i64, u32)> {
        let mut last: Vec<(String, i64, u32)> = vec![];
        let mut out = ParseOutput::default();
        // 中途断开再续读，状态要能接上
        let (head, tail) = lines.split_at(1);
        let mut p = Claude.parser(Path::new("/p/a.jsonl"), None);
        head.iter().for_each(|l| p.feed(l.as_bytes(), &mut out));
        let mut p = Claude.parser(Path::new("/p/a.jsonl"), Some(p.state()));
        tail.iter().for_each(|l| p.feed(l.as_bytes(), &mut out));
        for t in out.timings {
            last.retain(|(k, ..)| *k != t.key);
            last.push((t.key, t.duration_ms, t.tool_calls));
        }
        last
    }

    #[test]
    fn 从发出请求计到最后一个内容块写完() {
        let t = last_timings(&[
            request("q1", 0),
            request("title", 1),
            reply("m1", "q1", 8, "thinking", 1200),
            reply("m1", "q1", 12, "tool_use", 1200),
        ]);
        assert_eq!(t, [("claude:m1:r".to_string(), 12_000, 1)]);
    }

    #[test]
    fn 并行工具如实计数_短输出和对不上请求的不计时() {
        let t = last_timings(&[
            request("q1", 0),
            reply("m1", "q1", 5, "tool_use", 1200),
            reply("m1", "q1", 9, "tool_use", 1200),
            request("q2", 10),
            reply("m2", "q2", 12, "text", 999),
            reply("m3", "unknown", 20, "text", 5000),
        ]);
        assert_eq!(t, [("claude:m1:r".to_string(), 9_000, 2)]);
    }

    #[test]
    fn 撞到限额的提示记成那一刻的百分之百_不算用量() {
        let mut out = ParseOutput::default();
        let hit = |kind: &str, status: &str| format!(r#"{{"type":"assistant","timestamp":"2026-11-24T11:23:31.428Z","message":{{"id":"x","model":"<synthetic>","usage":{{"output_tokens":0}},"content":[{{"type":"text","text":"You've hit your 5-hour limit"}}]}},"quotaLimits":{{"status":"{status}","resetsAt":1795519800,"rateLimitType":"{kind}"}}}}"#);
        let mut p = Claude.parser(Path::new("/p/a.jsonl"), None);
        for l in [hit("five_hour", "rejected"), hit("five_hour", "allowed"), hit("future", "rejected")] {
            p.feed(l.as_bytes(), &mut out);
        }
        assert!(out.events.is_empty());
        assert_eq!(out.quota.len(), 1);
        let w = &out.quota[0].windows[0];
        assert_eq!((w.used_percent, w.resets_at, w.kind.as_deref()), (Some(100.0), Some(1795519800), Some(KIND_5H)));
        assert_eq!(w.extra, Some(serde_json::json!({"source": "limit_hit"})));
    }

    #[test]
    fn 会话目录变了才上报_子_agent_的只当推断() {
        let line = |cwd: &str| format!(r#"{{"type":"assistant","sessionId":"s","cwd":"{cwd}","timestamp":"2026-12-16T01:00:00Z","message":{{"id":"m","model":"x","usage":{{"output_tokens":1}}}}}}"#);
        let run = |path: &str| {
            let mut out = ParseOutput::default();
            let mut p = Claude.parser(Path::new(path), None);
            [line("/a"), line("/a"), line("/b")].iter().for_each(|l| p.feed(l.as_bytes(), &mut out));
            out.origins.into_iter().map(|o| (o.cwd.display().to_string(), o.inferred)).collect::<Vec<_>>()
        };
        assert_eq!(run("/p/a.jsonl"), [("/a".to_string(), false), ("/b".into(), false)]);
        assert_eq!(run("/p/s/subagents/a.jsonl")[0], ("/a".into(), true));
    }

    #[test]
    fn 日志目录名反推_带连字符的目录取最长的匹配() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path();
        for dir in ["git/fx", "git/fx-data", "git/.claude/guard"] {
            std::fs::create_dir_all(home.join(dir)).unwrap();
        }
        let decode = |rel: &str| decode_dir(home, &encode_dir(&home.join(rel).to_string_lossy())).unwrap();
        for rel in ["git/fx-data", "git/.claude/guard", "git/fx", ""] {
            assert_eq!(decode(rel), home.join(rel), "{rel}");
        }
        assert_eq!(decode("git/gone_tree"), home.join("git/gone-tree"));
        assert_eq!(decode_dir(home, "-other-place"), None);
    }

    #[test]
    fn 排除合成记录_用户消息和坏行() {
        assert!(parse(&[
            r#"{"type":"assistant","timestamp":"2026-12-16T01:00:00Z","message":{"id":"m","model":"<synthetic>","usage":{"output_tokens":1}}}"#,
            r#"{"type":"user","message":{"content":"\"usage\""}}"#,
            r#"{"type":"assistant","message":{"id":"m","usage""#,
        ])
        .is_empty());
    }
}
