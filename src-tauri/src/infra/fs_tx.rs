//! 改用户配置的唯一通道：生成变更清单 → 用户确认 → 备份 → 原子写入，失败自动回滚。
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{symlink, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::diff::{self, DiffLine};
use super::env::Env;
use super::shell::{self, RunSpec};

const COMMAND_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Clone, Debug)]
pub enum Op {
    Write { path: PathBuf, before: Option<String>, after: String },
    Delete { path: PathBuf, before: String },
    Link { path: PathBuf, before: Option<PathBuf>, target: PathBuf },
    Unlink { path: PathBuf, before: PathBuf },
    Mkdir { path: PathBuf },
    MoveDir { from: PathBuf, to: PathBuf },
    Run { cmd: RunSpec, undo: Option<RunSpec>, note: String },
}

/// 操作历史按它筛选
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Memory,
    Mcp,
    Skill,
    Workflow,
    #[default]
    Other,
}

impl Category {
    /// 早期的备份没有记类型，只能从标题看
    fn of_legacy(title: &str) -> Self {
        if title.contains("MCP") {
            Self::Mcp
        } else if title.contains("技能") {
            Self::Skill
        } else {
            Self::Other
        }
    }
}

#[derive(Debug)]
pub struct ChangePlan {
    pub id: String,
    pub title: String,
    pub category: Category,
    pub summary: String,
    pub ops: Vec<Op>,
    pub warnings: Vec<String>,
}

#[derive(Serialize, Clone, Debug)]
pub struct PlanItem {
    pub kind: &'static str,
    pub target: String,
    pub summary: String,
    pub diff: Vec<DiffLine>,
}

#[derive(Serialize, Clone, Debug)]
pub struct PlanView {
    pub id: String,
    pub title: String,
    /// 一两句大白话：会发生什么
    pub summary: String,
    pub items: Vec<PlanItem>,
    pub warnings: Vec<String>,
}

#[derive(Serialize, Clone, Debug)]
pub struct ApplyResult {
    pub backup_id: String,
    pub applied: usize,
    pub output: Vec<String>,
}

/// 备份清单。原文件另存为普通文件，应用打不开时也能手工恢复。
#[derive(Serialize, Deserialize, Clone, Debug)]
struct Manifest {
    id: String,
    title: String,
    #[serde(default)]
    category: Option<Category>,
    created_at: i64,
    entries: Vec<ManifestEntry>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum ManifestEntry {
    File { path: PathBuf, copy: Option<String>, after: Option<String> },
    Link { path: PathBuf, before: Option<PathBuf>, after: Option<PathBuf> },
    Dir { from: PathBuf, to: PathBuf },
    Command { undo: Option<RunSpec>, display: String },
}

#[derive(Serialize, Clone, Debug)]
pub struct BackupView {
    pub id: String,
    pub title: String,
    pub category: Category,
    pub created_at: i64,
    pub targets: Vec<String>,
    pub dir: String,
}

/// 变更清单构造器。同一文件的多次修改会叠加成一次写入。
pub struct TxBuilder<'a> {
    env: &'a Env,
    title: String,
    category: Category,
    summary: String,
    ops: Vec<Op>,
    warnings: Vec<String>,
}

impl<'a> TxBuilder<'a> {
    pub fn new(env: &'a Env, title: impl Into<String>) -> Self {
        Self { env, title: title.into(), category: Category::default(), summary: String::new(), ops: vec![], warnings: vec![] }
    }

    pub fn categorize(&mut self, category: Category) {
        self.category = category;
    }

    pub fn describe(&mut self, text: impl Into<String>) {
        self.summary = text.into();
    }

    pub fn warn(&mut self, msg: impl Into<String>) {
        let msg = msg.into();
        if !self.warnings.contains(&msg) {
            self.warnings.push(msg);
        }
    }

    /// 配置文件本身可能是软链（例如 dotfiles 仓库），写真身，不把软链替换成普通文件。
    fn real(path: &Path) -> PathBuf {
        fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
    }

