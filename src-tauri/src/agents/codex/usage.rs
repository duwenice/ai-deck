use std::path::{Path, PathBuf};

use memchr::memmem;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{quota, Codex};
use crate::agents::parse_ts;
use crate::core::*;
use crate::infra::env::Env;
use crate::usage::projects::path_of;

impl UsageCollector for Codex {
    fn log_files(&self, _env: &Env, seat: &Seat) -> Vec<PathBuf> {
        ["sessions", "archived_sessions"]
            .iter()
            .flat_map(|d| walkdir::WalkDir::new(seat.home.join(d)))
            .flatten()
            .filter(|e| e.file_type().is_file() && e.path().extension().is_some_and(|x| x == "jsonl"))
            .map(|e| e.into_path())
            .collect()
    }

    fn parser(&self, _file: &Path, state: Option<Value>) -> Box<dyn LineParser> {
        Box::new(CodexParser { state: state.and_then(|s| serde_json::from_value(s).ok()).unwrap_or_default() })
    }
}

#[derive(Serialize, Deserialize, Default)]
struct State {
    session: String,
    subagent: bool,
    model: String,
    /// 上一条 token_count 的累计值
    last_total: Option<Counts>,
    has_records: bool,
    #[serde(default)]
    step: Step,
}

/// 测速用：一步回复从拿到输入（用户消息或工具结果）到最后一段内容写完
#[derive(Serialize, Deserialize, Default)]
struct Step {
    input_at: Option<i64>,
    last_output_at: Option<i64>,
    tool_calls: u32,
}

impl Step {
    fn item(&mut self, kind: &str, role: Option<&str>, ts: i64) {
        let is_input = kind.ends_with("_call_output") || (kind == "message" && role != Some("assistant"));
        if is_input {
            // 并行工具先跑完的结果会插在回复中间，不能当成下一步的起点
            if self.last_output_at.is_none() {
                self.input_at = Some(ts);
            }
        } else if kind.ends_with("_call") || kind == "message" || kind == "reasoning" {
            self.last_output_at = Some(ts);
            self.tool_calls += u32::from(kind.ends_with("_call"));
        }
    }

    fn finish(&mut self, key: &str) -> Option<StepTiming> {
        let step = std::mem::take(self);
        Some(StepTiming { key: key.into(), duration_ms: step.last_output_at? - step.input_at?, tool_calls: step.tool_calls })
    }
}

/// rollout 里有两套用量：
/// - `token_usage_record`（新版本）：一次响应一条，带 response_id，compact 的响应也在内；
/// - `event_msg/token_count`：累计值 + 最近一次增量，会重复上报，且不含 compact。
///
/// 同一文件只要出现过前者就只认前者，否则用后者并按累计值是否变化去重。
struct CodexParser {
    state: State,
}

#[derive(Serialize, Deserialize, Default, Clone, PartialEq)]
#[serde(default)]
struct Counts {
    input_tokens: i64,
    cached_input_tokens: i64,
    cache_write_input_tokens: i64,
    output_tokens: i64,
    reasoning_output_tokens: i64,
    total_tokens: i64,
}

impl Counts {
    /// Codex 的 input 含缓存命中部分，output 含 reasoning
    fn tokens(&self) -> Tokens {
        Tokens {
            input: (self.input_tokens - self.cached_input_tokens - self.cache_write_input_tokens).max(0),
            cache_read: self.cached_input_tokens,
            cache_write_short: self.cache_write_input_tokens,
            cache_write_long: 0,
            output: self.output_tokens,
        }
    }
}

#[derive(Deserialize)]
struct Line {
    timestamp: Option<String>,
    #[serde(rename = "type")]
    kind: String,
    payload: Value,
}

const INTERESTING: [&[u8]; 5] =
    [b"\"token_count\"", b"\"token_usage_record\"", b"\"turn_context\"", b"\"session_meta\"", b"\"response_item\""];

