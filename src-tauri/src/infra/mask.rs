//! 敏感信息脱敏。进前端的配置文本默认都要先过这里。
use std::sync::LazyLock;

use regex::{Captures, Regex};

pub const MASK: &str = "••••••";

static URL_CREDENTIAL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(://[^/\s:@'\x22]+:)[^/\s@'\x22]+@").unwrap());
static QUERY_SECRET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)([?&](?:[a-z_-]*(?:token|key|secret|password|sig)[a-z_-]*)=)[^&\s'\x22]+").unwrap()
});
static KEYED_SECRET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)(["']?[a-z0-9_.-]*(?:token|secret|password|passwd|api[_-]?key|access[_-]?key|authorization|credential|cookie|private[_-]?key)[a-z0-9_.-]*["']?\s*[:=]\s*)("(?:[^"\\]|\\.)*"|'[^']*'|[^\s,}\]]+)"#,
    )
    .unwrap()
});
static BARE_SECRET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(bearer\s+)[a-z0-9._~+/=-]{8,}|\b(sk-|ghp_|gho_|xox[bap]-|AIza|eyJ)[A-Za-z0-9._-]{12,}").unwrap()
});

/// 对一段自由文本脱敏：URL 里的密码、query 里的密钥、`xxx_token = ...`、裸 token。
pub fn text(input: &str) -> String {
    let s = URL_CREDENTIAL.replace_all(input, |c: &Captures| format!("{}{MASK}@", &c[1]));
    let s = QUERY_SECRET.replace_all(&s, |c: &Captures| format!("{}{MASK}", &c[1]));
    // 先处理 `Bearer xxx`，否则按键名匹配时只会遮住 Bearer 这个词
    let s = BARE_SECRET
        .replace_all(&s, |c: &Captures| {
            let head = c.get(1).or_else(|| c.get(2)).map_or("", |m| m.as_str());
            format!("{head}{MASK}")
        });
    let s = KEYED_SECRET.replace_all(&s, |c: &Captures| {
        // 布尔和数字不是密钥，例如 max_output_tokens = 1000
        let value = c[2].trim_matches(['"', '\'']);
        if value.is_empty() || value == "true" || value == "false" || value.parse::<f64>().is_ok() {
            return c[0].to_string();
        }
        match c[2].chars().next() {
            Some(q @ ('"' | '\'')) => format!("{}{q}{MASK}{q}", &c[1]),
            _ => format!("{}{MASK}", &c[1]),
        }
    });
    s.into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 连接串和各类_token_都会被遮住() {
        assert_eq!(text("postgresql://u:p4ss@h:1/db"), format!("postgresql://u:{MASK}@h:1/db"));
        assert_eq!(text(r#"  "API_TOKEN": "abc","#), format!(r#"  "API_TOKEN": "{MASK}","#));
        assert_eq!(text("experimental_bearer_token = \"abc def\""), format!("experimental_bearer_token = \"{MASK}\""));
        assert!(!text("Authorization: Bearer abcdefghijk").contains("abcdefghijk"));
        assert!(!text("https://x.com/mcp?api_key=zzz&a=1").contains("zzz"));
    }

    #[test]
    fn 普通配置不误伤() {
        for s in ["\"DO_NOT_TRACK\": \"1\"", "max_output_tokens = 1000", "command = \"node\""] {
            assert_eq!(text(s), s);
        }
    }
}
