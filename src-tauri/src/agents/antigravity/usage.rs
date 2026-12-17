use std::path::{Path, PathBuf};

use memchr::memmem;
use serde::{de::IgnoredAny, Deserialize, Serialize};
use serde_json::Value;

use super::{conversations, Antigravity};
use crate::agents::parse_ts;
use crate::core::*;
use crate::infra::env::Env;

const TRANSCRIPT: &str = ".system_generated/logs/transcript.jsonl";

impl UsageCollector for Antigravity {
    /// 同目录的 transcript_full.jsonl 和 chunks 是同一批步骤的另一种存法，再读就重复了
    fn log_files(&self, _env: &Env, seat: &Seat) -> Vec<PathBuf> {
        let Ok(rd) = std::fs::read_dir(seat.home.join("antigravity-cli/brain")) else { return vec![] };
        rd.flatten().map(|e| e.path().join(TRANSCRIPT)).filter(|p| p.is_file()).collect()
    }

    fn session_origins(&self, _env: &Env, seat: &Seat) -> Vec<SessionOrigin> {
        conversations::origins(&seat.home.join("antigravity-cli/conversation_summaries.db")).unwrap_or_default()
    }

    fn parser(&self, file: &Path, state: Option<Value>) -> Box<dyn LineParser> {
        let conversation = file.ancestors().nth(3).and_then(|p| p.file_name()).unwrap_or_default();
        Box::new(AgyParser {
            conversation: conversation.to_string_lossy().into_owned(),
            pending: state.and_then(|s| serde_json::from_value(s).ok()).flatten(),
        })
    }
}

struct AgyParser {
    conversation: String,
    pending: Option<PendingStep>,
}

/// 日志只记每步的开始时间。只调用一个工具的回复，下一步（工具）开始就是它写完的时候；
/// 纯文字回复的下一步是用户再次输入，量不出耗时。
#[derive(Serialize, Deserialize)]
struct PendingStep {
    index: i64,
    started_ms: i64,
}

/// 时间戳只到秒，按多用 1 秒算，保证速度是下界
const CLOCK_RESOLUTION_MS: i64 = 1000;

#[derive(Deserialize)]
struct Step {
    step_index: i64,
    created_at: String,
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    tool_calls: Vec<IgnoredAny>,
    model: Option<String>,
    input_tokens: Option<i64>,
    output_tokens: Option<i64>,
    cache_read_tokens: Option<i64>,
}

impl LineParser for AgyParser {
    fn feed(&mut self, line: &[u8], out: &mut ParseOutput) {
        let pending = self.pending.take();
        if pending.is_none() && memmem::find(line, b"_tokens\"").is_none() {
            return;
        }
        let Ok(step) = serde_json::from_slice::<Step>(line) else { return };
        let started_ms = parse_ts(&step.created_at);
        if let (Some(reply), Some(now)) = (pending.filter(|p| step.kind == "GENERIC" && step.step_index == p.index + 1), started_ms) {
            out.timings.push(StepTiming {
                key: self.key(reply.index),
                duration_ms: now - reply.started_ms + CLOCK_RESOLUTION_MS,
                tool_calls: 1,
            });
        }
        // input_tokens 不含缓存命中（实测多数步骤 cache_read 大于 input）
        let tokens = Tokens {
            input: step.input_tokens.unwrap_or(0),
            cache_read: step.cache_read_tokens.unwrap_or(0),
            output: step.output_tokens.unwrap_or(0),
            ..Default::default()
        };
        let Some(ts_ms) = started_ms.filter(|_| tokens.total() > 0) else { return };
        if step.tool_calls.len() == 1 && tokens.output >= StepTiming::MIN_OUTPUT {
            self.pending = Some(PendingStep { index: step.step_index, started_ms: ts_ms });
        }
        out.events.push(UsageEvent {
            key: self.key(step.step_index),
            model: step.model.unwrap_or_else(|| "unknown".into()),
            ts_ms,
            session: self.conversation.clone(),
            subagent: false,
            tokens,
        });
    }

    fn state(&self) -> Value {
        serde_json::to_value(&self.pending).unwrap_or_default()
    }
}

impl AgyParser {
    fn key(&self, step_index: i64) -> String {
        format!("agy:{}:{step_index}", self.conversation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 有_token_字段的步骤才计入() {
        let mut out = ParseOutput::default();
        let mut p = Antigravity.parser(Path::new("/b/brain/conv-1/.system_generated/logs/transcript.jsonl"), None);
        p.feed(br#"{"step_index":4,"created_at":"2026-12-16T08:00:28Z","type":"PLANNER_RESPONSE","input_tokens":4930,"output_tokens":302,"cache_read_tokens":20669,"model":"gemini-4-neon-high"}"#, &mut out);
        p.feed(br#"{"step_index":5,"created_at":"2026-12-16T08:00:29Z","type":"GENERIC","content":"x"}"#, &mut out);
        assert_eq!(out.events.len(), 1);
        assert_eq!(out.events[0].key, "agy:conv-1:4");
        assert_eq!(out.events[0].tokens.prompt(), 25599);
    }

    #[test]
    fn 单工具回复用下一步开始时间计时_其余不计() {
        let path = Path::new("/b/brain/c/.system_generated/logs/transcript.jsonl");
        let reply = |index: u32, second: u32, output: u32, tools: &str| {
            format!(r#"{{"step_index":{index},"created_at":"2026-12-16T08:00:{second:02}Z","type":"PLANNER_RESPONSE","output_tokens":{output},"model":"g","tool_calls":[{tools}]}}"#)
        };
        let step = |index: u32, second: u32, kind: &str| format!(r#"{{"step_index":{index},"created_at":"2026-12-16T08:00:{second:02}Z","type":"{kind}"}}"#);
        let mut out = ParseOutput::default();
        let mut p = Antigravity.parser(path, None);
        p.feed(reply(1, 0, 2000, r#"{"name":"a"}"#).as_bytes(), &mut out);
        // 正好断在两步之间，续读要接得上
        let mut p = Antigravity.parser(path, Some(p.state()));
        for l in [
            step(2, 19, "GENERIC"),
            reply(3, 20, 2000, r#"{"name":"a"},{"name":"b"}"#), step(4, 30, "GENERIC"),
            reply(5, 31, 2000, ""), step(6, 50, "USER_INPUT"),
            reply(7, 51, 999, r#"{"name":"a"}"#), step(8, 55, "GENERIC"),
        ] {
            p.feed(l.as_bytes(), &mut out);
        }
        assert_eq!(out.timings, [StepTiming { key: "agy:c:1".into(), duration_ms: 20_000, tool_calls: 1 }]);
    }
}
