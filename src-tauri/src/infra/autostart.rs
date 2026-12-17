//! 开机自启：一个 LaunchAgent 文件。文件在就是开，不在就是关，不另外存状态。
//! 只写文件、不调 `launchctl`：下次登录自然生效，也不会让系统立刻再拉起一个实例。
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::Serialize;

use super::env::Env;
use super::fs_tx::atomic_write;

const LABEL: &str = "dev.aideck.desktop";
/// 带着它启动时只常驻菜单栏，不弹主窗口
pub const FLAG: &str = "--autostart";

#[derive(Serialize, Debug, PartialEq)]
pub struct AutostartStatus {
    pub enabled: bool,
    /// 开着，但指向的不是正在运行的这个应用（例如应用挪了位置）
    pub stale: bool,
    /// 只有打包成 .app 运行时才能开，开发模式下的可执行文件随时会被清掉
    pub supported: bool,
    pub file: String,
}

fn file(env: &Env) -> PathBuf {
    env.home.join("Library/LaunchAgents").join(format!("{LABEL}.plist"))
}

fn is_bundled(exe: &Path) -> bool {
    exe.ancestors().any(|p| p.extension().is_some_and(|x| x == "app"))
}

pub fn status(env: &Env, exe: &Path) -> AutostartStatus {
    let text = std::fs::read_to_string(file(env)).ok();
    AutostartStatus {
        enabled: text.is_some(),
        stale: text.is_some_and(|t| program(&t).as_deref() != Some(exe)),
        supported: is_bundled(exe),
        file: env.tilde(&file(env)),
    }
}

pub fn set(env: &Env, exe: &Path, enabled: bool) -> Result<()> {
    let path = file(env);
    if !enabled {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e).with_context(|| format!("删除 {} 失败", env.tilde(&path))),
            _ => Ok(()),
        };
    }
    anyhow::ensure!(is_bundled(exe), "开发模式下不能设置开机自启，请用打包好的应用");
    atomic_write(&path, &plist(exe))?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644))?;
    Ok(())
}

fn plist(exe: &Path) -> String {
    let exe = escape(&exe.display().to_string());
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>{LABEL}</string>
	<key>ProgramArguments</key>
	<array>
		<string>{exe}</string>
		<string>{FLAG}</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
	<key>ProcessType</key>
	<string>Interactive</string>
	<key>LimitLoadToSessionType</key>
	<string>Aqua</string>
</dict>
</plist>
"#
    )
}

/// `ProgramArguments` 的第一项
fn program(plist: &str) -> Option<PathBuf> {
    let (_, rest) = plist.split_once("<key>ProgramArguments</key>")?;
    let (_, rest) = rest.split_once("<string>")?;
    Some(unescape(rest.split_once("</string>")?.0).into())
}

const ENTITIES: [(&str, &str); 3] = [("&", "&amp;"), ("<", "&lt;"), (">", "&gt;")];

fn escape(s: &str) -> String {
    ENTITIES.iter().fold(s.to_string(), |s, (raw, entity)| s.replace(raw, entity))
}

fn unescape(s: &str) -> String {
    ENTITIES.iter().rev().fold(s.to_string(), |s, (raw, entity)| s.replace(entity, raw))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, Env) {
        let d = tempfile::tempdir().unwrap();
        let env = Env { home: d.path().into(), app_data: d.path().join("data") };
        (d, env)
    }

    #[test]
    fn 开关就是文件在不在_重复操作不出错() {
        let (_d, env) = fixture();
        let exe = Path::new("/Applications/A&B <1>.app/Contents/MacOS/ai-deck");
        let state = || (status(&env, exe).enabled, status(&env, exe).stale);
        assert_eq!(state(), (false, false));
        set(&env, exe, false).unwrap();
        set(&env, exe, true).unwrap();
        set(&env, exe, true).unwrap();
        assert_eq!(state(), (true, false));
        let text = std::fs::read_to_string(file(&env)).unwrap();
        assert!(text.contains("<string>--autostart</string>") && text.contains("A&amp;B &lt;1&gt;.app"));
        assert!(status(&env, Path::new("/Users/x/Other.app/Contents/MacOS/ai-deck")).stale);
        set(&env, exe, false).unwrap();
        assert_eq!(state(), (false, false));
        assert!(!file(&env).exists());
    }

    #[test]
    fn 生成的文件系统认得() {
        let (_d, env) = fixture();
        set(&env, Path::new("/Applications/ai-deck.app/Contents/MacOS/ai-deck"), true).unwrap();
        let checked = std::process::Command::new("/usr/bin/plutil").arg("-lint").arg(file(&env)).output().unwrap();
        assert!(checked.status.success(), "{}", String::from_utf8_lossy(&checked.stdout));
    }

    #[test]
    fn 开发模式下不让开() {
        let (_d, env) = fixture();
        let exe = Path::new("/repo/target/debug/ai-deck");
        assert!(!status(&env, exe).supported && set(&env, exe, true).is_err());
        assert!(!file(&env).exists());
    }
}
