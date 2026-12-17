//! 共享记忆目录：一篇一个 `.md`，外加两份索引。
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::document::{self, Document, SavePlan};
use super::index;
use crate::infra::env::Env;
use crate::infra::frontmatter;
use crate::infra::fs_tx::{Category, ChangePlan, TxBuilder};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum IndexState {
    /// 在 MEMORY.md 里，每次会话都会读到
    Pinned,
    /// 只在 MEMORY_ARCHIVE.md 里，按需查找
    Archived,
    Unindexed,
    /// 索引文件自己
    Index,
}

#[derive(Serialize, Debug)]
pub struct MemoryEntry {
    pub file: String,
    /// `[[name]]` 引用的就是它
    pub name: String,
    pub title: String,
    pub description: String,
    /// user / feedback / project / reference；没写就是空
    pub kind: String,
    pub state: IndexState,
    /// 文件修改时间，不看 frontmatter 里手写的
    pub modified: Option<i64>,
}

#[derive(Serialize)]
pub struct MemoryOverview {
    pub dir: String,
    pub exists: bool,
    pub entries: Vec<MemoryEntry>,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct SearchHit {
    pub file: String,
    pub snippet: String,
}

pub const KINDS: [&str; 4] = ["feedback", "project", "reference", "user"];

#[derive(Deserialize, Debug)]
pub struct NewMemory {
    pub name: String,
    pub title: String,
    pub description: String,
    pub kind: String,
    pub body: String,
    /// 同时在 MEMORY.md 里加一行
    pub pin: bool,
}

pub struct SharedMemory<'a> {
    env: &'a Env,
    dir: PathBuf,
}

/// 界面只传文件名。带路径、隐藏文件、非 Markdown 一律不认
fn check_name(file: &str) -> Result<()> {
    let plain = !file.contains(['/', '\\', '\0']) && !file.contains("..") && !file.starts_with('.');
    ensure!(plain && file.len() > 3 && file.ends_with(".md"), "文件名不合法：{file}");
    Ok(())
}

impl<'a> SharedMemory<'a> {
    pub fn new(env: &'a Env, dir: PathBuf) -> Self {
        Self { env, dir }
    }

    /// 文件名 → 真实路径。软链指到目录外的也不放行
    pub fn locate(&self, file: &str) -> Result<PathBuf> {
        check_name(file)?;
        let root = self.dir.canonicalize().context("记忆目录不存在")?;
        let path = root.join(file).canonicalize().with_context(|| format!("找不到 {file}"))?;
        ensure!(path.parent() == Some(root.as_path()) && path.is_file(), "{file} 不在记忆目录里");
        Ok(path)
    }

    fn files(&self) -> Vec<(String, PathBuf)> {
        let Ok(rd) = std::fs::read_dir(&self.dir) else { return vec![] };
        let names = rd.flatten().filter_map(|e| e.file_name().into_string().ok());
        let mut files: Vec<_> = names.filter_map(|n| Some((n.clone(), self.locate(&n).ok()?))).collect();
        files.sort();
        files
    }

    fn index(&self, file: &str) -> String {
        std::fs::read_to_string(self.dir.join(file)).unwrap_or_default()
    }

    pub fn overview(&self) -> MemoryOverview {
        let pinned = index::links(&self.index(index::PINNED));
        let archived = index::links(&self.index(index::ARCHIVED));
        let titles: HashMap<&str, &str> = archived.iter().chain(&pinned).map(|l| (l.file.as_str(), l.title.as_str())).collect();
        let names = |links: &[index::IndexLink]| links.iter().map(|l| l.file.clone()).collect::<HashSet<_>>();
        let (pinned, archived) = (names(&pinned), names(&archived));
        let state = |file: &str| match file {
            f if index::FILES.contains(&f) => IndexState::Index,
            f if pinned.contains(f) => IndexState::Pinned,
            f if archived.contains(f) => IndexState::Archived,
            _ => IndexState::Unindexed,
        };
        let entries = self
            .files()
            .into_iter()
            .map(|(file, path)| {
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                let name = frontmatter::field(&text, "name").unwrap_or_else(|| stem(&file).into());
                MemoryEntry {
                    state: state(&file),
                    title: match file.as_str() {
                        index::PINNED => "常驻索引".into(),
                        index::ARCHIVED => "归档索引".into(),
                        f => titles.get(f).filter(|t| !t.is_empty()).map_or_else(|| name.clone(), |t| (*t).into()),
                    },
                    description: frontmatter::field(&text, "description").unwrap_or_default(),
                    kind: frontmatter::field(&text, "metadata.type").or_else(|| frontmatter::field(&text, "type")).unwrap_or_default(),
                    modified: document::modified(&path),
                    name,
                    file,
                }
            })
            .collect();
        MemoryOverview { dir: self.env.tilde(&self.dir), exists: self.dir.is_dir(), entries }
    }

