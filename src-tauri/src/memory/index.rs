//! 索引文件 `MEMORY.md` / `MEMORY_ARCHIVE.md`：哪些记忆被引用，以及增删单个链接。
use std::sync::LazyLock;

use regex::Regex;

pub const PINNED: &str = "MEMORY.md";
pub const ARCHIVED: &str = "MEMORY_ARCHIVE.md";
pub const FILES: [&str; 2] = [PINNED, ARCHIVED];

/// 一行并列多篇时的分隔符
const SEPARATOR: &str = " · ";

static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[([^\]]*)\]\(([^)\s]+)\)").unwrap());
/// 列表符号，后面可以跟一段以冒号结尾的小标题，例如 `- 存储与配置：`
static LEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*[-*+]\s+(?:[^\[\]]*[：:]\s*)?$").unwrap());

#[derive(Debug, PartialEq)]
pub struct IndexLink {
    pub title: String,
    pub file: String,
}

pub fn links(text: &str) -> Vec<IndexLink> {
    LINK.captures_iter(text).map(|c| IndexLink { title: c[1].into(), file: target(&c[2]) }).collect()
}

fn target(raw: &str) -> String {
    raw.split('#').next().unwrap_or(raw).trim_start_matches("./").replace("%20", " ")
}

pub fn append(text: &str, title: &str, file: &str, summary: &str) -> String {
    let gap = if text.is_empty() || text.ends_with('\n') { "" } else { "\n" };
    let title = title.replace(['[', ']'], " ");
    format!("{text}{gap}- [{}]({file}) {}\n", title.trim(), summary.trim())
}

pub struct Removal {
    pub text: String,
    /// 认不准边界、没有动的行号（按原文件，从 1 开始）
    pub leftover: Vec<usize>,
}

/// 去掉指向 `file` 的链接和它自己的说明，同一行的其它链接一个字都不动。
pub fn remove(text: &str, file: &str) -> Removal {
    let mut out = String::with_capacity(text.len());
    let mut leftover = vec![];
    for (i, line) in text.split_inclusive('\n').enumerate() {
        let (content, end) = line.strip_suffix('\n').map_or((line, ""), |l| (l, "\n"));
        if !links(content).iter().any(|l| l.file == file) {
            out.push_str(line);
            continue;
        }
        match without_link(content, file) {
            Some(Some(rest)) => {
                out.push_str(&rest);
                out.push_str(end);
            }
            Some(None) => {}
            None => {
                leftover.push(i + 1);
                out.push_str(line);
            }
        }
    }
    Removal { text: out, leftover }
}

/// `None`：改不干净；`Some(None)`：整行只有这一篇，整行去掉
fn without_link(line: &str, file: &str) -> Option<Option<String>> {
    let start = LINK.find(line)?.start();
    let (lead, rest) = line.split_at(start);
    let mut parts: Vec<&str> = rest.split(SEPARATOR).collect();
    while let Some(i) = parts.iter().position(|p| links(p).iter().any(|l| l.file == file)) {
        let alone = links(parts[i]).len() == 1 && parts[i].starts_with('[');
        // 后一段没有自己的链接，多半是这一篇的说明，删哪边都可能错
        let next_is_link = parts.get(i + 1).is_none_or(|p| p.starts_with('['));
        // 排在最前面时，它前面只能是列表符号和小标题，否则删掉会留下半句话
        let detached = i > 0 || LEAD.is_match(lead);
        if !(alone && next_is_link && detached) {
            return None;
        }
        parts.remove(i);
    }
    Some((!parts.is_empty()).then(|| format!("{lead}{}", parts.join(SEPARATOR))))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: &str = "- 存储：[甲](a.md) 真值 · [乙](b.md) 说明 · [丙](c.md)\n";

    #[test]
    fn 同一行只删对应的那一个() {
        let cut = |f| remove(LINE, f).text;
        assert_eq!(cut("a.md"), "- 存储：[乙](b.md) 说明 · [丙](c.md)\n");
        assert_eq!(cut("b.md"), "- 存储：[甲](a.md) 真值 · [丙](c.md)\n");
        assert_eq!(cut("c.md"), "- 存储：[甲](a.md) 真值 · [乙](b.md) 说明\n");
        assert_eq!(cut("没有.md"), LINE);
    }

    #[test]
    fn 别的段写法复杂不妨碍删干净的那一段() {
        let line = "- [甲](a.md) x · [乙](b.md)、[丙](c.md) y · [丁](d.md)\n";
        assert_eq!(remove(line, "a.md").text, "- [乙](b.md)、[丙](c.md) y · [丁](d.md)\n");
        assert_eq!(remove(line, "d.md").text, "- [甲](a.md) x · [乙](b.md)、[丙](c.md) y\n");
        assert_eq!(remove(line, "b.md").leftover, [1]);
    }

    #[test]
    fn 整行只有一篇时删整行_前后行不动() {
        let text = "## 标题\n- [甲](a.md) 说明\n- 小标题：[乙](./b.md)\n尾巴";
        assert_eq!(remove(text, "a.md").text, "## 标题\n- 小标题：[乙](./b.md)\n尾巴");
        assert_eq!(remove(text, "b.md").text, "## 标题\n- [甲](a.md) 说明\n尾巴");
    }

    #[test]
    fn 认不准边界的不动_报出行号() {
        for line in [
            "- [甲](a.md)、[乙](b.md) 一起看",
            "详见 [甲](a.md) 里的说明",
            "- [甲](a.md) 说明 · 没有链接的半句",
            "- 先看看 [甲](a.md) 再说",
            "| [甲](a.md) | 表格 |",
        ] {
            let text = format!("第一行\n{line}\n");
            let r = remove(&text, "a.md");
            assert_eq!((r.text.as_str(), r.leftover.as_slice()), (text.as_str(), &[2usize][..]), "{line}");
        }
    }

    #[test]
    fn 追加一行_补齐缺失的换行() {
        assert_eq!(append("x", "标题", "n.md", "说明"), "x\n- [标题](n.md) 说明\n");
        assert_eq!(append("", "标[题]", "n.md", ""), "- [标 题](n.md) \n");
    }
}
