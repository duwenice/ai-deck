//! 在用户现有的 statusline 脚本里插入一段额度落盘代码。脚本的显示输出不受影响。
use std::path::PathBuf;

use anyhow::{bail, Context, Result};
use serde::Serialize;

use crate::infra::env::Env;
use crate::infra::fs_tx::{ChangePlan, TxBuilder};

const BEGIN: &str = "# >>> ai-deck quota snapshot >>>";
const END: &str = "# <<< ai-deck quota snapshot <<<";

/// 照实写下每一次刷新。闲置会话会写回旧数字，官方中途上调限额也会让数字变小，
/// 单看一次分不清是哪种，所以这里不判断，由应用看后续走势（见 `quota::cycles`）。
const SNIPPET: &str = r#"(
  aideck_dir="$HOME/Library/Application Support/ai-deck/quota"
  aideck_seat=default
  [ -n "${CLAUDE_CONFIG_DIR:-}" ] && aideck_seat=$(basename "$CLAUDE_CONFIG_DIR")
  aideck_file="$aideck_dir/claude-$aideck_seat.json"
  aideck_new=$(printf '%s' "$input" | jq -c '
    .session_id as $session
    | .rate_limits // empty
    | select(any(.[]; type == "object"))
    | {captured_at: (now | floor), session_id: $session, rate_limits: .}')
  [ -n "$aideck_new" ] && mkdir -p "$aideck_dir" && printf '%s\n' "$aideck_new" > "$aideck_file.$$" && mv -f "$aideck_file.$$" "$aideck_file"
) >/dev/null 2>&1 || true"#;

#[derive(Serialize)]
pub struct StatuslineStatus {
    pub script: String,
    pub exists: bool,
    pub enabled: bool,
    /// 已开启，但装的是旧版代码，可以一键更新
    pub outdated: bool,
    pub supported: bool,
}

pub fn script_path(env: &Env) -> PathBuf {
    env.home.join(".claude/statusline-command.sh")
}

pub fn status(env: &Env) -> StatuslineStatus {
    let path = script_path(env);
    let text = std::fs::read_to_string(&path).ok();
    StatuslineStatus {
        script: env.tilde(&path),
        exists: text.is_some(),
        enabled: text.as_deref().is_some_and(|t| t.contains(BEGIN)),
        outdated: text.as_deref().is_some_and(|t| t.contains(BEGIN) && install(t).is_ok_and(|latest| latest != t)),
        supported: text.as_deref().is_some_and(|t| install(t).is_ok()),
    }
}

pub fn plan(env: &Env, enable: bool) -> Result<ChangePlan> {
    let path = script_path(env);
    let title = match (enable, status(env).enabled) {
        (true, false) => "开启实时额度同步",
        (true, true) => "更新实时额度同步",
        (false, _) => "关闭实时额度同步",
    };
    let mut tx = TxBuilder::new(env, title);
    if tx.read(&path)?.is_none() {
        bail!("没有找到 Claude 状态栏脚本 {}", env.tilde(&path));
    }
    tx.edit(&path, |text| if enable { install(text) } else { remove(text) })?;
    tx.describe(if enable {
        "在 Claude 状态栏脚本里加一小段代码，让它顺手把最新额度告诉 ai-deck。状态栏的显示不变，也不会联网。"
    } else {
        "从 Claude 状态栏脚本里去掉同步额度的那一小段代码，其它内容不变。"
    });
    Ok(tx.finish())
}

fn install(text: &str) -> Result<String> {
    let text = remove(text)?;
    let anchor = text
        .lines()
        .find(|l| matches!(l.trim(), "input=$(cat)" | "input=\"$(cat)\""))
        .context("无法识别状态栏脚本的写法（没有找到 `input=$(cat)` 这一行）")?;
    Ok(text.replacen(&format!("{anchor}\n"), &format!("{anchor}\n{BEGIN}\n{SNIPPET}\n{END}\n"), 1))
}