    /// 路径在磁盘上或本清单中已规划创建
    pub fn will_exist(&self, path: &Path) -> bool {
        if path.exists() {
            return true;
        }
        let real = Self::real(path);
        self.ops.iter().any(|op| match op {
            Op::Mkdir { path: p } | Op::Write { path: p, .. } => *p == path || *p == real,
            _ => false,
        })
    }

    /// 读文件当前内容；本清单里已经改过的，返回改后的内容。
    pub fn read(&self, path: &Path) -> Result<Option<String>> {
        let path = Self::real(path);
        for op in self.ops.iter().rev() {
            match op {
                Op::Write { path: p, after, .. } if *p == path => return Ok(Some(after.clone())),
                Op::Delete { path: p, .. } if *p == path => return Ok(None),
                _ => {}
            }
        }
        read_optional(&path)
    }

    pub fn write(&mut self, path: &Path, after: String) -> Result<()> {
        let path = Self::real(path);
        if let Some(Op::Write { after: pending, .. }) =
            self.ops.iter_mut().find(|op| matches!(op, Op::Write { path: p, .. } if *p == path))
        {
            *pending = after;
            return Ok(());
        }
        let before = read_optional(&path)?;
        if before.as_deref() != Some(after.as_str()) {
            self.ops.push(Op::Write { path, before, after });
        }
        Ok(())
    }

    /// 调用方已经读过原文、也核对过版本时用它：以那份原文为准，执行时再变就拒绝
    pub fn replace(&mut self, path: &Path, before: Option<String>, after: String) {
        if before.as_deref() != Some(after.as_str()) {
            self.ops.push(Op::Write { path: Self::real(path), before, after });
        }
    }

    /// 读 → 局部修改 → 写
    pub fn edit(&mut self, path: &Path, f: impl FnOnce(&str) -> Result<String>) -> Result<()> {
        let before = self.read(path)?.unwrap_or_default();
        let after = f(&before).with_context(|| self.env.tilde(path))?;
        if before != after {
            self.write(path, after)?;
        }
        Ok(())
    }

    pub fn delete(&mut self, path: &Path) -> Result<()> {
        if let Some(before) = read_optional(path)? {
            self.ops.push(Op::Delete { path: path.to_path_buf(), before });
        }
        Ok(())
    }

    pub fn mkdir(&mut self, path: &Path) {
        let planned = self.ops.iter().any(|op| matches!(op, Op::Mkdir { path: p } if p == path));
        if !path.is_dir() && !planned {
            self.ops.push(Op::Mkdir { path: path.to_path_buf() });
        }
    }

    pub fn link(&mut self, path: &Path, target: &Path) -> Result<()> {
        let before = link_target(path)?;
        if before.as_deref() != Some(target) {
            self.ops.push(Op::Link { path: path.to_path_buf(), before, target: target.to_path_buf() });
        }
        Ok(())
    }

    pub fn unlink(&mut self, path: &Path) -> Result<()> {
        if let Some(before) = link_target(path)? {
            self.ops.push(Op::Unlink { path: path.to_path_buf(), before });
        }
        Ok(())
    }

    /// 把真实目录安全移入废纸篓（同盘原子 rename，可在操作历史撤销或废纸篓找回）
    pub fn trash_dir(&mut self, path: &Path) -> Result<()> {
        let meta = fs::symlink_metadata(path).with_context(|| format!("读取 {} 失败", path.display()))?;
        ensure!(meta.file_type().is_dir(), "{} 不是目录，已停止", path.display());
        let name = path.file_name().context("目录名为空")?.to_string_lossy();
        let trash = self.env.home.join(".Trash");
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
        let mut dest = trash.join(format!("{name}-{stamp}"));
        let mut n = 1u32;
        while dest.exists() || fs::symlink_metadata(&dest).is_ok() {
            dest = trash.join(format!("{name}-{stamp}-{n}"));
            n += 1;
        }
        self.move_dir(path, &dest)
    }

