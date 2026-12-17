//! JSON 配置的局部修改：保键序、保缩进、保未知字段。
use anyhow::{bail, Context, Result};
use serde::Serialize;
use serde_json::{Map, Value};

pub fn parse(text: &str) -> Result<Value> {
    if text.trim().is_empty() {
        return Ok(Value::Object(Map::new()));
    }
    let v: Value = serde_json::from_str(text).context("不是合法的 JSON，已停止修改")?;
    if !v.is_object() {
        bail!("配置的顶层不是对象，已停止修改");
    }
    Ok(v)
}

fn indent_of(text: &str) -> String {
    text.lines()
        .skip(1)
        .find(|l| !l.trim().is_empty())
        .map(|l| l.chars().take_while(|c| c.is_whitespace()).collect::<String>())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "  ".into())
}

/// 按原文件的缩进和行尾习惯输出
pub fn render(value: &Value, original: &str) -> Result<String> {
    let indent = indent_of(original);
    let mut buf = Vec::new();
    let fmt = serde_json::ser::PrettyFormatter::with_indent(indent.as_bytes());
    value.serialize(&mut serde_json::Serializer::with_formatter(&mut buf, fmt))?;
    let mut out = String::from_utf8(buf)?;
    if original.is_empty() || original.ends_with('\n') {
        out.push('\n');
    }
    Ok(out)
}

/// 局部修改入口：`edit` 只动自己负责的键，其余原样写回。
pub fn patch(original: &str, edit: impl FnOnce(&mut Map<String, Value>) -> Result<()>) -> Result<String> {
    let mut doc = parse(original)?;
    edit(doc.as_object_mut().expect("parse 保证顶层是对象"))?;
    render(&doc, original)
}

/// 取出（或新建）一个对象字段；字段存在但类型不对时报错，不覆盖。
pub fn object_entry<'a>(map: &'a mut Map<String, Value>, key: &str) -> Result<&'a mut Map<String, Value>> {
    map.entry(key)
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .with_context(|| format!("字段 {key} 不是对象，已停止修改"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 局部修改保留未知键_键序和缩进() {
        let src = "{\n    \"zeta\": [1, 2],\n    \"skillOverrides\": {\n        \"a\": \"off\"\n    },\n    \"未知\": {\"x\": null}\n}\n";
        let out = patch(src, |m| {
            object_entry(m, "skillOverrides")?.insert("b".into(), "on".into());
            Ok(())
        })
        .unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["zeta"], serde_json::json!([1, 2]));
        assert_eq!(v["未知"], serde_json::json!({"x": null}));
        assert_eq!(v["skillOverrides"], serde_json::json!({"a": "off", "b": "on"}));
        assert!(out.find("zeta").unwrap() < out.find("skillOverrides").unwrap());
        assert!(out.contains("\n    \"zeta\""));
    }

    #[test]
    fn 坏文件和类型不符都拒绝修改() {
        assert!(patch("{ not json", |_| Ok(())).is_err());
        assert!(patch("[]", |_| Ok(())).is_err());
        assert!(patch("{\"mcpServers\": []}", |m| object_entry(m, "mcpServers").map(|_| ())).is_err());
    }
}