    /// 空格分开的词都要命中，范围是文件名、标题、摘要和正文
    pub fn search(&self, query: &str) -> Vec<SearchHit> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        if words.is_empty() {
            return vec![];
        }
        let titles: HashMap<String, String> = self.overview().entries.into_iter().map(|e| (e.file, e.title)).collect();
        self.files()
            .into_iter()
            .filter_map(|(file, path)| {
                let text = std::fs::read_to_string(path).ok()?;
                let head = format!("{file} {}", titles.get(&file).map_or("", String::as_str)).to_lowercase();
                let lower = text.to_lowercase();
                words.iter().all(|w| head.contains(w) || lower.contains(w)).then(|| SearchHit { snippet: snippet(&text, &words), file })
            })
            .collect()
    }

    pub fn read(&self, file: &str) -> Result<Document> {
        let path = self.locate(file)?;
        document::read(&path, self.env.tilde(&path))
    }

    pub fn plan_save(&self, file: &str, text: String, base_hash: &str) -> Result<SavePlan> {
        let path = self.locate(file)?;
        let mut tx = self.tx(format!("修改记忆 {}", stem(file)));
        tx.describe(format!("保存对 {file} 的修改。"));
        document::plan_save(tx, &path, text, base_hash)
    }

    pub fn plan_create(&self, new: &NewMemory) -> Result<ChangePlan> {
        let name = new.name.trim();
        let valid = (1..=80).contains(&name.chars().count()) && name.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_');
        ensure!(valid, "名称只能用文字、数字、连字符和下划线，最长 80 个字");
        ensure!(KINDS.contains(&new.kind.as_str()), "不支持的类型：{}", new.kind);
        ensure!(!new.description.trim().is_empty(), "请填写摘要，以后靠它判断要不要打开这篇");
        let file = format!("{name}.md");
        // APFS 默认不分大小写，按路径是否存在判断才可靠
        let path = self.dir.join(&file);
        ensure!(!index::FILES.contains(&file.as_str()) && std::fs::symlink_metadata(&path).is_err(), "{file} 已经存在，请换一个名称");
        let description = frontmatter::quoted(new.description.trim());
        let text = format!("---\nname: {}\ndescription: {description}\nmetadata:\n  type: {}\n---\n\n{}\n", frontmatter::quoted(name), new.kind, new.body.trim());
        let mut tx = self.tx(format!("新建记忆 {name}"));
        tx.mkdir(&self.dir);
        tx.write(&path, text)?;
        if new.pin {
            let title = if new.title.trim().is_empty() { name } else { new.title.trim() };
            let summary = new.description.split_whitespace().collect::<Vec<_>>().join(" ");
            tx.edit(&self.dir.join(index::PINNED), |text| Ok(index::append(text, title, &file, &summary)))?;
        }
        Ok(tx.finish())
    }

    /// 在常驻索引（MEMORY.md）与归档索引（MEMORY_ARCHIVE.md）之间一键切换
    pub fn plan_set_index(&self, file: &str, target: IndexState) -> Result<ChangePlan> {
        ensure!(!index::FILES.contains(&file), "索引文件本身不能改索引状态");
        ensure!(matches!(target, IndexState::Pinned | IndexState::Archived | IndexState::Unindexed), "不支持的索引状态");
        let path = self.locate(file)?;
        let entry = self.overview().entries.into_iter().find(|e| e.file == file).context("找不到这篇记忆")?;
        let action = match target {
            IndexState::Pinned => "加入常驻索引",
            IndexState::Archived => "移入归档索引",
            IndexState::Unindexed => "移出索引",
            IndexState::Index => unreachable!(),
        };
        let mut tx = self.tx(format!("{action} {}", stem(file)));
        tx.describe(format!("把 {file} {action}。记忆正文不动。"));
        let dest = match target {
            IndexState::Pinned => Some(index::PINNED),
            IndexState::Archived => Some(index::ARCHIVED),
            _ => None,
        };
        for name in index::FILES {
            if Some(name) == dest {
                continue;
            }
            let index_path = self.dir.join(name);
            let Some(text) = tx.read(&index_path)? else { continue };
            let removal = index::remove(&text, file);
            tx.write(&index_path, removal.text)?;
            if !removal.leftover.is_empty() {
                let lines: Vec<_> = removal.leftover.iter().map(ToString::to_string).collect();
                tx.warn(format!("{name} 第 {} 行未能自动清理干净，请稍后手动看一下", lines.join("、")));
            }
        }
        if let Some(dest_name) = dest {
            let dest_path = self.dir.join(dest_name);
            let current = tx.read(&dest_path)?.unwrap_or_default();
            if !index::links(&current).iter().any(|l| l.file == file) {
                let title = if entry.title.trim().is_empty() { stem(file) } else { entry.title.trim() };
                let summary = entry.description.split_whitespace().collect::<Vec<_>>().join(" ");
                tx.write(&dest_path, index::append(&current, title, file, &summary))?;
            }
        }
        let _ = path;
        Ok(tx.finish())
    }

    /// 连同索引里指向它的链接一起删，避免留下死链
    pub fn plan_delete(&self, file: &str) -> Result<ChangePlan> {
        ensure!(!index::FILES.contains(&file), "索引文件不能删除");
        let path = self.locate(file)?;
        let mut tx = self.tx(format!("删除记忆 {}", stem(file)));
        tx.describe(format!("删除 {file}，并去掉索引里指向它的链接，同一行的其它记忆不受影响。"));
        for name in index::FILES {
            let index_path = self.dir.join(name);
            let Some(text) = tx.read(&index_path)? else { continue };
            let removal = index::remove(&text, file);
            tx.write(&index_path, removal.text)?;
            if !removal.leftover.is_empty() {
                let lines: Vec<_> = removal.leftover.iter().map(ToString::to_string).collect();
                tx.warn(format!("{name} 第 {} 行也提到了它，不能干净地自动去掉，删除后请手动改一下", lines.join("、")));
            }
        }
        let mentions = self.mentions(file, &path);
        if !mentions.is_empty() {
            tx.warn(format!("还有 {} 篇记忆引用了它，删除后这些引用会失效：{}", mentions.len(), mentions.join("、")));
        }
        tx.delete(&path)?;
        Ok(tx.finish())
    }

    fn mentions(&self, file: &str, path: &Path) -> Vec<String> {
        let own = std::fs::read_to_string(path).ok().and_then(|t| frontmatter::field(&t, "name"));
        let marks: Vec<String> = [Some(stem(file).to_string()), own].into_iter().flatten().map(|n| format!("[[{n}]]")).collect();
        let others = self.files().into_iter().filter(|(f, _)| f != file && !index::FILES.contains(&f.as_str()));
        others
            .filter(|(_, p)| std::fs::read_to_string(p).is_ok_and(|t| marks.iter().any(|m| t.contains(m))))
            .map(|(f, _)| stem(&f).to_string())
            .collect()
    }

    fn tx(&self, title: String) -> TxBuilder<'a> {
        let mut tx = TxBuilder::new(self.env, title);
        tx.categorize(Category::Memory);
        tx
    }
}

