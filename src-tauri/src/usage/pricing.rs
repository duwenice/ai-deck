//! 公开 API 单价。只用于折算参考，不是账单。
use std::collections::HashMap;
use std::path::Path;

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use crate::core::Tokens;
use crate::infra::fs_tx::atomic_write;

const BUILTIN: &str = include_str!("pricing.json");

/// 这些后缀只表示推理强度或发布形态，不改变单价；其它不认识的后缀一律不猜。
const NEUTRAL_SUFFIX: [&str; 12] =
    ["none", "minimal", "low", "medium", "high", "xhigh", "max", "tiered", "trial", "latest", "preview", "fast"];

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Rates {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write_short: f64,
    pub cache_write_long: f64,
}

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct LongRates {
    /// prompt 总量超过它时，整次请求按长上下文价
    pub over: i64,
    #[serde(flatten)]
    pub rates: Rates,
}

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct ModelPrice {
    pub id: String,
    pub vendor: String,
    #[serde(flatten)]
    pub rates: Rates,
    #[serde(default)]
    pub long: Option<LongRates>,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub custom: bool,
}

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct PriceTable {
    pub checked_at: String,
    pub unit: String,
    pub models: Vec<ModelPrice>,
    #[serde(skip)]
    index: HashMap<String, usize>,
}

impl PriceTable {
    /// 内置表 + 用户覆盖（`<app_data>/pricing.json`，同结构，按 id 覆盖）
    pub fn load(override_file: &Path) -> Self {
        let mut table: PriceTable = serde_json::from_str(BUILTIN).expect("内置单价表格式正确");
        let custom = std::fs::read(override_file).ok().and_then(|b| serde_json::from_slice::<PriceTable>(&b).ok());
        for mut model in custom.into_iter().flat_map(|c| c.models) {
            model.custom = true;
            match table.models.iter_mut().find(|m| m.id == model.id) {
                Some(slot) => *slot = model,
                None => table.models.push(model),
            }
        }
        for (i, m) in table.models.iter().enumerate() {
            for name in std::iter::once(&m.id).chain(&m.aliases) {
                table.index.insert(name.clone(), i);
            }
        }
        table
    }

    pub fn find(&self, model: &str) -> Option<&ModelPrice> {
        let lower = model.to_ascii_lowercase();
        let mut name = lower.rsplit('/').next().unwrap_or(&lower);
        loop {
            if let Some(i) = self.index.get(name) {
                return Some(&self.models[*i]);
            }
            let (head, tail) = name.rsplit_once('-')?;
            let dated = tail.len() == 8 && tail.bytes().all(|b| b.is_ascii_digit());
            if !dated && !NEUTRAL_SUFFIX.contains(&tail) {
                return None;
            }
            name = head;
        }
    }

    pub fn is_long(&self, model: &str, prompt_tokens: i64) -> bool {
        self.find(model).and_then(|m| m.long.as_ref()).is_some_and(|l| prompt_tokens > l.over)
    }

    /// 没有收录单价时返回 None，由界面标明，不按 0 元静默处理
    pub fn cost(&self, model: &str, long: bool, t: &Tokens) -> Option<f64> {
        let price = self.find(model)?;
        let r = price.long.as_ref().filter(|_| long).map_or(&price.rates, |l| &l.rates);
        let sum = t.input as f64 * r.input
            + t.output as f64 * r.output
            + t.cache_read as f64 * r.cache_read
            + t.cache_write_short as f64 * r.cache_write_short
            + t.cache_write_long as f64 * r.cache_write_long;
        Some(sum / 1e6)
    }
}

#[derive(Deserialize, Clone, Debug)]
pub struct CustomPrice {
    pub id: String,
    pub vendor: String,
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write_short: f64,
    pub cache_write_long: f64,
}

fn load_overrides(override_file: &Path) -> PriceTable {
    std::fs::read(override_file).ok().and_then(|b| serde_json::from_slice::<PriceTable>(&b).ok()).unwrap_or(PriceTable {
        checked_at: chrono::Local::now().format("%Y-%m-%d").to_string(),
        unit: "USD / 1M tokens".into(),
        models: vec![],
        index: HashMap::new(),
    })
}

