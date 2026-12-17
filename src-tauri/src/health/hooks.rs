//! Hook 脚本检查：配置里写了、但脚本不见了或不能执行的。只读，不改任何 hook。
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use crate::agents::hooks::{script_of, Script};
use crate::core::registry::AgentRegistry;
use crate::core::{HealthIssue, Seat};
use crate::infra::env::Env;

fn problem(script: &Script) -> Option<&'static str> {
    let Ok(meta) = std::fs::metadata(&script.path) else { return Some("文件不存在") };
    let executable = meta.permissions().mode() & 0o111 != 0;
    (script.direct && !executable).then_some("没有执行权限")
}

pub fn check(env: &Env, registry: &AgentRegistry, seats: &[Seat]) -> Vec<HealthIssue> {
    seats.iter().filter(|s| s.home.is_dir()).filter_map(|seat| check_seat(env, registry, seat)).collect()
}

fn check_seat(env: &Env, registry: &AgentRegistry, seat: &Seat) -> Option<HealthIssue> {
    let agent = registry.get(&seat.agent).ok()?;
    let scripts = agent.hook_commands(env, seat).into_iter().filter_map(|c| script_of(env, &c));
    let broken: BTreeMap<PathBuf, &str> = scripts.filter_map(|s| Some((s.path.clone(), problem(&s)?))).collect();
    if broken.is_empty() {
        return None;
    }
    let list: Vec<_> = broken.iter().map(|(path, why)| format!("{}（{why}）", env.tilde(path))).collect();
    Some(HealthIssue {
        level: "warn",
        title: format!("{} 有 {} 个 hook 脚本跑不起来", seat.label(agent.info().name), broken.len()),
        detail: list.join("、"),
        fix: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 脚本缺失和没有执行权限都报_交给解释器的不看权限() {
        let d = tempfile::tempdir().unwrap();
        let env = Env { home: d.path().into(), app_data: d.path().join("data") };
        let registry = AgentRegistry::builtin();
        let script = |name: &str, mode: u32| {
            let path = env.home.join(name);
            std::fs::write(&path, "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        script("ok.sh", 0o755);
        script("plain.sh", 0o644);
        let group = |commands: &[&str]| {
            let hooks: Vec<_> = commands.iter().map(|c| serde_json::json!({ "type": "command", "command": c })).collect();
            serde_json::json!({ "hooks": { "PreToolUse": [{ "hooks": hooks }] } }).to_string()
        };
        for dir in [".claude", ".codex", ".gemini/config"] {
            std::fs::create_dir_all(env.home.join(dir)).unwrap();
        }
        std::fs::write(env.home.join(".claude/settings.json"), group(&["\"$HOME/ok.sh\"", "~/plain.sh", "sh ~/plain.sh", "~/gone.sh x"])).unwrap();
        std::fs::write(env.home.join(".codex/hooks.json"), group(&["/bin/sh -c 'exit 0'", "bash ~/gone.sh"])).unwrap();
        std::fs::write(env.home.join(".gemini/config/hooks.json"), r#"{"s":{"Stop":[{"type":"command","command":"~/ok.sh"}]}}"#).unwrap();
        let seats: Vec<_> = registry.iter().map(|a| a.seats().default_seat(&env)).collect();
        let issues = check(&env, &registry, &seats);
        let got: Vec<_> = issues.iter().map(|i| (i.title.as_str(), i.detail.as_str())).collect();
        assert_eq!(
            got,
            [
                ("Claude Code 有 2 个 hook 脚本跑不起来", "~/gone.sh（文件不存在）、~/plain.sh（没有执行权限）"),
                ("Codex 有 1 个 hook 脚本跑不起来", "~/gone.sh（文件不存在）"),
            ]
        );
    }
}