fn stem(file: &str) -> &str {
    file.strip_suffix(".md").unwrap_or(file)
}

/// 取第一处命中的那一行，前后各留一小段
fn snippet(text: &str, words: &[String]) -> String {
    const BEFORE: usize = 24;
    const LENGTH: usize = 110;
    let body = frontmatter::body(text);
    let hit = body.lines().chain(text.lines()).find_map(|line| {
        let lower = line.to_lowercase();
        let at = words.iter().filter_map(|w| lower.find(w.as_str())).min()?;
        Some((line.trim(), lower[..at].chars().count()))
    });
    let Some((line, at)) = hit else { return String::new() };
    let start = at.saturating_sub(BEFORE);
    let part: String = line.chars().skip(start).take(LENGTH).collect();
    let (head, tail) = (if start > 0 { "…" } else { "" }, if line.chars().count() > start + LENGTH { "…" } else { "" });
    format!("{head}{part}{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infra::fs_tx::{hash, ChangeService};
    use std::os::unix::fs::symlink;

    fn fixture() -> (tempfile::TempDir, Env, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().canonicalize().unwrap();
        let env = Env { app_data: home.join("data"), home: home.clone() };
        let dir = home.join(".agents/memory");
        std::fs::create_dir_all(dir.join(".obsidian")).unwrap();
        let memory = |name: &str, kind: &str, body: &str| {
            std::fs::write(dir.join(format!("{name}.md")), format!("---\nname: {name}\ndescription: {name} 的摘要\nmetadata:\n  node_type: memory\n  type: {kind}\n---\n\n{body}\n")).unwrap();
        };
        memory("a", "feedback", "正文甲，密码是 password: hunter2");
        memory("b", "project", "见 [[a]]");
        memory("c", "reference", "Redis 升级");
        std::fs::write(dir.join("MEMORY.md"), "## 索引\n- 组：[甲标题](a.md) 说明 · [乙标题](b.md)\n").unwrap();
        std::fs::write(dir.join("MEMORY_ARCHIVE.md"), "- [甲旧标题](a.md)\n- [丙标题](c.md) 说明\n").unwrap();
        std::fs::write(dir.join("d.md"), "没有头部").unwrap();
        std::fs::write(dir.join(".hidden.md"), "x").unwrap();
        std::fs::write(dir.join("note.txt"), "x").unwrap();
        (d, env, dir)
    }

    #[test]
    fn 索引分三态_标题取自索引_类型读嵌套字段() {
        let (_d, env, dir) = fixture();
        let o = SharedMemory::new(&env, dir).overview();
        let got: Vec<_> = o.entries.iter().map(|e| (e.file.as_str(), e.title.as_str(), e.kind.as_str(), e.state)).collect();
        assert_eq!(
            got,
            [
                ("MEMORY.md", "常驻索引", "", IndexState::Index),
                ("MEMORY_ARCHIVE.md", "归档索引", "", IndexState::Index),
                ("a.md", "甲标题", "feedback", IndexState::Pinned),
                ("b.md", "乙标题", "project", IndexState::Pinned),
                ("c.md", "丙标题", "reference", IndexState::Archived),
                ("d.md", "d", "", IndexState::Unindexed),
            ]
        );
        assert!(o.entries.iter().all(|e| e.modified.is_some()));
    }

    #[test]
    fn 搜索覆盖标题和正文_多个词都要命中() {
        let (_d, env, dir) = fixture();
        let memory = SharedMemory::new(&env, dir);
        let files = |q: &str| memory.search(q).into_iter().map(|h| h.file).collect::<Vec<_>>();
        assert_eq!(files("redis"), ["c.md"]);
        assert_eq!(memory.search("redis")[0].snippet, "Redis 升级");
        assert_eq!(files("丙标题 升级"), ["c.md"]);
        assert!(files("不存在的词").is_empty() && files("  ").is_empty());
    }

    #[test]
    fn 越界_隐藏文件和非_md_都拒绝() {
        let (_d, env, dir) = fixture();
        std::fs::write(env.home.join("secret.md"), "x").unwrap();
        symlink(env.home.join("secret.md"), dir.join("link.md")).unwrap();
        let memory = SharedMemory::new(&env, dir.clone());
        for bad in ["../secret.md", "/etc/hosts.md", "..", ".hidden.md", "note.txt", "link.md", "x/../a.md", "", ".md", "nope.md"] {
            assert!(memory.read(bad).is_err(), "{bad}");
            assert!(memory.plan_save(bad, "x".into(), "").is_err(), "{bad}");
            assert!(memory.plan_delete(bad).is_err(), "{bad}");
        }
        assert!(memory.overview().entries.iter().all(|e| e.file != "link.md" && e.file != ".hidden.md"));
    }

    #[test]
    fn 编辑期间被别人改过就拒绝_原文不打码() {
        let (_d, env, dir) = fixture();
        let memory = SharedMemory::new(&env, dir.clone());
        let doc = memory.read("a.md").unwrap();
        assert!(doc.text.contains("hunter2"), "编辑用的原文必须完整");
        std::fs::write(dir.join("a.md"), "别人改的").unwrap();
        let SavePlan::Conflict(c) = memory.plan_save("a.md", "我改的".into(), &doc.hash).unwrap() else { panic!("应该报冲突") };
        assert_eq!(c.current_hash, hash("别人改的"));
        assert_eq!(std::fs::read_to_string(dir.join("a.md")).unwrap(), "别人改的");
        let SavePlan::Ready(plan) = memory.plan_save("a.md", "我改的 token: abcdef".into(), &c.current_hash).unwrap() else { panic!("应该能保存") };
        let svc = ChangeService::new(env.clone());
        let done = svc.execute(&plan).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("a.md")).unwrap(), "我改的 token: abcdef");
        svc.execute(&svc.plan_restore(&done.backup_id).unwrap()).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("a.md")).unwrap(), "别人改的");
    }

    #[test]
    fn 新建写好头部并加进索引_可以不加() {
        let (_d, env, dir) = fixture();
        let memory = SharedMemory::new(&env, dir.clone());
        let new = |name: &str, pin| NewMemory {
            name: name.into(),
            title: "新标题".into(),
            description: "一句: 话".into(),
            kind: "user".into(),
            body: "正文".into(),
            pin,
        };
        let before = std::fs::read_to_string(dir.join("MEMORY.md")).unwrap();
        ChangeService::new(env.clone()).execute(&memory.plan_create(&new("e", true)).unwrap()).unwrap();
        let text = std::fs::read_to_string(dir.join("e.md")).unwrap();
        assert_eq!(text, "---\nname: e\ndescription: \"一句: 话\"\nmetadata:\n  type: user\n---\n\n正文\n");
        assert_eq!(std::fs::read_to_string(dir.join("MEMORY.md")).unwrap(), format!("{before}- [新标题](e.md) 一句: 话\n"));
        let e = memory.overview().entries.into_iter().find(|e| e.file == "e.md").unwrap();
        assert_eq!((e.kind.as_str(), e.description.as_str(), e.state), ("user", "一句: 话", IndexState::Pinned));
        assert_eq!(memory.plan_create(&new("f", false)).unwrap().ops.len(), 1);
        for bad in ["a", "../x", "x/y", "", "MEMORY"] {
            assert!(memory.plan_create(&new(bad, true)).is_err(), "{bad}");
        }
    }

    #[test]
    fn 删除时两份索引只去掉这一篇_提示还有谁引用它_可撤销() {
        let (_d, env, dir) = fixture();
        let memory = SharedMemory::new(&env, dir.clone());
        let plan = memory.plan_delete("a.md").unwrap();
        assert!(plan.warnings.iter().any(|w| w.contains("引用了它") && w.contains('b')));
        let svc = ChangeService::new(env.clone());
        let done = svc.execute(&plan).unwrap();
        assert!(!dir.join("a.md").exists());
        assert_eq!(std::fs::read_to_string(dir.join("MEMORY.md")).unwrap(), "## 索引\n- 组：[乙标题](b.md)\n");
        assert_eq!(std::fs::read_to_string(dir.join("MEMORY_ARCHIVE.md")).unwrap(), "- [丙标题](c.md) 说明\n");
        svc.execute(&svc.plan_restore(&done.backup_id).unwrap()).unwrap();
        assert!(dir.join("a.md").exists());
        assert!(memory.plan_delete("MEMORY.md").is_err());
    }

    #[test]
    fn 记忆可在常驻_归档_未入索引间一键切换且可撤销() {
        let (_d, env, dir) = fixture();
        let memory = SharedMemory::new(&env, dir.clone());
        let svc = ChangeService::new(env.clone());

        // c.md: archived -> pinned
        let done = svc.execute(&memory.plan_set_index("c.md", IndexState::Pinned).unwrap()).unwrap();
        let state = |f: &str| memory.overview().entries.into_iter().find(|e| e.file == f).unwrap().state;
        assert_eq!(state("c.md"), IndexState::Pinned);
        assert!(std::fs::read_to_string(dir.join("MEMORY.md")).unwrap().contains("(c.md)"));
        assert!(!std::fs::read_to_string(dir.join("MEMORY_ARCHIVE.md")).unwrap().contains("(c.md)"));

        // undo restores archived
        svc.execute(&svc.plan_restore(&done.backup_id).unwrap()).unwrap();
        assert_eq!(state("c.md"), IndexState::Archived);

        // a.md: pinned -> archived -> unindexed
        svc.execute(&memory.plan_set_index("a.md", IndexState::Archived).unwrap()).unwrap();
        assert_eq!(state("a.md"), IndexState::Archived);
        svc.execute(&memory.plan_set_index("a.md", IndexState::Unindexed).unwrap()).unwrap();
        assert_eq!(state("a.md"), IndexState::Unindexed);
        assert!(memory.plan_set_index("MEMORY.md", IndexState::Archived).is_err());
    }
}
