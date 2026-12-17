//! 应用装配：把各领域 Service 串起来，供命令层和托盘使用。
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::RwLock;

use anyhow::Result;

use crate::core::registry::AgentRegistry;
use crate::core::Seat;
use crate::infra::env::Env;
use crate::infra::fs_tx::ChangeService;
use crate::mcp::McpService;
use crate::memory::{self, Instructions, SharedMemory};
use crate::quota::history::{self, QuotaHistory};
use crate::quota::{QuotaService, RefreshOutcome, Trigger};
use crate::seats::SeatService;
use crate::settings::{self, QuotaMode, Settings};
use crate::usage::UsageService;

/// 模板库和备份里有明文密钥，目录只允许本人进入
fn restrict(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    Ok(())
}

const IDLE_AFTER_SECS: i64 = 1800;

pub struct App {
    pub env: Env,
    pub registry: AgentRegistry,
    pub changes: ChangeService,
    pub usage: UsageService,
    pub seats: SeatService,
    pub mcp: McpService,
    pub quota: QuotaService,
    settings: RwLock<Settings>,
}

impl App {
    pub fn new(env: Env) -> Result<Self> {
        restrict(&env.app_data)?;
        let registry = AgentRegistry::builtin();
        Ok(Self {
            usage: UsageService::open(&env, &registry)?,
            registry,
            changes: ChangeService::new(env.clone()),
            seats: SeatService::new(env.clone()),
            mcp: McpService::new(env.clone()),
            quota: QuotaService::new(env.clone()),
            settings: RwLock::new(settings::load(&env)),
            env,
        })
    }

    pub fn seat_list(&self) -> Vec<Seat> {
        self.seats.list(&self.registry)
    }

    pub fn settings(&self) -> Settings {
        self.settings.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn save_settings(&self, next: Settings) -> Result<()> {
        settings::save(&self.env, &next)?;
        *self.settings.write().unwrap_or_else(|e| e.into_inner()) = next;
        Ok(())
    }

    pub fn shared_memory(&self) -> SharedMemory<'_> {
        SharedMemory::new(&self.env, memory::shared_dir(&self.env, &self.registry))
    }

    pub fn with_instructions<R>(&self, f: impl FnOnce(&Instructions) -> R) -> R {
        let (seats, settings) = (self.seat_list(), self.settings());
        let working_dir = self.env.expand(&settings.working_dir);
        f(&Instructions { env: &self.env, registry: &self.registry, seats: &seats, working_dir, extra: &settings.extra_instructions })
    }

    /// 主动查询一个账号的额度
    pub fn refresh_quota(&self, seat: &Seat, trigger: Trigger) -> Result<RefreshOutcome> {
        let Some(fetcher) = self.registry.get(&seat.agent)?.quota_fetcher() else { return Ok(RefreshOutcome::Unavailable) };
        let outcome = self.quota.refresh(fetcher, seat, trigger, chrono::Utc::now().timestamp())?;
        if outcome == RefreshOutcome::Updated {
            self.sample_quota(seat)?;
        }
        Ok(outcome)
    }

    fn sample_quota(&self, seat: &Seat) -> Result<usize> {
        let Some(reader) = self.registry.get(&seat.agent)?.quota() else { return Ok(0) };
        self.usage.store.record_quota(&seat.agent, &seat.id, &reader.samples(&self.env, seat))
    }

    /// 把各账号当前的额度记进历史。只读本机文件，数值没变就什么也不写。返回是否有新的
    pub fn sample_quotas(&self) -> bool {
        self.seat_list().iter().filter_map(|seat| self.sample_quota(seat).ok()).sum::<usize>() > 0
    }

    pub fn quota_history(&self, seat: &Seat) -> Result<QuotaHistory> {
        history::history(&self.usage, &self.registry, &seat.agent, &seat.id, chrono::Utc::now().timestamp())
    }

    /// 本机近期没用过这个账号
    fn is_idle(&self, seat: &Seat) -> bool {
        let since = chrono::Utc::now().timestamp() - IDLE_AFTER_SECS;
        self.usage.store.last_activity(&seat.agent, &seat.id).is_none_or(|t| t < since)
    }

    /// 逐个检查到点的账号。返回是否真的查过，没查过就不用通知界面
    pub fn refresh_due_quotas(&self) -> bool {
        if self.settings().agy_quota_mode == QuotaMode::Manual {
            return false;
        }
        let outcomes = self.seat_list().iter().map(|seat| self.refresh_quota(seat, Trigger::Auto { idle: self.is_idle(seat) })).collect::<Vec<_>>();
        outcomes.iter().any(|o| matches!(o, Ok(RefreshOutcome::Updated | RefreshOutcome::Failed) | Err(_)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 数据目录只有本人能进() {
        let d = tempfile::tempdir().unwrap();
        let env = Env { home: d.path().into(), app_data: d.path().join("data") };
        App::new(env.clone()).unwrap();
        assert_eq!(std::fs::metadata(&env.app_data).unwrap().permissions().mode() & 0o777, 0o700);
    }
}
