use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const DEFAULT_SEAT: &str = "default";

#[derive(Serialize, Clone, Debug)]
pub struct AgentInfo {
    pub id: &'static str,
    pub name: &'static str,
    /// 菜单栏地方小，用短名
    pub short: &'static str,
    pub color: &'static str,
    pub binary: &'static str,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Seat {
    pub agent: String,
    pub id: String,
    pub name: String,
    pub home: PathBuf,
    #[serde(default)]
    pub builtin: bool,
}

impl Seat {
    /// 只有一个账号时用户认的是 Agent 名，另加的账号才需要报账号名
    pub fn label(&self, agent: &str) -> String {
        if self.builtin { agent.into() } else { format!("{agent} · {}", self.name) }
    }
}

/// 账号可编辑的常用配置（默认模型与代理）
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct SeatConfig {
    pub model: Option<String>,
    pub proxy: Option<String>,
    pub supports_proxy: bool,
    pub model_presets: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tokens {
    /// 未命中缓存的输入，不含 cache_read / cache_write
    pub input: i64,
    pub cache_read: i64,
    /// 短时档缓存写入：Claude 5 分钟 / OpenAI 30 分钟
    pub cache_write_short: i64,
    /// 长时档缓存写入：Claude 1 小时 / OpenAI 12 小时
    pub cache_write_long: i64,
    /// 已包含 reasoning
    pub output: i64,
}

impl Tokens {
    pub fn prompt(&self) -> i64 {
        self.input + self.cache_read + self.cache_write_short + self.cache_write_long
    }
    pub fn total(&self) -> i64 {
        self.prompt() + self.output
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct UsageEvent {
    /// 跨文件去重键
    pub key: String,
    pub model: String,
    pub ts_ms: i64,
    pub session: String,
    pub subagent: bool,
    pub tokens: Tokens,
}

/// 一步回复从发出请求到写完的耗时，含首字等待，所以算出来的速度只会偏低
#[derive(Clone, Debug, PartialEq)]
pub struct StepTiming {
    /// 与 `UsageEvent::key` 对应
    pub key: String,
    pub duration_ms: i64,
    /// 并行调用多个工具时日志里混着工具执行时间，超过 1 个的步骤不参与测速
    pub tool_calls: u32,
}

impl StepTiming {
    /// 输出太短时首字等待占大头，测不出真实速度
    pub const MIN_OUTPUT: i64 = 1000;
}

#[derive(Default, Debug)]
pub struct ParseOutput {
    pub events: Vec<UsageEvent>,
    pub timings: Vec<StepTiming>,
    /// 日志里出现过的每一次额度，按出现顺序
    pub quota: Vec<QuotaObservation>,
    pub origins: Vec<SessionOrigin>,
}

/// 一个会话是在哪个目录里跑的，用来把费用归到项目
#[derive(Clone, Debug, PartialEq)]
pub struct SessionOrigin {
    pub session: String,
    pub cwd: PathBuf,
    /// 只是推断（从日志路径反推、子 Agent 的目录），有更可靠的来源时让位
    pub inferred: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct QuotaObservation {
    pub captured_at: i64,
    pub windows: Vec<QuotaWindow>,
    pub plan: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct QuotaWindow {
    pub label: String,
    /// 官方没给出数字时为空，界面显示「未知」，不猜 0% 或 100%
    #[serde(default)]
    pub used_percent: Option<f64>,
    #[serde(default)]
    pub resets_at: Option<i64>,
    /// 一家内部分开计的额度，例如 Gemini 与 Claude/GPT，或 Claude 里某个模型单独的额度；通用额度为空
    #[serde(default)]
    pub group: Option<String>,
    /// `5h` / `weekly`，菜单栏按它找窗口，不依赖显示文字
    #[serde(default)]
    pub kind: Option<String>,
    /// 随采样一起存下的旁证，例如周额度里各产品的占比
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra: Option<Value>,
    /// 只在给界面看时才算，不落盘
    #[serde(default, skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub forecast: Option<Forecast>,
}

pub const KIND_5H: &str = "5h";
pub const KIND_WEEKLY: &str = "weekly";

/// 窗口的官方时长（秒）。别的窗口（例如 30 天）只存采样，不做推算
pub fn window_span(kind: &str) -> Option<i64> {
    match kind {
        KIND_5H => Some(5 * 3600),
        KIND_WEEKLY => Some(7 * 86400),
        _ => None,
    }
}

/// 按当前节奏，这个窗口会不会在重置前用完
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Forecast {
    RunsOut { at: i64 },
    Lasts,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct QuotaReport {
    pub windows: Vec<QuotaWindow>,
    pub updated_at: Option<i64>,
    pub source: String,
    pub plan: Option<String>,
    pub note: Option<String>,
    /// 最近一次主动查询失败的原因；窗口数据仍是上一次成功的
    pub error: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
pub struct SkillMode {
    pub value: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    Missing,
    /// 直指 ~/.agents/skills
    Direct,
    /// 经 Magpie 中转
    Magpie,
    /// 指向别处
    Other,
    Broken,
    /// 真实目录，不是软链
    Local,
}

#[derive(Serialize, Clone, Debug)]
pub struct SkillState {
    pub mode: String,
    pub link: LinkKind,
    pub target: Option<String>,
    pub note: Option<String>,
}

/// 与 Agent 无关的 MCP 定义
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct McpDefinition {
    /// stdio / http / sse
    pub transport: String,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: Vec<(String, String)>,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
}

#[derive(Clone, Debug)]
pub struct McpEntry {
    pub name: String,
    pub enabled: bool,
    pub def: McpDefinition,
    /// 该 Agent 的原生写法，重新启用时原样写回，不丢它独有的字段
    pub raw: Value,
}

pub struct NativeMcp {
    pub raw: Value,
    pub note: Option<String>,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct SeatProfile {
    pub installed: bool,
    pub logged_in: Option<bool>,
    pub email: Option<String>,
    pub organization: Option<String>,
    pub plan: Option<String>,
    pub model: Option<String>,
    /// 只用来发现“同一目录换过账号”，不是凭证
    pub account_id: Option<String>,
    pub facts: Vec<(String, String)>,
    pub warnings: Vec<String>,
}

#[derive(Serialize, Clone, Debug)]
pub struct HealthIssue {
    pub level: &'static str,
    pub title: String,
    pub detail: String,
    /// 有一键修复的问题给出动作 id
    pub fix: Option<&'static str>,
}
