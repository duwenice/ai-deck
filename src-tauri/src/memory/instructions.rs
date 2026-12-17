//! 各 Agent 每次会话都会读的指令文件：账号级、工作区级，以及手动添加的。
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{ensure, Context, Result};
use serde::Serialize;

use super::document::{self, Document, SavePlan};
use crate::core::registry::AgentRegistry;
use crate::core::{InstructionProvider, Seat};
use crate::infra::env::Env;
use crate::infra::fs_tx::{hash, Category, TxBuilder};
use crate::infra::shell;

/// 从活跃项目往上找几层。工作区级文件通常放在一堆仓库的共同父目录里
const WORKSPACE_LEVELS: usize = 2;

#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// 账号级，对这个账号的所有会话生效
    Global,
    /// 工作区级，只对这个目录下的会话生效
    Workspace,
    /// 手动添加
    Extra,
}

#[derive(Serialize, Debug)]
pub struct InstructionFile {
    /// 由路径算出来的编号，界面只能用它指代文件
    pub id: String,
    /// 手动添加的不知道属于谁
    pub agent: Option<String>,
    pub label: String,
    pub path: String,
    pub scope: Scope,
    pub exists: bool,
    pub modified: Option<i64>,
    #[serde(skip)]
    pub real: PathBuf,
}

pub struct Instructions<'a> {
    pub env: &'a Env,
    pub registry: &'a AgentRegistry,
    pub seats: &'a [Seat],
    pub working_dir: PathBuf,
    pub extra: &'a [String],
}