    pub fn move_dir(&mut self, from: &Path, to: &Path) -> Result<()> {
        ensure!(from.is_dir(), "目录不存在：{}", from.display());
        ensure!(!to.exists(), "目标已存在：{}", to.display());
        self.ops.push(Op::MoveDir { from: from.to_path_buf(), to: to.to_path_buf() });
        Ok(())
    }

    pub fn run(&mut self, cmd: RunSpec, undo: Option<RunSpec>, note: impl Into<String>) {
        self.ops.push(Op::Run { cmd, undo, note: note.into() });
    }

    pub fn finish(self) -> ChangePlan {
        static SEQ: AtomicU64 = AtomicU64::new(1);
        let id = format!("plan-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed));
        ChangePlan { id, title: self.title, category: self.category, summary: self.summary, ops: self.ops, warnings: self.warnings }
    }
}

fn read_optional(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("读取 {} 失败", path.display())),
    }
}

/// 软链目标；不存在返回 None；是真实文件或目录则报错，避免误覆盖用户内容。
fn link_target(path: &Path) -> Result<Option<PathBuf>> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("读取 {} 失败", path.display())),
        Ok(m) if m.file_type().is_symlink() => Ok(Some(fs::read_link(path)?)),
        Ok(_) => bail!("{} 是真实文件或目录，不是软链，已停止", path.display()),
    }
}

impl ChangePlan {
    pub fn view(&self, env: &Env) -> PlanView {
        let items = self.ops.iter().map(|op| op.view(env)).collect();
        PlanView { id: self.id.clone(), title: self.title.clone(), summary: self.summary.clone(), items, warnings: self.warnings.clone() }
    }
}

impl Manifest {
    fn category(&self) -> Category {
        self.category.unwrap_or_else(|| Category::of_legacy(&self.title))
    }
}

impl Op {
    fn view(&self, env: &Env) -> PlanItem {
        let item = |kind, path: &Path, summary: String, diff| PlanItem { kind, target: env.tilde(path), summary, diff };
        match self {
            Op::Write { path, before, after } => {
                let summary = if before.is_some() { "修改文件" } else { "新建文件" };
                item("write", path, summary.into(), diff::lines(before.as_deref().unwrap_or(""), after))
            }
            Op::Delete { path, .. } => item("delete", path, "删除文件".into(), vec![]),
            Op::Link { path, before: Some(b), target } => {
                item("link", path, format!("{} → {}", env.tilde(b), env.tilde(target)), vec![])
            }
            Op::Link { path, before: None, target } => item("link", path, format!("新建软链 → {}", env.tilde(target)), vec![]),
            Op::Unlink { path, before } => {
                item("unlink", path, format!("移除软链（原指向 {}）", env.tilde(before)), vec![])
            }
            Op::Mkdir { path } => item("mkdir", path, "新建目录".into(), vec![]),
            Op::MoveDir { from, to } => {
                if to.starts_with(env.home.join(".Trash")) {
                    item("delete", from, "移入废纸篓（可在操作历史或废纸篓找回）".into(), vec![])
                } else {
                    item("write", to, format!("恢复目录（来自 {}）", env.tilde(from)), vec![])
                }
            }
            Op::Run { cmd, note, .. } => {
                PlanItem { kind: "run", target: super::mask::text(&cmd.display()), summary: note.clone(), diff: vec![] }
            }
        }
    }

    /// 预览之后目标又被别人改过，就拒绝写入
    fn check_fresh(&self) -> Result<()> {
        let (path, fresh) = match self {
            Op::Write { path, before, .. } => (path, read_optional(path)? == *before),
            Op::Delete { path, before } => (path, read_optional(path)?.as_ref() == Some(before)),
            Op::Link { path, before, .. } => (path, link_target(path)? == *before),
            Op::Unlink { path, before } => (path, link_target(path)?.as_ref() == Some(before)),
            Op::MoveDir { from, to } => (from, from.is_dir() && !to.exists()),
            Op::Mkdir { .. } | Op::Run { .. } => return Ok(()),
        };
        ensure!(fresh, "{} 刚刚被其他程序改过，这次没有改动，请再试一次", path.display());
        Ok(())
    }

