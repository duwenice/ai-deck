//! 三家共用：从 hook 配置里取出命令，并认出命令要跑的脚本文件。只读，不改任何 hook。
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::infra::env::Env;

/// 三家的嵌套层次不同，但每条 hook 都是带 `command` 字符串的对象
pub fn commands_in(hooks: &Value) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    collect(hooks, &mut out);
    out
}

fn collect(v: &Value, out: &mut BTreeSet<String>) {
    match v {
        Value::Object(map) => {
            out.extend(map.get("command").and_then(Value::as_str).map(String::from));
            map.values().for_each(|v| collect(v, out));
        }
        Value::Array(list) => list.iter().for_each(|v| collect(v, out)),
        _ => {}
    }
}

/// hook 文件里的全部命令；文件不存在或格式不对就当没有
pub fn commands_of_file(path: &Path) -> Vec<String> {
    let hooks = std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok());
    hooks.map(|v| commands_in(&v).into_iter().collect()).unwrap_or_default()
}

#[derive(Debug, PartialEq)]
pub struct Script {
    pub path: PathBuf,
    /// 直接运行的要有执行权限；`sh x.sh` 这样交给解释器的不用
    pub direct: bool,
}

const INTERPRETERS: [&str; 10] = ["sh", "bash", "zsh", "dash", "node", "bun", "python", "python3", "ruby", "perl"];

/// 命令以脚本路径开头，或是「解释器 + 脚本路径」时取出脚本；内联 shell 等其它写法不判断
pub fn script_of(env: &Env, command: &str) -> Option<Script> {
    let (first, rest) = next_word(command)?;
    let interpreter = INTERPRETERS.contains(&first.rsplit('/').next()?);
    let word = if interpreter { next_word(rest)?.0 } else { first };
    let home = env.home.display().to_string();
    let path = match word.strip_prefix("~/") {
        Some(rest) => format!("{home}/{rest}"),
        None => word.replace("${HOME}", "$HOME").replace("${HOME-}", "$HOME").replace("$HOME", &home),
    };
    // 还带着别的变量时不知道指向哪
    (path.starts_with('/') && !path.contains('$')).then(|| Script { path: path.into(), direct: !interpreter })
}

/// 取第一个词，认得成对的引号。词里混着 `;`、`|` 等符号的是内联 shell，返回空
fn next_word(text: &str) -> Option<(String, &str)> {
    let text = text.trim_start();
    let (mut word, mut quote) = (String::new(), None);
    for (i, c) in text.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => word.push(c),
            (None, '"' | '\'') => quote = Some(c),
            (None, c) if c.is_whitespace() => return Some((word, &text[i..])),
            (None, ';' | '|' | '&' | '(' | ')' | '<' | '>' | '`') => return None,
            (None, c) => word.push(c),
        }
    }
    (quote.is_none() && !word.is_empty()).then_some((word, ""))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn script(command: &str) -> Option<(String, bool)> {
        let env = Env { home: "/h".into(), app_data: "/h/data".into() };
        script_of(&env, command).map(|s| (s.path.display().to_string(), s.direct))
    }

    #[test]
    fn 认得直接运行和交给解释器的脚本() {
        assert_eq!(script(r#""$HOME/a b/x.sh" --flag"#), Some(("/h/a b/x.sh".into(), true)));
        assert_eq!(script("~/x.sh"), Some(("/h/x.sh".into(), true)));
        assert_eq!(script(r#"/bin/sh "${HOME}/x.sh""#), Some(("/h/x.sh".into(), false)));
        assert_eq!(script("python3 /a/x.py arg"), Some(("/a/x.py".into(), false)));
    }

    #[test]
    fn 内联命令_相对路径和未知变量不判断() {
        for c in ["/bin/sh -c 'rex x'", "if [ -f /a ]; then /a; fi", "rex session", ": x=2; /a/b", "\"$PLUGIN_ROOT/x.sh\"", "", "node -e 1"] {
            assert_eq!(script(c), None, "{c}");
        }
    }

    #[test]
    fn 三家的嵌套写法都能取到命令() {
        let claude = serde_json::json!({"PreToolUse": [{"matcher": "*", "hooks": [{"type": "command", "command": "a"}]}]});
        let agy = serde_json::json!({"status": {"Stop": [{"type": "command", "command": "b"}]}});
        assert_eq!(commands_in(&claude).into_iter().chain(commands_in(&agy)).collect::<Vec<_>>(), ["a", "b"]);
    }
}
