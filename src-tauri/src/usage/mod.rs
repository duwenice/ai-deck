pub mod consumption;
pub mod pricing;
pub mod projects;
pub mod query;
pub mod samples;
pub mod scanner;
pub mod store;

use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{bail, Result};

use self::pricing::PriceTable;
use self::query::{Dashboard, Filter, HeatDay};
use self::scanner::{ScanProgress, ScanReport};
use self::store::Store;
use crate::core::registry::AgentRegistry;
use crate::core::Seat;
use crate::infra::env::Env;

pub struct UsageService {
    env: Env,
    pub store: Store,
    scanning: AtomicBool,
}

impl UsageService {
    pub fn open(env: &Env, registry: &AgentRegistry) -> Result<Self> {
        let store = Store::open(env, registry)?;
        Ok(Self { env: env.clone(), store, scanning: AtomicBool::new(false) })
    }

    pub fn prices(&self) -> PriceTable {
        PriceTable::load(&self.env.app_data.join("pricing.json"))
    }

    pub fn save_price(&self, price: &pricing::CustomPrice) -> Result<()> {
        pricing::save_override(&self.env.app_data.join("pricing.json"), price)
    }

    pub fn remove_price(&self, id: &str) -> Result<()> {
        pricing::remove_override(&self.env.app_data.join("pricing.json"), id)
    }

    pub fn scan(&self, registry: &AgentRegistry, seats: &[Seat], progress: &(dyn Fn(ScanProgress) + Sync)) -> Result<ScanReport> {
        if self.scanning.swap(true, Ordering::SeqCst) {
            bail!("正在扫描，请稍候");
        }
        let result = scanner::scan(&self.env, registry, seats, &self.store, &self.prices(), progress);
        self.scanning.store(false, Ordering::SeqCst);
        result
    }

    pub fn dashboard(&self, filter: &Filter) -> Result<Dashboard> {
        query::dashboard(&self.store, &self.prices(), filter)
    }

    pub fn heatmap(&self, agent: Option<&str>) -> Result<Vec<HeatDay>> {
        query::heatmap(&self.store, &self.prices(), agent)
    }
}