pub fn save_override(override_file: &Path, input: &CustomPrice) -> Result<()> {
    let id = input.id.trim().to_ascii_lowercase();
    ensure!(!id.is_empty() && !id.contains(char::is_whitespace), "模型 ID 不能为空或包含空格");
    let vendor = input.vendor.trim();
    ensure!(!vendor.is_empty(), "请填写厂商名称");
    for v in [input.input, input.output, input.cache_read, input.cache_write_short, input.cache_write_long] {
        ensure!(v.is_finite() && v >= 0.0, "单价必须为非负数字");
    }
    let mut table = load_overrides(override_file);
    table.checked_at = chrono::Local::now().format("%Y-%m-%d").to_string();
    let entry = ModelPrice {
        id: id.clone(),
        vendor: vendor.into(),
        rates: Rates {
            input: input.input,
            output: input.output,
            cache_read: input.cache_read,
            cache_write_short: input.cache_write_short,
            cache_write_long: input.cache_write_long,
        },
        long: None,
        aliases: vec![],
        note: Some("用户自定义".into()),
        source: String::new(),
        custom: true,
    };
    match table.models.iter_mut().find(|m| m.id == id) {
        Some(slot) => *slot = entry,
        None => table.models.push(entry),
    }
    atomic_write(override_file, &serde_json::to_string_pretty(&table)?)
}

pub fn remove_override(override_file: &Path, id: &str) -> Result<()> {
    let mut table = load_overrides(override_file);
    let id = id.trim().to_ascii_lowercase();
    table.models.retain(|m| m.id != id);
    atomic_write(override_file, &serde_json::to_string_pretty(&table)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> PriceTable {
        PriceTable::load(Path::new("/nonexistent"))
    }

    #[test]
    fn 五分钟档和一小时档缓存写入单价不同() {
        let t = table();
        let cost = |short, long| {
            t.cost("claude-opus-5-5", false, &Tokens { cache_write_short: short, cache_write_long: long, ..Default::default() }).unwrap()
        };
        assert_eq!(cost(1_000_000, 0), 5.0);
        assert_eq!(cost(0, 1_000_000), 8.0);
    }

    #[test]
    fn 型号归一化只去掉中性后缀_不猜新版本() {
        let t = table();
        let id = |m: &str| t.find(m).map(|p| p.id.clone());
        assert_eq!(id("gemini-4-hydrogen-tiered-xhigh").as_deref(), Some("gemini-4-hydrogen"));
        assert_eq!(id("claude-opus-5-5-medium").as_deref(), Some("claude-opus-5-5"));
        assert_eq!(id("claude-haiku-4-5-20251001").as_deref(), Some("claude-haiku-4-5"));
        assert_eq!(id("gemini-pro-orchestrator").as_deref(), Some("gemini-4-carbon"));
        assert_eq!(id("claude-opus-5-9"), None);
        assert_eq!(id("unknown"), None);
    }

    #[test]
    fn 长上下文按整次请求换档() {
        let t = table();
        assert!(!t.is_long("gpt-6.2-astra", 272_000));
        assert!(t.is_long("gpt-6.2-astra", 272_001));
        let one = Tokens { input: 1_000_000, ..Default::default() };
        assert_eq!(t.cost("gpt-6.2-astra", true, &one), Some(16.0));
    }

    #[test]
    fn 内置_gpt63_与自定义单价覆盖并还原() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("pricing.json");
        let base = PriceTable::load(&file);
        assert_eq!(base.find("gpt-6.3-astra").unwrap().rates.input, 8.0);
        assert_eq!(base.find("gpt-6.3-astra").unwrap().rates.output, 40.0);

        save_override(
            &file,
            &CustomPrice {
                id: "my-custom-model".into(),
                vendor: "Custom".into(),
                input: 2.5,
                output: 10.0,
                cache_read: 0.25,
                cache_write_short: 3.0,
                cache_write_long: 5.0,
            },
        )
        .unwrap();
        let with_custom = PriceTable::load(&file);
        let m = with_custom.find("my-custom-model").unwrap();
        assert!(m.custom);
        assert_eq!(m.rates.input, 2.5);

        remove_override(&file, "my-custom-model").unwrap();
        assert!(PriceTable::load(&file).find("my-custom-model").is_none());
    }
}