impl LineParser for CodexParser {
    fn feed(&mut self, line: &[u8], out: &mut ParseOutput) {
        // 类型字段都在行首附近，正文里即使出现同样的词也会在下面的 type 判断里排除
        let head = &line[..line.len().min(400)];
        if !INTERESTING.iter().any(|needle| memmem::find(head, needle).is_some()) {
            return;
        }
        let Ok(line) = serde_json::from_slice::<Line>(line) else { return };
        let ts = line.timestamp.as_deref().and_then(parse_ts);
        let text = |key: &str| line.payload.get(key).and_then(Value::as_str);
        match line.kind.as_str() {
            // fork 出来的会话会把父会话的 session_meta 也抄进来，以第一条为准
            "session_meta" if self.state.session.is_empty() => {
                self.state.session = text("id").unwrap_or_default().into();
                self.state.subagent = line.payload.pointer("/source/subagent").is_some();
                out.origins.extend(text("cwd").map(|cwd| SessionOrigin { session: self.state.session.clone(), cwd: path_of(cwd), inferred: false }));
            }
            "response_item" => {
                if let (Some(kind), Some(ts)) = (text("type"), ts) {
                    self.state.step.item(kind, text("role"), ts);
                }
            }
            "turn_context" => {
                // 上一轮被中断时没有用量记录，残留的半步不能算进新一轮
                self.state.step = Step::default();
                if let Some(model) = text("model") {
                    self.state.model = model.into();
                }
            }
            "token_usage_record" => {
                self.state.has_records = true;
                let usage = line.payload.get("usage").and_then(|u| serde_json::from_value::<Counts>(u.clone()).ok());
                if let (Some(usage), Some(id), Some(ts)) = (usage, text("response_id"), ts) {
                    let key = format!("codex:r:{id}");
                    let timing = self.state.step.finish(&key);
                    out.timings.extend(timing.filter(|_| usage.output_tokens >= StepTiming::MIN_OUTPUT));
                    self.push(key, &usage, ts, out);
                }
            }
            "event_msg" if text("type") == Some("token_count") => {
                if let Some(ts) = ts {
                    self.token_count(&line.payload, ts, out);
                }
            }
            _ => {}
        }
    }

    fn state(&self) -> Value {
        serde_json::to_value(&self.state).unwrap_or_default()
    }
}

impl CodexParser {
    fn token_count(&mut self, payload: &Value, ts: i64, out: &mut ParseOutput) {
        if let Some(q) = payload.get("rate_limits").and_then(|r| quota::observe(r, ts / 1000)) {
            out.quota.push(q);
        }
        let counts = |key: &str| {
            payload.pointer(&format!("/info/{key}")).and_then(|v| serde_json::from_value::<Counts>(v.clone()).ok())
        };
        let (Some(total), Some(last)) = (counts("total_token_usage"), counts("last_token_usage")) else { return };
        if self.state.has_records || self.state.last_total.as_ref() == Some(&total) {
            return;
        }
        // 累计值本身就是指纹：fork 回放的历史带着同样的累计值，会被去重键挡住
        let key = format!(
            "codex:c:{}:{}:{}:{}",
            total.input_tokens, total.cached_input_tokens, total.output_tokens, total.reasoning_output_tokens
        );
        self.push(key, &last, ts, out);
        self.state.last_total = Some(total);
    }