    fn apply(&self, env: &Env) -> Result<Option<String>> {
        match self {
            Op::Write { path, after, .. } => atomic_write(path, after)?,
            Op::Delete { path, .. } => fs::remove_file(path)?,
            Op::Link { path, target, .. } => atomic_link(path, target)?,
            Op::Unlink { path, .. } => fs::remove_file(path)?,
            Op::Mkdir { path } => fs::create_dir_all(path)?,
            Op::MoveDir { from, to } => {
                if let Some(parent) = to.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::rename(from, to).with_context(|| format!("移动目录 {} 失败", from.display()))?;
            }
            Op::Run { cmd, .. } => return shell::run(&env.home, cmd, COMMAND_TIMEOUT).map(Some),
        }
        Ok(None)
    }

    fn rollback(&self, env: &Env) -> Result<()> {
        match self {
            Op::Write { path, before: Some(b), .. } | Op::Delete { path, before: b } => atomic_write(path, b),
            Op::Write { path, before: None, .. } | Op::Link { path, before: None, .. } => Ok(fs::remove_file(path)?),
            Op::Link { path, before: Some(b), .. } | Op::Unlink { path, before: b } => atomic_link(path, b),
            // 只删空目录；里面已经有别的东西就留着
            Op::Mkdir { path } => {
                let _ = fs::remove_dir(path);
                Ok(())
            }
            Op::MoveDir { from, to } => Ok(fs::rename(to, from)?),
            Op::Run { undo: Some(u), .. } => shell::run(&env.home, u, COMMAND_TIMEOUT).map(|_| ()),
            Op::Run { undo: None, .. } => Ok(()),
        }
    }
}

fn sibling_temp(path: &Path) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!(".{name}.aideck-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)))
}

/// 同目录临时文件 + fsync + rename。保留原权限；新文件默认 0600。
pub fn atomic_write(path: &Path, content: &str) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mode = fs::metadata(path).map(|m| m.permissions().mode() & 0o777).unwrap_or(0o600);
    let tmp = sibling_temp(path);
    let write = || -> Result<()> {
        let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(&tmp)?;
        f.set_permissions(fs::Permissions::from_mode(mode))?;
        f.write_all(content.as_bytes())?;
        f.sync_all()?;
        fs::rename(&tmp, path)?;
        Ok(())
    };
    write().inspect_err(|_| drop(fs::remove_file(&tmp))).with_context(|| format!("写入 {} 失败", path.display()))
}

fn atomic_link(path: &Path, target: &Path) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = sibling_temp(path);
    symlink(target, &tmp)?;
    fs::rename(&tmp, path)
        .inspect_err(|_| drop(fs::remove_file(&tmp)))
        .with_context(|| format!("更新软链 {} 失败", path.display()))
}

/// 待确认的变更清单 + 备份管理。前端只拿得到脱敏视图和 id。
pub struct ChangeService {
    env: Env,
    pending: Mutex<HashMap<String, ChangePlan>>,
    applying: Mutex<()>,
}

impl ChangeService {
    pub fn new(env: Env) -> Self {
        Self { env, pending: Mutex::default(), applying: Mutex::new(()) }
    }

    pub fn stage(&self, plan: ChangePlan) -> PlanView {
        let view = plan.view(&self.env);
        let mut pending = self.pending.lock().unwrap();
        // 界面同一时间只会确认一份清单，旧的作废
        pending.clear();
        pending.insert(plan.id.clone(), plan);
        view
    }

    pub fn apply(&self, id: &str) -> Result<ApplyResult> {
        let plan = self.pending.lock().unwrap().remove(id).context("操作已过期，请再试一次")?;
        self.execute(&plan)
    }

