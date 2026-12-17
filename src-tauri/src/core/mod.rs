//! 领域契约。核心模块只认识这里的 Trait，不认识任何一家具体的 Agent。
//! 新增 Agent：在 `agents/` 下实现 `AgentAdapter`，再到 `AgentRegistry::builtin` 注册一行。
pub mod registry;
pub mod types;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Result;
use serde_json::Value;

use crate::infra::env::Env;
use crate::infra::fs_tx::TxBuilder;
pub use types::*;

/// 一家 Agent 的入口。某项能力不支持就返回 None，界面据此隐藏，不影响其它能力。
pub trait AgentAdapter: Send + Sync {
    fn info(&self) -> AgentInfo;
    fn seats(&self) -> &dyn SeatProvider;
    fn usage(&self) -> Option<&dyn UsageCollector> {
        None
    }
    fn quota(&self) -> Option<&dyn QuotaReader> {
        None
    }
    /// 本地没有额度记录、要主动去问官方命令的 Agent 才实现
    fn quota_fetcher(&self) -> Option<&dyn QuotaFetcher> {
        None
    }
    fn instructions(&self) -> Option<&dyn InstructionProvider> {
        None
    }
    fn skills(&self) -> Option<&dyn SkillAdapter> {
        None
    }
    fn mcp(&self) -> Option<&dyn McpAdapter> {
        None
    }
    /// 这个账号配置的 HTTP(S) 代理：变量名 → 地址
    fn proxies(&self, _env: &Env, _seat: &Seat) -> Vec<(String, String)> {
        vec![]
    }
    /// 这个账号会执行的 hook 命令，原样返回
    fn hook_commands(&self, _env: &Env, _seat: &Seat) -> Vec<String> {
        vec![]
    }
    fn health(&self, _env: &Env, _seat: &Seat) -> Vec<HealthIssue> {
        vec![]
    }
}

/// 本地日志 → 用量事件
pub trait UsageCollector: Send + Sync {
    fn log_files(&self, env: &Env, seat: &Seat) -> Vec<PathBuf>;
    /// `state` 是上次扫到这个文件末尾时保存的解析状态
    fn parser(&self, file: &Path, state: Option<Value>) -> Box<dyn LineParser>;
    /// 日志里没写目录、要另外去查的会话归属
    fn session_origins(&self, _env: &Env, _seat: &Seat) -> Vec<SessionOrigin> {
        vec![]
    }
    /// 日志已被清理时，从它的路径还能认出多少归属
    fn origin_of_log(&self, _env: &Env, _file: &Path) -> Option<SessionOrigin> {
        None
    }
}

pub trait LineParser: Send {
    fn feed(&mut self, line: &[u8], out: &mut ParseOutput);
    fn state(&self) -> Value {
        Value::Null
    }
}

pub trait QuotaReader: Send + Sync {
    /// `observed` 是用量扫描时顺带从日志里看到的最近一次额度
    fn read(&self, env: &Env, seat: &Seat, observed: Option<QuotaObservation>) -> QuotaReport;
    /// 当前能读到的全部额度记录，定时采样用。额度写在日志里的 Agent 由扫描入库，不用实现
    fn samples(&self, _env: &Env, _seat: &Seat) -> Vec<QuotaObservation> {
        vec![]
    }
    /// 这个模型的用量占不占这一组额度；第三方模型不占
    fn counts_toward(&self, group: Option<&str>, model: &str) -> bool;
}

/// 主动查询一次额度。只管怎么查和怎么解析；节流、互斥、落盘由 `QuotaService` 负责。
pub trait QuotaFetcher: Send + Sync {
    /// 自动查询的最小间隔
    fn min_interval(&self) -> Duration;
    /// 本机近期没有用量时的间隔，少打扰上游
    fn idle_interval(&self) -> Duration;
    /// 没登录的账号不去打扰官方命令
    fn available(&self, env: &Env, seat: &Seat) -> bool;
    fn fetch(&self, env: &Env, seat: &Seat) -> Result<QuotaObservation>;
}

/// 每次会话都会读的全局指令文件，以及 Agent 自己的共享记忆目录
pub trait InstructionProvider: Send + Sync {
    /// 文件可以还不存在，界面会提示可以新建
    fn instruction_file(&self, env: &Env, seat: &Seat) -> PathBuf;
    /// 工作区里同样会被读取的指令文件名，例如 `CLAUDE.md`
    fn workspace_file_name(&self) -> Option<&'static str> {
        None
    }
    /// 本机活跃过的工作区目录，用来发现工作区级指令文件
    fn active_workspaces(&self, _env: &Env, _seat: &Seat) -> Vec<PathBuf> {
        vec![]
    }
    fn memory_dir(&self, _env: &Env) -> Option<PathBuf> {
        None
    }
}

pub trait SkillAdapter: Send + Sync {
    fn modes(&self) -> Vec<SkillMode>;
    fn states(&self, env: &Env, seat: &Seat) -> Result<BTreeMap<String, SkillState>>;
    fn set_mode(&self, seat: &Seat, name: &str, mode: &str, tx: &mut TxBuilder, env: &Env) -> Result<()>;
    /// 彻底删除技能时顺带清掉该 Agent 下的软链与残留配置
    fn cleanup(&self, seat: &Seat, name: &str, tx: &mut TxBuilder, env: &Env) -> Result<()> {
        crate::agents::links::drop_link(env, &self.link_dir(env, seat), name, tx)
    }
    /// 存放 Skill 软链的目录，体检和修复只看这里
    fn link_dir(&self, env: &Env, seat: &Seat) -> PathBuf;
}

pub trait McpAdapter: Send + Sync {
    fn transports(&self) -> &'static [&'static str];
    fn list(&self, env: &Env, seat: &Seat) -> Result<Vec<McpEntry>>;
    fn to_native(&self, def: &McpDefinition) -> NativeMcp;
    fn upsert(&self, env: &Env, seat: &Seat, name: &str, raw: &Value, tx: &mut TxBuilder) -> Result<()>;
    fn set_enabled(&self, env: &Env, seat: &Seat, name: &str, enabled: bool, fallback: Option<&Value>, tx: &mut TxBuilder) -> Result<()>;
    fn remove(&self, env: &Env, seat: &Seat, name: &str, tx: &mut TxBuilder) -> Result<()>;
}

pub trait SeatProvider: Send + Sync {
    fn default_seat(&self, env: &Env) -> Seat;
    /// 支持隔离目录的 Agent 返回新席位的根目录
    fn isolated_root(&self, _env: &Env) -> Option<PathBuf> {
        None
    }
    fn profile(&self, env: &Env, seat: &Seat) -> SeatProfile;
    fn read_config(&self, _env: &Env, _seat: &Seat) -> SeatConfig {
        SeatConfig::default()
    }
    fn plan_update_config(&self, _env: &Env, _seat: &Seat, _model: Option<&str>, _proxy: Option<&str>, _tx: &mut TxBuilder) -> Result<()> {
        anyhow::bail!("这个 Agent 暂不支持修改配置")
    }
    fn plan_create(&self, _env: &Env, _seat: &Seat, _tx: &mut TxBuilder) -> Result<()> {
        anyhow::bail!("这个 Agent 暂不支持多账号")
    }
    fn launch_env(&self, env: &Env, seat: &Seat) -> Vec<(String, String)>;
    fn login_args(&self) -> &'static [&'static str];
}
