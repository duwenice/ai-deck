use std::os::unix::fs::PermissionsExt;
use std::process::Command;

use anyhow::{ensure, Context, Result};
use serde::Deserialize;

use crate::core::{AgentAdapter, Seat};
use crate::infra::env::Env;
use crate::infra::fs_tx::atomic_write;
use crate::infra::shell::{find_binary, quote};
use crate::settings::Settings;

#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum LaunchAction {
    Session,
    Login,
}

fn env_prefix(env: &Env, agent: &dyn AgentAdapter, seat: &Seat) -> String {
    agent.seats().launch_env(env, seat).iter().map(|(k, v)| format!("{k}={} ", quote(v))).collect()
}

fn args(agent: &dyn AgentAdapter, action: LaunchAction) -> &'static [&'static str] {
    match action {
        LaunchAction::Session => &[],
        LaunchAction::Login => agent.seats().login_args(),
    }
}

pub fn command_line(env: &Env, agent: &dyn AgentAdapter, seat: &Seat, action: LaunchAction) -> String {
    let args: String = args(agent, action).iter().map(|a| format!(" {a}")).collect();
    format!("{}{}{args}", env_prefix(env, agent, seat), agent.info().binary)
}

pub fn alias_line(env: &Env, agent: &dyn AgentAdapter, seat: &Seat) -> Option<String> {
    let command = command_line(env, agent, seat, LaunchAction::Session);
    (!seat.builtin).then(|| format!("alias {}-{}={}", agent.info().binary, seat.id, quote(&command)))
}

/// 用 `.command` 文件拉起终端：不需要自动化权限，Terminal 和 iTerm 都认。
pub fn open_terminal(env: &Env, agent: &dyn AgentAdapter, seat: &Seat, action: LaunchAction, settings: &Settings) -> Result<()> {
    let info = agent.info();
    let binary = find_binary(&env.home, info.binary).with_context(|| format!("没有找到 {} 命令，请先安装 {}", info.binary, info.name))?;
    ensure!(seat.home.is_dir(), "账号目录不存在：{}", env.tilde(&seat.home));
    let dir = env.expand(&settings.working_dir);
    ensure!(dir.is_dir(), "启动目录不存在：{}", settings.working_dir);
    let exports: String =
        agent.seats().launch_env(env, seat).iter().map(|(k, v)| format!("export {k}={}\n", quote(v))).collect();
    let args: String = args(agent, action).iter().map(|a| format!(" {a}")).collect();
    let script = format!(
        "#!/bin/zsh -il\ncd {} || exit 1\n{exports}exec {}{args}\n",
        quote(&dir.display().to_string()),
        quote(&binary.display().to_string())
    );
    let kind = if action == LaunchAction::Login { "login" } else { "session" };
    let file = env.app_data.join("launch").join(format!("{}-{}-{kind}.command", info.id, seat.id));
    atomic_write(&file, &script)?;
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700))?;
    let status = Command::new("/usr/bin/open").args(["-a", &settings.terminal]).arg(&file).status()?;
    ensure!(status.success(), "无法打开 {}", settings.terminal);
    Ok(())
}
