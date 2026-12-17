//! 读 Markdown 头部 `---` 之间的字段。只读不写：要改的文件一律整篇编辑，不重新序列化。
//! 只覆盖实际出现的写法：单行、带引号、`>` / `|` 块，以及一层嵌套。

/// `key` 可以是顶层字段，也可以是 `metadata.type` 这样的一层嵌套
pub fn field(text: &str, key: &str) -> Option<String> {
    let lines = header(text)?;
    match key.split_once('.') {
        Some((parent, child)) => scalar(&children(&lines, parent)?, child),
        None => scalar(&lines, key),
    }
}

/// 正文：去掉头部之后的内容；没有头部就是全文
pub fn body(text: &str) -> &str {
    let Some(rest) = text.strip_prefix("---") else { return text };
    let Some(end) = rest.find("\n---") else { return text };
    rest[end + 4..].split_once('\n').map_or("", |(_, body)| body)
}

/// 写进头部的单行文本。带特殊字符时加双引号，保证读回来一致
pub fn quoted(value: &str) -> String {
    let plain = !value.is_empty()
        && value.trim() == value
        && !value.starts_with(|c: char| c.is_ascii_punctuation())
        && !value.contains([':', '#', '"', '\'', '\\', '\n'])
        && !matches!(value.to_ascii_lowercase().as_str(), "true" | "false" | "null" | "yes" | "no" | "~")
        && value.parse::<f64>().is_err();
    if plain {
        value.into()
    } else {
        format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\"").replace(['\r', '\n'], " "))
    }
}

fn header(text: &str) -> Option<Vec<&str>> {
    let body = text.strip_prefix("---")?;
    Some(body[..body.find("\n---")?].lines().collect())
}

fn indented(line: &str) -> bool {
    line.starts_with([' ', '\t'])
}

/// 某个字段下面缩进的那一块，去掉一层缩进
fn children<'a>(lines: &[&'a str], parent: &str) -> Option<Vec<&'a str>> {
    let start = lines.iter().position(|l| l.strip_prefix(parent).is_some_and(|rest| rest.trim_end() == ":"))?;
    let block: Vec<&str> = lines[start + 1..].iter().copied().take_while(|l| indented(l) || l.is_empty()).filter(|l| !l.is_empty()).collect();
    let depth = block.first().map(|l| l.len() - l.trim_start().len())?;
    Some(block.into_iter().map(|l| l.get(depth..).unwrap_or(l.trim_start())).collect())
}

fn scalar(lines: &[&str], key: &str) -> Option<String> {
    let prefix = format!("{key}:");
    let mut lines = lines.iter().copied();
    let first = lines.by_ref().find_map(|l| l.strip_prefix(&prefix))?.trim();
    let is_block = first.is_empty() || first.starts_with(['>', '|']);
    let mut parts = if is_block { vec![] } else { vec![first] };
    parts.extend(lines.take_while(|l| indented(l) || l.is_empty()).map(str::trim).filter(|l| !l.is_empty()));
    let joined = parts.join(" ");
    let value = match joined.chars().next() {
        Some('"') if joined.len() > 1 && joined.ends_with('"') => unescape(&joined[1..joined.len() - 1]),
        Some('\'') if joined.len() > 1 && joined.ends_with('\'') => joined[1..joined.len() - 1].replace("''", "'"),
        _ => joined,
    };
    (!value.is_empty()).then_some(value)
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match (c, chars.as_str().chars().next()) {
            ('\\', Some(next @ ('"' | '\\'))) => {
                out.push(next);
                chars.next();
            }
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 常见写法都能读出描述() {
        assert_eq!(field("---\nname: a\ndescription: 一句话\n---\n", "description").unwrap(), "一句话");
        assert_eq!(field("---\ndescription: \"带 \\\"引号\\\"\"\n---\n", "description").unwrap(), "带 \"引号\"");
        assert_eq!(field("---\ndescription: >-\n  第一行\n  第二行\nname: x\n---\n", "description").unwrap(), "第一行 第二行");
        assert_eq!(field("没有头部", "description"), None);
    }

    #[test]
    fn 一层嵌套和顶层字段互不混淆() {
        let text = "---\nname: a\nmetadata: \n  node_type: memory\n  type: feedback\n  modified: 2026-09-24T02:26:45.141Z\ndescription: 在后面\n---\n\n正文 type: x\n";
        assert_eq!(field(text, "metadata.type").unwrap(), "feedback");
        assert_eq!(field(text, "type"), None, "嵌套里的不算顶层");
        assert_eq!(field(text, "description").unwrap(), "在后面");
        assert_eq!(field("---\ntype: user\n---\n", "type").unwrap(), "user");
        assert_eq!(field("---\ntype: user\n---\n", "metadata.type"), None);
        assert_eq!(body(text), "\n正文 type: x\n");
        assert_eq!(body("没有头部"), "没有头部");
    }

    #[test]
    fn 写进去的文本能原样读回来() {
        for v in ["普通一句话", "带: 冒号", "带 \"引号\" 和 \\ 反斜杠", "#井号", "true", "12"] {
            assert_eq!(field(&format!("---\ndescription: {}\n---\n", quoted(v)), "description").unwrap(), v);
        }
    }
}