impl Instructions<'_> {
    pub fn list(&self) -> Vec<InstructionFile> {
        let mut out: Vec<InstructionFile> = vec![];
        let mut seen = HashSet::new();
        let mut push = |agent: Option<&str>, label: String, path: PathBuf, scope: Scope| {
            let real = path.canonicalize().unwrap_or_else(|_| path.clone());
            if seen.insert(real.clone()) {
                out.push(InstructionFile {
                    id: hash(&real.display().to_string())[..16].into(),
                    agent: agent.map(Into::into),
                    label,
                    path: self.env.tilde(&path),
                    scope,
                    exists: real.is_file(),
                    modified: document::modified(&real),
                    real,
                });
            }
        };
        for (agent, name, provider, seat) in self.providers() {
            push(Some(agent), seat.label(name), provider.instruction_file(self.env, seat), Scope::Global);
        }
        for (agent, _, provider, seat) in self.providers() {
            for file in self.workspace_files(provider, seat) {
                let dir = file.parent().and_then(Path::file_name).unwrap_or_default().to_string_lossy().into_owned();
                push(Some(agent), format!("工作区 {dir}"), file, Scope::Workspace);
            }
        }
        for raw in self.extra {
            let path = self.env.expand(raw);
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            push(None, name, path, Scope::Extra);
        }
        out
    }

    fn providers(&self) -> impl Iterator<Item = (&'static str, &'static str, &dyn InstructionProvider, &Seat)> {
        self.seats.iter().filter(|s| s.home.is_dir()).filter_map(|seat| {
            let agent = self.registry.get(&seat.agent).ok()?;
            let info = agent.info();
            Some((info.id, info.name, agent.instructions()?, seat))
        })
    }

    /// 两条线索：新会话的启动目录一路往上，以及用过的项目往上一两层
    fn workspace_files(&self, provider: &dyn InstructionProvider, seat: &Seat) -> Vec<PathBuf> {
        let Some(name) = provider.workspace_file_name() else { return vec![] };
        let home = &self.env.home;
        let inside = |dir: &&Path| dir.starts_with(home);
        let mut dirs: Vec<PathBuf> = self.working_dir.ancestors().take_while(inside).map(Into::into).collect();
        for project in provider.active_workspaces(self.env, seat) {
            dirs.extend(project.ancestors().skip(1).take(WORKSPACE_LEVELS).take_while(inside).map(PathBuf::from));
        }
        let mut seen = HashSet::new();
        dirs.into_iter().filter(|d| seen.insert(d.clone())).map(|d| d.join(name)).filter(|f| f.is_file()).collect()
    }

    /// 重新枚举后按编号匹配，界面传不进任意路径
    fn find(&self, id: &str) -> Result<InstructionFile> {
        self.list().into_iter().find(|f| f.id == id).context("找不到这个指令文件，请刷新后再试")
    }

    pub fn read(&self, id: &str) -> Result<Document> {
        let file = self.find(id)?;
        document::read(&file.real, file.path)
    }

    pub fn plan_save(&self, id: &str, text: String, base_hash: &str) -> Result<SavePlan> {
        let file = self.find(id)?;
        let mut tx = TxBuilder::new(self.env, format!("修改指令文件 {}", file.path));
        tx.categorize(Category::Memory);
        tx.describe(format!("保存对 {} 的修改，新开的会话会读到。", file.path));
        document::plan_save(tx, &file.real, text, base_hash)
    }

    pub fn reveal(&self, id: &str) -> Result<()> {
        let file = self.find(id)?;
        ensure!(file.exists, "这个文件还没有创建");
        shell::reveal(&file.real)
    }

    /// 校验要手动添加的文件，返回存进设置里的写法
    pub fn check_extra(&self, raw: &str) -> Result<String> {
        let path = self.env.expand(raw.trim());
        ensure!(path.is_absolute(), "请填写完整路径，例如 ~/work/CLAUDE.md");
        let real = path.canonicalize().with_context(|| format!("文件不存在：{raw}"))?;
        let name = real.file_name().unwrap_or_default().to_string_lossy();
        ensure!(real.is_file() && name.ends_with(".md") && !name.starts_with('.'), "只能添加 Markdown 文件（.md）");
        ensure!(!self.list().iter().any(|f| f.real == real), "这个文件已经在列表里");
        Ok(self.env.tilde(&path))
    }

    /// 从设置里去掉一个手动添加的文件，返回剩下的
    pub fn without(&self, id: &str) -> Result<Vec<String>> {
        let file = self.find(id)?;
        ensure!(file.scope == Scope::Extra, "只有手动添加的文件能从列表移除");
        Ok(self.extra.iter().filter(|raw| self.env.tilde(&self.env.expand(raw)) != file.path).cloned().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, Env, AgentRegistry) {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().canonicalize().unwrap();
        let env = Env { app_data: home.join("data"), home: home.clone() };
        for dir in [".claude/projects/-w-repo", ".claude/projects/-w-deep", ".codex", ".gemini/config", "work/git/repo", "work/git/repo/CLAUDE"] {
            std::fs::create_dir_all(home.join(dir)).unwrap();
        }
        let log = |slug: &str, cwd: &str| {
            let line = format!("{{\"type\":\"summary\"}}\n{{\"cwd\":\"{}\"}}\n", home.join(cwd).display());
            std::fs::write(home.join(".claude/projects").join(slug).join("s.jsonl"), line).unwrap();
        };
        log("-w-repo", "work/git/repo");
        std::fs::write(home.join("work/git/CLAUDE.md"), "工作区规则").unwrap();
        std::fs::write(home.join("work/git/repo/CLAUDE.md"), "仓库自己的").unwrap();
        std::fs::write(home.join(".codex/AGENTS.md"), "codex").unwrap();
        std::fs::write(home.join("extra.md"), "额外").unwrap();
        (d, env, AgentRegistry::builtin())
    }

    fn with<R>(env: &Env, registry: &AgentRegistry, extra: &[String], f: impl FnOnce(&Instructions) -> R) -> R {
        let seats: Vec<Seat> = registry.iter().map(|a| a.seats().default_seat(env)).collect();
        f(&Instructions { env, registry, seats: &seats, working_dir: env.home.clone(), extra })
    }

    #[test]
    fn 找到账号级_工作区级和手动添加的文件() {
        let (_d, env, registry) = fixture();
        with(&env, &registry, &["~/extra.md".into()], |i| {
            let got: Vec<_> = i.list().into_iter().map(|f| (f.path, f.scope, f.exists)).collect();
            assert_eq!(
                got,
                [
                    ("~/.claude/CLAUDE.md".into(), Scope::Global, false),
                    ("~/.codex/AGENTS.md".into(), Scope::Global, true),
                    ("~/.gemini/config/GEMINI.md".into(), Scope::Global, false),
                    ("~/work/git/CLAUDE.md".into(), Scope::Workspace, true),
                    ("~/extra.md".into(), Scope::Extra, true),
                ]
            );
        });
    }

    #[test]
    fn 保存核对版本_不存在的文件可以新建() {
        let (_d, env, registry) = fixture();
        with(&env, &registry, &[], |i| {
            let claude = i.list().remove(0);
            let doc = i.read(&claude.id).unwrap();
            assert!(!doc.exists);
            let SavePlan::Ready(plan) = i.plan_save(&claude.id, "新内容".into(), &doc.hash).unwrap() else { panic!() };
            crate::infra::fs_tx::ChangeService::new(env.clone()).execute(&plan).unwrap();
            assert_eq!(std::fs::read_to_string(env.home.join(".claude/CLAUDE.md")).unwrap(), "新内容");
            assert!(matches!(i.plan_save(&claude.id, "又改".into(), &doc.hash).unwrap(), SavePlan::Conflict(_)));
            assert!(i.read("../../etc/passwd").is_err());
        });
    }

    #[test]
    fn 手动添加只收已存在的_md_移除不动文件() {
        let (_d, env, registry) = fixture();
        std::fs::write(env.home.join("a.txt"), "x").unwrap();
        with(&env, &registry, &[], |i| {
            assert_eq!(i.check_extra(" ~/extra.md ").unwrap(), "~/extra.md");
            for bad in ["~/a.txt", "~/没有.md", "extra.md", "~/work", "~/.codex/AGENTS.md"] {
                assert!(i.check_extra(bad).is_err(), "{bad}");
            }
        });
        with(&env, &registry, &["~/extra.md".into()], |i| {
            let id = i.list().pop().unwrap().id;
            assert!(i.without(&id).unwrap().is_empty());
            assert!(i.without(&i.list()[0].id).is_err());
        });
        assert!(env.home.join("extra.md").exists());
    }
}