    pub fn execute(&self, plan: &ChangePlan) -> Result<ApplyResult> {
        let _guard = self.applying.lock().unwrap_or_else(|e| e.into_inner());
        for op in &plan.ops {
            op.check_fresh()?;
        }
        let backup_id = self.backup(plan).context("备份失败，没有做任何修改")?;
        self.prune();
        let mut output = vec![];
        for (i, op) in plan.ops.iter().enumerate() {
            match op.apply(&self.env) {
                Ok(text) => output.extend(text),
                Err(cause) => {
                    let failed: Vec<String> = plan.ops[..i]
                        .iter()
                        .rev()
                        .filter_map(|done| done.rollback(&self.env).err())
                        .map(|e| format!("{e:#}"))
                        .collect();
                    if failed.is_empty() {
                        return Err(cause.context("执行失败，已回滚前面的步骤"));
                    }
                    bail!("执行失败：{cause:#}；回滚也有失败：{}；原文件备份在 {backup_id}", failed.join("；"));
                }
            }
        }
        Ok(ApplyResult { backup_id, applied: plan.ops.len(), output })
    }

    fn backup(&self, plan: &ChangePlan) -> Result<String> {
        let now = chrono::Local::now();
        let seq = plan.id.rsplit('-').next().unwrap_or("0");
        let id = format!("{}-{seq}", now.format("%Y%m%d-%H%M%S%3f"));
        let dir = self.env.backup_dir().join(&id);
        fs::create_dir_all(dir.join("files"))?;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
        let mut entries = vec![];
        for (i, op) in plan.ops.iter().enumerate() {
            entries.push(match op {
                Op::Write { path, before, after } => {
                    let copy = before.as_ref().map(|b| self.copy_original(&dir, i, path, b)).transpose()?;
                    ManifestEntry::File { path: path.clone(), copy, after: Some(hash(after)) }
                }
                Op::Delete { path, before } => {
                    let copy = Some(self.copy_original(&dir, i, path, before)?);
                    ManifestEntry::File { path: path.clone(), copy, after: None }
                }
                Op::Link { path, before, target } => {
                    ManifestEntry::Link { path: path.clone(), before: before.clone(), after: Some(target.clone()) }
                }
                Op::Unlink { path, before } => {
                    ManifestEntry::Link { path: path.clone(), before: Some(before.clone()), after: None }
                }
                Op::Mkdir { .. } => continue,
                Op::MoveDir { from, to } => ManifestEntry::Dir { from: from.clone(), to: to.clone() },
                Op::Run { cmd, undo, .. } => ManifestEntry::Command { undo: undo.clone(), display: cmd.display() },
            });
        }
        let manifest = Manifest { id: id.clone(), title: plan.title.clone(), category: Some(plan.category), created_at: now.timestamp(), entries };
        atomic_write(&dir.join("manifest.json"), &serde_json::to_string_pretty(&manifest)?)?;
        Ok(id)
    }