fn remove(text: &str) -> Result<String> {
    let Some(start) = text.find(BEGIN) else { return Ok(text.to_string()) };
    let end = text[start..].find(END).context("快照代码块缺少结尾标记，请手动检查脚本")? + start + END.len();
    Ok(format!("{}{}", &text[..start], text[end..].strip_prefix('\n').unwrap_or(&text[end..])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::process::{Command, Stdio};

    const SCRIPT: &str = "#!/bin/sh\n# demo\n\ninput=$(cat)\n\nprintf '%s' \"$(echo \"$input\" | jq -r .cwd)\"\n";

    #[test]
    fn 安装可重复执行_卸载后逐字节还原() {
        let once = install(SCRIPT).unwrap();
        assert_eq!(install(&once).unwrap(), once);
        assert_eq!(remove(&once).unwrap(), SCRIPT);
        assert!(install("#!/bin/sh\necho hi\n").is_err());
    }

    fn run(home: &std::path::Path, script: &std::path::Path, seat: Option<&str>, input: &str) -> String {
        let mut cmd = Command::new("sh");
        cmd.arg(script).env("HOME", home).env_remove("CLAUDE_CONFIG_DIR").stdin(Stdio::piped()).stdout(Stdio::piped());
        if let Some(dir) = seat {
            cmd.env("CLAUDE_CONFIG_DIR", dir);
        }
        let mut child = cmd.spawn().unwrap();
        child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap()
    }

    #[test]
    fn 真跑脚本_输出不变_快照按席位照实落盘() {
        let d = tempfile::tempdir().unwrap();
        let script = d.path().join("s.sh");
        std::fs::write(&script, install(SCRIPT).unwrap()).unwrap();
        let quota = d.path().join("Library/Application Support/ai-deck/quota");
        let read = |f: &str| -> serde_json::Value { serde_json::from_slice(&std::fs::read(quota.join(f)).unwrap()).unwrap() };
        let used = |f: &str| read(f)["rate_limits"]["five_hour"]["used_percentage"].as_i64().unwrap();
        let input = |pct: u32| format!(r#"{{"cwd":"/x","session_id":"s-{pct}","rate_limits":{{"five_hour":{{"used_percentage":{pct},"resets_at":100}}}}}}"#);

        assert_eq!(run(d.path(), &script, None, r#"{"cwd":"/x"}"#), "/x");
        assert!(!quota.join("claude-default.json").exists(), "没有额度信息时不写");
        assert_eq!(run(d.path(), &script, None, &input(20)), "/x");
        assert_eq!(used("claude-default.json"), 20);
        run(d.path(), &script, None, &input(10));
        let latest = read("claude-default.json");
        assert_eq!((used("claude-default.json"), latest["session_id"].as_str()), (10, Some("s-10")), "变小也照实写");
        assert!(latest["captured_at"].as_i64().unwrap() > 1_700_000_000);
        run(d.path(), &script, Some("/a/team-b"), &input(5));
        assert_eq!(used("claude-team-b.json"), 5);
    }

    #[test]
    fn 旧版代码认作已开启_可以预览升级_升级后仍能干净卸载() {
        let d = tempfile::tempdir().unwrap();
        let env = Env { home: d.path().into(), app_data: d.path().join("data") };
        let path = script_path(&env);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let old = SCRIPT.replace("input=$(cat)\n", &format!("input=$(cat)\n{BEGIN}\n(old code)\n{END}\n"));
        std::fs::write(&path, &old).unwrap();
        let s = status(&env);
        assert_eq!((s.enabled, s.outdated, s.supported), (true, true, true));
        let upgrade = plan(&env, true).unwrap();
        assert_eq!(upgrade.title, "更新实时额度同步");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), old, "预览不落盘");
        crate::infra::fs_tx::ChangeService::new(env.clone()).execute(&upgrade).unwrap();
        assert_eq!((status(&env).enabled, status(&env).outdated), (true, false));
        assert_eq!(remove(&std::fs::read_to_string(&path).unwrap()).unwrap(), SCRIPT);
    }
}
