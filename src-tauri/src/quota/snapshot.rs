//! 主动查询到的额度，落在 `quota/<agent>-<seat>.json`。
use std::path::PathBuf;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::core::{QuotaObservation, QuotaWindow, Seat};
use crate::infra::env::Env;
use crate::infra::fs_tx::atomic_write;

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct QuotaSnapshot {
    /// 上一次查成功的时间；`windows` 和 `plan` 都是那一次的
    pub captured_at: Option<i64>,
    /// 上一次去查的时间，不管成败。节流看它，重启或休眠后依然有效
    pub attempted_at: Option<i64>,
    pub windows: Vec<QuotaWindow>,
    pub plan: Option<String>,
    pub error: Option<String>,
}

impl QuotaSnapshot {
    pub fn elapsed(&self, now: i64) -> Option<u64> {
        // 系统时间被往回拨过时按没查过算，免得一直等到那个“未来”的时刻
        self.attempted_at.and_then(|t| u64::try_from(now - t).ok())
    }

    pub fn attempting(self, now: i64) -> Self {
        Self { attempted_at: Some(now), ..self }
    }

    pub fn succeeded(self, q: QuotaObservation) -> Self {
        Self { captured_at: Some(q.captured_at), windows: q.windows, plan: q.plan, error: None, ..self }
    }

    /// 查失败时上一次的数字仍有参考价值，只记原因
    pub fn failed(self, reason: String) -> Self {
        Self { error: Some(reason), ..self }
    }
}

fn file(env: &Env, seat: &Seat) -> PathBuf {
    env.quota_dir().join(format!("{}-{}.json", seat.agent, seat.id))
}

pub fn load(env: &Env, seat: &Seat) -> QuotaSnapshot {
    std::fs::read(file(env, seat)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save(env: &Env, seat: &Seat, snapshot: &QuotaSnapshot) -> Result<()> {
    atomic_write(&file(env, seat), &serde_json::to_string_pretty(snapshot)?)
}