    /// 备份里有明文密钥，也会越积越多，只留最近的。清不掉不影响这次改动
    fn prune(&self) {
        let Ok(rd) = fs::read_dir(self.env.backup_dir()) else { return };
        let mut ids: Vec<String> = rd.flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| is_backup_id(n)).collect();
        // 编号以时间开头，按名字排就是按时间排
        ids.sort_unstable_by(|a, b| b.cmp(a));
        for id in ids.iter().skip(MAX_BACKUPS) {
            let _ = fs::remove_dir_all(self.env.backup_dir().join(id));
        }
    }

    fn copy_original(&self, dir: &Path, i: usize, path: &Path, content: &str) -> Result<String> {
        let name = format!("{i}-{}", path.file_name().unwrap_or_default().to_string_lossy());
        atomic_write(&dir.join("files").join(&name), content)?;
        Ok(name)
    }

    fn manifest(&self, id: &str) -> Result<(PathBuf, Manifest)> {
        ensure!(!id.contains(['/', '.']), "备份编号不合法");
        let dir = self.env.backup_dir().join(id);
        let text = fs::read_to_string(dir.join("manifest.json")).context("找不到这份备份")?;
        Ok((dir, serde_json::from_str(&text)?))
    }

    pub fn backups(&self) -> Vec<BackupView> {
        let Ok(rd) = fs::read_dir(self.env.backup_dir()) else { return vec![] };
        let mut list: Vec<BackupView> = rd
            .flatten()
            .filter_map(|e| self.manifest(&e.file_name().to_string_lossy()).ok())
            .map(|(dir, m)| BackupView {
                targets: m
                    .entries
                    .iter()
                    .map(|e| match e {
                        ManifestEntry::File { path, .. } | ManifestEntry::Link { path, .. } => self.env.tilde(path),
                        ManifestEntry::Dir { from, .. } => self.env.tilde(from),
                        ManifestEntry::Command { display, .. } => super::mask::text(display),
                    })
                    .collect(),
                category: m.category(),
                id: m.id,
                title: m.title,
                created_at: m.created_at,
                dir: self.env.tilde(&dir),
            })
            .collect();
        list.sort_by(|a, b| b.id.cmp(&a.id));
        list
    }

    /// 还原同样先生成清单，让用户看过差异再执行。
    pub fn plan_restore(&self, id: &str) -> Result<ChangePlan> {
        let (dir, manifest) = self.manifest(id)?;
        let mut tx = TxBuilder::new(&self.env, format!("撤销：{}", manifest.title));
        tx.categorize(manifest.category());
        tx.describe("把这次改动涉及的内容恢复成原来的样子。");
        for entry in manifest.entries.iter().rev() {
            match entry {
                ManifestEntry::File { path, copy, after } => {
                    let current = read_optional(path)?;
                    if current.as_deref().map(hash) != *after {
                        tx.warn(format!("{} 后来又被改过，撤销会连同后来的改动一起丢掉", self.env.tilde(path)));
                    }
                    match copy {
                        Some(name) => tx.write(path, fs::read_to_string(dir.join("files").join(name))?)?,
                        None => tx.delete(path)?,
                    }
                }
                ManifestEntry::Link { path, before, .. } => match before {
                    Some(target) => tx.link(path, target)?,
                    None => tx.unlink(path)?,
                },
                ManifestEntry::Dir { from, to } => {
                    if !to.is_dir() {
                        tx.warn(format!("{} 已不在原备份/废纸篓位置，无法自动恢复", self.env.tilde(to)));
                    } else if from.exists() {
                        tx.warn(format!("{} 已存在同名目录，未覆盖", self.env.tilde(from)));
                    } else {
                        tx.move_dir(to, from)?;
                    }
                }
                ManifestEntry::Command { undo: Some(undo), display } => {
                    tx.run(undo.clone(), None, format!("撤销：{}", super::mask::text(display)));
                }
                ManifestEntry::Command { undo: None, display } => {
                    tx.warn(format!("这一步不能自动撤销：{}", super::mask::text(display)));
                }
            }
        }
        Ok(tx.finish())
    }
}

const MAX_BACKUPS: usize = 200;

/// 应用自己建的备份形如 `20261216-195920123-7`；手动放进去的目录（`manual-…`）不归它管
fn is_backup_id(name: &str) -> bool {
    let parts: Vec<_> = name.split('-').collect();
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    matches!(parts[..], [day, time, seq] if day.len() == 8 && time.len() == 9 && !seq.is_empty() && parts.iter().all(|p| digits(p)))
}

