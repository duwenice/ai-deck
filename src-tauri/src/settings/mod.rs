use std::path::PathBuf;

use anyhow::{ensure, Result};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};

use crate::infra::env::Env;
use crate::infra::fs_tx::atomic_write;

/// 菜单栏图标旁显示什么
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TrayDisplay {
    #[default]
    Icon,
    TodayTokens,
    TodayCost,
    PrimaryQuota,
    /// `window` 对应 `QuotaWindow::kind`
    Quota { agent: String, window: String },
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum QuotaMode {
    #[default]
    Auto,
    /// 只在点卡片上的刷新按钮时查询
    Manual,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub terminal: String,
    pub working_dir: String,
    pub refresh_minutes: u64,
    #[serde(deserialize_with = "lenient")]
    pub tray_display: TrayDisplay,
    #[serde(deserialize_with = "lenient")]
    pub agy_quota_mode: QuotaMode,
    /// 手动添加到「全局指令」里的文件
    #[serde(deserialize_with = "lenient")]
    pub extra_instructions: Vec<String>,
}

/// 认不出的值只让这一项回到默认，不连累其它设置
fn lenient<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(d: D) -> Result<T, D::Error> {
    let raw = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(raw).unwrap_or_default())
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            terminal: "Terminal".into(),
            working_dir: "~".into(),
            refresh_minutes: 5,
            tray_display: TrayDisplay::default(),
            agy_quota_mode: QuotaMode::default(),
            extra_instructions: vec![],
        }
    }
}

pub const TERMINALS: [&str; 2] = ["Terminal", "iTerm"];

fn file(env: &Env) -> PathBuf {
    env.app_data.join("settings.json")
}

pub fn load(env: &Env) -> Settings {
    std::fs::read(file(env)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save(env: &Env, settings: &Settings) -> Result<()> {
    ensure!(TERMINALS.contains(&settings.terminal.as_str()), "不支持的终端：{}", settings.terminal);
    ensure!((1..=120).contains(&settings.refresh_minutes), "刷新间隔需在 1–120 分钟之间");
    ensure!(env.expand(&settings.working_dir).is_dir(), "启动目录不存在：{}", settings.working_dir);
    atomic_write(&file(env), &serde_json::to_string_pretty(settings)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Settings {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn 认不出的枚举值不影响其它设置() {
        let s = parse(r#"{"terminal":"iTerm","working_dir":"~/x","refresh_minutes":15,"tray_display":{"kind":"future"},"agy_quota_mode":"sometimes","extra_instructions":7}"#);
        assert_eq!((s.terminal.as_str(), s.working_dir.as_str(), s.refresh_minutes), ("iTerm", "~/x", 15));
        assert_eq!((s.tray_display, s.agy_quota_mode), (TrayDisplay::Icon, QuotaMode::Auto));
        assert!(s.extra_instructions.is_empty());
    }

    #[test]
    fn 旧版设置里的标题开关自然失效_默认只显示图标() {
        let s = parse(r#"{"terminal":"iTerm","working_dir":"~","refresh_minutes":5,"tray_title":true}"#);
        assert_eq!((s.terminal.as_str(), s.tray_display), ("iTerm", TrayDisplay::Icon));
    }

    #[test]
    fn 新设置能原样存取() {
        let d = tempfile::tempdir().unwrap();
        let env = Env { home: d.path().into(), app_data: d.path().join("data") };
        let s = Settings {
            tray_display: TrayDisplay::Quota { agent: "claude".into(), window: "5h".into() },
            agy_quota_mode: QuotaMode::Manual,
            extra_instructions: vec!["~/CLAUDE.md".into()],
            ..Settings::default()
        };
        save(&env, &s).unwrap();
        assert_eq!(load(&env), s);
    }
}