    fn push(&self, key: String, counts: &Counts, ts_ms: i64, out: &mut ParseOutput) {
        let tokens = counts.tokens();
        if tokens.total() == 0 {
            return;
        }
        let model = if self.state.model.is_empty() { "unknown" } else { &self.state.model };
        out.events.push(UsageEvent {
            key,
            model: model.into(),
            ts_ms,
            session: self.state.session.clone(),
            subagent: self.state.subagent,
            tokens,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const META: &str = r#"{"timestamp":"2026-12-01T00:00:00Z","type":"session_meta","payload":{"id":"s1","source":"cli"}}"#;
    const CTX: &str = r#"{"timestamp":"2026-12-01T00:00:00Z","type":"turn_context","payload":{"model":"gpt-6.2-astra"}}"#;

    fn count(total: i64, last: i64) -> String {
        format!(
            r#"{{"timestamp":"2026-12-01T00:00:01Z","type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{{"input_tokens":{total},"cached_input_tokens":{c},"output_tokens":10,"reasoning_output_tokens":4,"total_tokens":{t}}},"last_token_usage":{{"input_tokens":{last},"cached_input_tokens":{l},"output_tokens":10,"reasoning_output_tokens":4,"total_tokens":{lt}}}}},"rate_limits":null}}}}"#,
            c = total / 2, t = total + 10, l = last / 2, lt = last + 10
        )
    }

    #[test]
    fn 每一次额度记录都保留_会话目录取第一条() {
        let limits = |used: u32| format!(r#"{{"timestamp":"2026-12-01T00:00:0{used}Z","type":"event_msg","payload":{{"type":"token_count","info":null,"rate_limits":{{"plan_type":"plus","primary":{{"used_percent":{used},"window_minutes":300,"resets_at":9}},"secondary":{{"used_percent":1,"window_minutes":10080,"resets_at":99}}}}}}}}"#);
        let meta = |id: &str, cwd: &str| format!(r#"{{"timestamp":"2026-12-01T00:00:00Z","type":"session_meta","payload":{{"id":"{id}","cwd":"{cwd}"}}}}"#);
        let mut out = ParseOutput::default();
        let mut p = Codex.parser(Path::new("x"), None);
        for l in [meta("child", "file:///a/b"), meta("parent", "/c"), limits(1), limits(2), limits(3)] {
            p.feed(l.as_bytes(), &mut out);
        }
        assert_eq!(out.quota.iter().map(|q| q.windows[0].used_percent.unwrap()).collect::<Vec<_>>(), [1.0, 2.0, 3.0]);
        assert!(out.quota.iter().all(|q| q.windows.len() == 2 && q.plan.as_deref() == Some("plus")));
        assert_eq!(out.origins, [SessionOrigin { session: "child".into(), cwd: "/a/b".into(), inferred: false }]);
    }

    fn record(id: &str, input: i64) -> String {
        format!(r#"{{"timestamp":"2026-12-01T00:00:01Z","type":"token_usage_record","payload":{{"response_id":"{id}","usage":{{"input_tokens":{input},"cached_input_tokens":0,"output_tokens":1,"total_tokens":{}}}}}}}"#, input + 1)
    }

    fn parse(parser: &mut dyn LineParser, lines: &[String]) -> Vec<UsageEvent> {
        let mut out = ParseOutput::default();
        lines.iter().for_each(|l| parser.feed(l.as_bytes(), &mut out));
        out.events
    }

    #[test]
    fn 老格式取增量_重复上报的累计值只算一次() {
        let mut p = Codex.parser(Path::new("x"), None);
        let e = parse(p.as_mut(), &[META.into(), CTX.into(), count(100, 100), count(100, 100), count(160, 60)]);
        assert_eq!(e.len(), 2);
        assert_eq!(e.iter().map(|e| e.tokens.prompt()).sum::<i64>(), 160);
        assert_eq!(e[0].tokens, Tokens { input: 50, cache_read: 50, output: 10, ..Default::default() });
        assert_eq!((e[0].model.as_str(), e[0].session.as_str()), ("gpt-6.2-astra", "s1"));
    }

    #[test]
    fn 新格式以响应记录为准_不和_token_count_叠加() {
        let mut p = Codex.parser(Path::new("x"), None);
        let e = parse(p.as_mut(), &[META.into(), CTX.into(), record("a", 100), count(100, 100), record("compact", 70), count(100, 34)]);
        assert_eq!(e.iter().map(|e| e.tokens.input).collect::<Vec<_>>(), [100, 70]);
    }

    fn item(second: u32, kind: &str, role: &str) -> String {
        format!(r#"{{"timestamp":"2026-12-01T00:00:{second:02}Z","type":"response_item","payload":{{"type":"{kind}","role":"{role}"}}}}"#)
    }

    fn long_record(id: &str, second: u32, output: i64) -> String {
        format!(r#"{{"timestamp":"2026-12-01T00:00:{second:02}Z","type":"token_usage_record","payload":{{"response_id":"{id}","usage":{{"input_tokens":1,"output_tokens":{output},"total_tokens":{output}}}}}}}"#)
    }

    #[test]
    fn 从拿到输入计到写完_并行工具如实计数_压缩不计时() {
        let mut p = Codex.parser(Path::new("x"), None);
        let mut out = ParseOutput::default();
        for l in [
            META.into(), CTX.into(),
            item(1, "message", "user"), item(5, "reasoning", ""), item(21, "custom_tool_call", ""), long_record("a", 22, 1500),
            item(30, "custom_tool_call_output", ""), item(40, "function_call", ""), item(41, "function_call_output", ""),
            item(50, "function_call", ""), long_record("b", 51, 1500),
            long_record("compact", 55, 4000),
            item(56, "message", "user"), item(58, "message", "assistant"), long_record("short", 59, 999),
        ] {
            p.feed(l.as_bytes(), &mut out);
        }
        let got: Vec<_> = out.timings.iter().map(|t| (t.key.as_str(), t.duration_ms, t.tool_calls)).collect();
        assert_eq!(got, [("codex:r:a", 20_000, 1), ("codex:r:b", 20_000, 2)]);
    }

    #[test]
    fn 增量续读时状态能接上() {
        let mut p = Codex.parser(Path::new("x"), None);
        parse(p.as_mut(), &[META.into(), CTX.into(), count(100, 100)]);
        let mut resumed = Codex.parser(Path::new("x"), Some(p.state()));
        let e = parse(resumed.as_mut(), &[count(100, 100), count(150, 50)]);
        assert_eq!(e.len(), 1);
        assert_eq!((e[0].tokens.prompt(), e[0].model.as_str()), (50, "gpt-6.2-astra"));
    }
}
