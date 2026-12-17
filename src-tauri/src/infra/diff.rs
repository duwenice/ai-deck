use serde::Serialize;
use similar::{ChangeTag, TextDiff};

use super::mask;

#[derive(Serialize, Clone, Debug)]
pub struct DiffLine {
    /// `+` / `-` / ` ` / `@`（段落分隔）
    pub tag: char,
    pub text: String,
}

/// 生成带 3 行上下文的差异，行内容已脱敏。
pub fn lines(before: &str, after: &str) -> Vec<DiffLine> {
    let diff = TextDiff::from_lines(before, after);
    let mut out = Vec::new();
    for (i, group) in diff.grouped_ops(3).iter().enumerate() {
        if i > 0 {
            out.push(DiffLine { tag: '@', text: "⋯".into() });
        }
        for change in group.iter().flat_map(|op| diff.iter_changes(op)) {
            let tag = match change.tag() {
                ChangeTag::Delete => '-',
                ChangeTag::Insert => '+',
                ChangeTag::Equal => ' ',
            };
            out.push(DiffLine { tag, text: mask::text(change.value().trim_end_matches('\n')) });
        }
    }
    out
}
