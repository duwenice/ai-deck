use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// 运行环境。所有路径都从这里推导，测试用临时目录替换即可，不会碰到真实配置。
#[derive(Clone, Debug)]
pub struct Env {
    pub home: PathBuf,
    pub app_data: PathBuf,
}

pub const APP_DIR_NAME: &str = "ai-deck";

impl Env {
    pub fn from_system() -> Result<Self> {
        let home = PathBuf::from(std::env::var_os("HOME").context("缺少 HOME 环境变量")?);
        let app_data = home.join("Library/Application Support").join(APP_DIR_NAME);
        Ok(Self { home, app_data })
    }

    /// Skill 的唯一真值目录
    pub fn skill_truth(&self) -> PathBuf {
        self.home.join(".agents/skills")
    }

    /// 工作流路由配置目录
    pub fn workflows_dir(&self) -> PathBuf {
        self.home.join(".agents/workflows")
    }

    /// 全局主/次模型角色配置
    pub fn model_roles_file(&self) -> PathBuf {
        self.home.join(".agents/model-roles.json")
    }

    pub fn magpie_root(&self) -> PathBuf {
        self.home.join(".config/magpie")
    }

    pub fn quota_dir(&self) -> PathBuf {
        self.app_data.join("quota")
    }

    pub fn backup_dir(&self) -> PathBuf {
        self.app_data.join("backups")
    }

    /// 展示用：把家目录缩写成 `~`
    pub fn tilde(&self, path: &Path) -> String {
        match path.strip_prefix(&self.home) {
            Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
            Ok(rest) => format!("~/{}", rest.display()),
            Err(_) => path.display().to_string(),
        }
    }

    pub fn expand(&self, raw: &str) -> PathBuf {
        match raw.strip_prefix("~/") {
            Some(rest) => self.home.join(rest),
            None if raw == "~" => self.home.clone(),
            None => PathBuf::from(raw),
        }
    }
}