/// 内容指纹（SHA-256），用来发现文件在别处被改过
pub fn hash(s: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(s.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, Env, ChangeService) {
        let dir = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(dir.path()).unwrap();
        let env = Env { app_data: home.join("data"), home };
        let svc = ChangeService::new(env.clone());
        (dir, env, svc)
    }

    #[test]
    fn 写入前备份_可还原_权限不变() {
        let (_d, env, svc) = fixture();
        let file = env.home.join("a.json");
        fs::write(&file, "old").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
        let mut tx = TxBuilder::new(&env, "t");
        tx.write(&file, "new".into()).unwrap();
        let done = svc.execute(&tx.finish()).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "new");
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o640);
        svc.execute(&svc.plan_restore(&done.backup_id).unwrap()).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "old");
    }

    #[test]
    fn 备份只留最近两百份_手动备份不动() {
        let (_d, env, svc) = fixture();
        let dir = env.backup_dir();
        for i in 0..200 {
            fs::create_dir_all(dir.join(format!("20260101-{:09}-{i}", i * 1000))).unwrap();
        }
        fs::create_dir_all(dir.join("manual-magpie-migration-20200101-000000")).unwrap();
        let mut tx = TxBuilder::new(&env, "t");
        tx.write(&env.home.join("a.md"), "x".into()).unwrap();
        let done = svc.execute(&tx.finish()).unwrap();
        let mut names: Vec<_> = fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
        names.sort();
        assert_eq!(names.len(), 201);
        assert_eq!(names[0], "20260101-000001000-1", "最旧的那份删掉了");
        assert!(names.contains(&done.backup_id) && names.last().unwrap().starts_with("manual-"));
    }

    #[test]
    fn 备份记下类型_旧备份从标题推断() {
        let (_d, env, svc) = fixture();
        let mut tx = TxBuilder::new(&env, "t");
        tx.categorize(Category::Memory);
        tx.write(&env.home.join("a.md"), "x".into()).unwrap();
        let done = svc.execute(&tx.finish()).unwrap();
        assert_eq!(svc.backups()[0].category, Category::Memory);
        assert_eq!(svc.plan_restore(&done.backup_id).unwrap().category, Category::Memory);
        let file = env.backup_dir().join(&done.backup_id).join("manifest.json");
        let mut old: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        old.as_object_mut().unwrap().remove("category");
        old["title"] = "Claude Code：启用 MCP idea".into();
        fs::write(&file, old.to_string()).unwrap();
        assert_eq!(svc.backups()[0].category, Category::Mcp);
    }

    #[test]
    fn 预览后文件被改过就拒绝() {
        let (_d, env, svc) = fixture();
        let file = env.home.join("a.json");
        fs::write(&file, "old").unwrap();
        let mut tx = TxBuilder::new(&env, "t");
        tx.write(&file, "new".into()).unwrap();
        let view = svc.stage(tx.finish());
        fs::write(&file, "别人改的").unwrap();
        assert!(svc.apply(&view.id).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "别人改的");
    }

    #[test]
    fn 中途失败回滚已完成的步骤() {
        let (_d, env, svc) = fixture();
        let file = env.home.join("a.json");
        fs::write(&file, "old").unwrap();
        let mut tx = TxBuilder::new(&env, "t");
        tx.write(&file, "new".into()).unwrap();
        tx.link(&env.home.join("l"), &file).unwrap();
        tx.run(RunSpec { program: "/usr/bin/false".into(), ..Default::default() }, None, "必然失败");
        assert!(svc.execute(&tx.finish()).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "old");
        assert!(fs::symlink_metadata(env.home.join("l")).is_err());
    }

    #[test]
    fn 配置文件是软链时写真身() {
        let (_d, env, svc) = fixture();
        let real = env.home.join("real.json");
        let link = env.home.join("link.json");
        fs::write(&real, "old").unwrap();
        symlink(&real, &link).unwrap();
        let mut tx = TxBuilder::new(&env, "t");
        tx.write(&link, "new".into()).unwrap();
        svc.execute(&tx.finish()).unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(fs::read_to_string(&real).unwrap(), "new");
    }

    #[test]
    fn 真实目录不会被当成软链覆盖() {
        let (_d, env, _svc) = fixture();
        let dir = env.home.join("skill");
        fs::create_dir(&dir).unwrap();
        let mut tx = TxBuilder::new(&env, "t");
        assert!(tx.link(&dir, Path::new("/x")).is_err());
        assert!(tx.unlink(&dir).is_err());
    }
}
