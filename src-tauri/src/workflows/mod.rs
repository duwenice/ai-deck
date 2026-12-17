//! 多模型工作流：统一维护 `~/.agents/workflows/*.json` 路由配置，并与本地 Orca 定时任务联动。
pub mod orca;

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::infra::env::Env;
use crate::infra::fs_tx::{Category, ChangePlan, TxBuilder};
use crate::infra::shell;
use crate::memory::{self, Document, SavePlan};

pub use orca::{OrcaAutomation, OrcaRun};

const VALID_AGENTS: [&str; 3] = ["claude", "codex", "antigravity"];
const VALID_EFFORTS: [&str; 4] = ["low", "medium", "high", "xhigh"];
const MAX_PROMPT_BYTES: u64 = 512 * 1024;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ModelSlot {
    Primary,
    Secondary,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ModelTarget {
    pub agent: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
}

impl Default for ModelTarget {
    fn default() -> Self {
        Self { agent: "antigravity".into(), model: None, effort: None }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct ModelRoles {
    pub primary: ModelTarget,
    pub secondary: ModelTarget,
}

impl ModelRoles {
    pub fn get(&self, slot: ModelSlot) -> &ModelTarget {
        match slot {
            ModelSlot::Primary => &self.primary,
            ModelSlot::Secondary => &self.secondary,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    Agent,
    Script,
}

fn default_true() -> bool {
    true
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct WorkflowStep {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub role: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub kind: StepKind,
    /// 可选绑定全局主/次模型槽位；保存主/次模型时自动展开更新下面的 agent/model/effort
    #[serde(default)]
    pub slot: Option<ModelSlot>,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub prompt_file: Option<String>,
    #[serde(default)]
    pub syncs_orca_entry: bool,
    #[serde(default)]
    pub condition: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Workflow {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub orca_automation_id: Option<String>,
    #[serde(default)]
    pub steps: Vec<WorkflowStep>,
}

#[derive(Serialize, Clone, Debug)]
pub struct WorkflowOverview {
    pub dir: String,
    pub roles: ModelRoles,
    pub orca_available: bool,
    pub orca_error: Option<String>,
    pub workflows: Vec<Workflow>,
    pub automations: Vec<OrcaAutomation>,
    pub model_presets: BTreeMap<String, Vec<String>>,
}

pub fn load_roles(env: &Env) -> ModelRoles {
    std::fs::read(env.model_roles_file())
        .ok()
        .and_then(|b| serde_json::from_slice::<ModelRoles>(&b).ok())
        .unwrap_or_default()
}

pub fn model_presets() -> BTreeMap<String, Vec<String>> {
    BTreeMap::from([
        ("claude".into(), vec!["claude-opus-5-5".into(), "claude-sonnet-5-5".into(), "claude-haiku-4-5".into()]),
        ("codex".into(), vec!["gpt-6.3-astra".into(), "gpt-6.2-astra".into(), "gpt-6.2-sol".into()]),
        ("antigravity".into(), vec!["gemini-4-neon".into(), "gemini-4-carbon".into(), "pro".into(), "flash".into()]),
    ])
}

pub fn overview(env: &Env) -> WorkflowOverview {
    let dir = env.workflows_dir();
    let mut workflows = load_all(&dir);
    workflows.sort_by(|a, b| a.id.cmp(&b.id));
    let orca_available = orca::binary(env).is_some();
    let (automations, orca_error) = if orca_available {
        match orca::list(env) {
            Ok(list) => (list, None),
            Err(e) => (vec![], Some(e.to_string())),
        }
    } else {
        (vec![], None)
    };
    WorkflowOverview {
        dir: env.tilde(&dir),
        roles: load_roles(env),
        orca_available,
        orca_error,
        workflows,
        automations,
        model_presets: model_presets(),
    }
}

fn load_all(dir: &std::path::Path) -> Vec<Workflow> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    rd.flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "json") && p.is_file())
        .filter_map(|p| std::fs::read(&p).ok().and_then(|b| serde_json::from_slice::<Workflow>(&b).ok()))
        .collect()
}

fn check_id(id: &str) -> Result<()> {
    let valid = (1..=64).contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        && !id.starts_with('-')
        && !id.starts_with('_');
    ensure!(valid, "工作流 ID 只能用小写字母、数字、连字符和下划线，最长 64 位");
    Ok(())
}

fn clean_opt(opt: &Option<String>) -> Option<String> {
    opt.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(String::from)
}

fn normalize_target(raw: &ModelTarget, label: &str) -> Result<ModelTarget> {
    let agent = raw.agent.trim().to_string();
    ensure!(VALID_AGENTS.contains(&agent.as_str()), "{label}不支持的 Agent：{agent}");
    let model = clean_opt(&raw.model);
    let effort = clean_opt(&raw.effort);
    if let Some(e) = effort.as_deref() {
        ensure!(VALID_EFFORTS.contains(&e), "{label}不支持的推理强度：{e}");
    }
    Ok(ModelTarget { agent, model, effort })
}

fn normalize(raw: &Workflow, roles: &ModelRoles) -> Result<Workflow> {
    let id = raw.id.trim().to_string();
    check_id(&id)?;
    let name = raw.name.trim().to_string();
    ensure!(!name.is_empty() && name.chars().count() <= 80, "工作流名称需在 1–80 个字之间");
    let mut seen = HashSet::new();
    let mut steps = Vec::with_capacity(raw.steps.len());
    for s in &raw.steps {
        let sid = s.id.trim().to_string();
        ensure!(
            (1..=48).contains(&sid.len()) && sid.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
            "步骤 ID「{sid}」只能用英文字母、数字、连字符和下划线"
        );
        ensure!(seen.insert(sid.clone()), "步骤 ID「{sid}」重复");
        let sname = s.name.trim().to_string();
        ensure!(!sname.is_empty(), "步骤「{sid}」的名称不能为空");
        let slot = if s.kind == StepKind::Agent { s.slot } else { None };
        let (agent, model, effort) = if let Some(sl) = slot {
            let t = roles.get(sl);
            (Some(t.agent.clone()), t.model.clone(), t.effort.clone())
        } else {
            (clean_opt(&s.agent), clean_opt(&s.model), clean_opt(&s.effort))
        };
        if s.kind == StepKind::Agent {
            let a = agent.as_deref().context(format!("步骤「{sname}」需要选择执行 Agent"))?;
            ensure!(VALID_AGENTS.contains(&a), "不支持的 Agent：{a}");
            if let Some(e) = effort.as_deref() {
                ensure!(VALID_EFFORTS.contains(&e), "不支持的推理强度：{e}");
            }
        }
        steps.push(WorkflowStep {
            id: sid,
            name: sname,
            role: s.role.trim().into(),
            enabled: s.enabled,
            kind: s.kind.clone(),
            slot,
            agent: if s.kind == StepKind::Agent { agent } else { None },
            model: if s.kind == StepKind::Agent { model } else { None },
            effort: if s.kind == StepKind::Agent { effort } else { None },
            prompt_file: clean_opt(&s.prompt_file),
            syncs_orca_entry: s.syncs_orca_entry && s.kind == StepKind::Agent,
            condition: s.condition.trim().into(),
        });
    }
    Ok(Workflow {
        id,
        name,
        description: raw.description.trim().into(),
        orca_automation_id: clean_opt(&raw.orca_automation_id),
        steps,
    })
}

fn sync_orca_entry(env: &Env, wf: &Workflow, live_list: &[OrcaAutomation], tx: &mut TxBuilder) -> Result<()> {
    let (Some(auto_id), Some(entry)) = (
        wf.orca_automation_id.as_deref(),
        wf.steps.iter().find(|s| s.syncs_orca_entry && s.kind == StepKind::Agent),
    ) else {
        return Ok(());
    };
    let Some(live) = live_list.iter().find(|a| a.id == auto_id) else { return Ok(()) };
    let want_agent = entry.agent.as_deref().unwrap_or("");
    let want_model = entry.model.as_deref();
    let want_effort = entry.effort.as_deref();
    let changed = live.agent != want_agent || live.model.as_deref() != want_model || live.effort.as_deref() != want_effort;
    if changed && !want_agent.is_empty() {
        let cmd = orca::edit_spec(env, auto_id, Some(want_agent), want_model, want_effort, None)?;
        let undo = orca::edit_spec(env, auto_id, Some(&live.agent), live.model.as_deref(), live.effort.as_deref(), None).ok();
        let label = match want_model {
            Some(m) => format!("{want_agent} / {m}"),
            None => format!("{want_agent}（默认模型）"),
        };
        tx.run(cmd, undo, format!("同步 Orca 定时任务「{}」入口为 {label}", live.name));
    }
    Ok(())
}

pub fn plan_save_roles(env: &Env, raw: &ModelRoles) -> Result<ChangePlan> {
    let roles = ModelRoles {
        primary: normalize_target(&raw.primary, "主模型")?,
        secondary: normalize_target(&raw.secondary, "次模型")?,
    };
    let file = env.model_roles_file();
    let mut tx = TxBuilder::new(env, "更新主 / 次模型配置");
    tx.categorize(Category::Workflow);
    if let Some(parent) = file.parent() {
        tx.mkdir(parent);
    }
    tx.write(&file, format!("{}\n", serde_json::to_string_pretty(&roles)?))?;

    let live_orca = if orca::binary(env).is_some() { orca::list(env).unwrap_or_default() } else { vec![] };
    let dir = env.workflows_dir();
    let mut synced_workflows = 0usize;
    for mut wf in load_all(&dir) {
        let mut changed = false;
        for step in &mut wf.steps {
            if step.kind == StepKind::Agent {
                if let Some(slot) = step.slot {
                    let target = roles.get(slot);
                    let next_agent = Some(target.agent.clone());
                    if step.agent != next_agent || step.model != target.model || step.effort != target.effort {
                        step.agent = next_agent;
                        step.model = target.model.clone();
                        step.effort = target.effort.clone();
                        changed = true;
                    }
                }
            }
        }
        if changed {
            synced_workflows += 1;
            let path = dir.join(format!("{}.json", wf.id));
            tx.write(&path, format!("{}\n", serde_json::to_string_pretty(&wf)?))?;
        }
        sync_orca_entry(env, &wf, &live_orca, &mut tx)?;
    }

    let summary = if synced_workflows > 0 {
        format!("保存主/次模型到 {}，并自动联动展开更新 {synced_workflows} 条工作流及对应 Orca 入口。", env.tilde(&file))
    } else {
        format!("保存主/次模型到 {}。", env.tilde(&file))
    };
    tx.describe(summary);
    Ok(tx.finish())
}

pub fn plan_save(env: &Env, workflow: &Workflow) -> Result<ChangePlan> {
    let roles = load_roles(env);
    let wf = normalize(workflow, &roles)?;
    let dir = env.workflows_dir();
    let path = dir.join(format!("{}.json", wf.id));
    let mut tx = TxBuilder::new(env, format!("保存工作流「{}」", wf.name));
    tx.categorize(Category::Workflow);
    tx.describe(format!("更新 {} 的步骤路由配置，各阶段执行脚本会按这里的 Agent 和模型运行。", env.tilde(&path)));
    tx.mkdir(&dir);
    let content = format!("{}\n", serde_json::to_string_pretty(&wf)?);
    tx.write(&path, content)?;

    if orca::binary(env).is_some() {
        if let Ok(list) = orca::list(env) {
            sync_orca_entry(env, &wf, &list, &mut tx)?;
        }
    }
    Ok(tx.finish())
}

pub fn plan_delete(env: &Env, id: &str) -> Result<ChangePlan> {
    check_id(id)?;
    let path = env.workflows_dir().join(format!("{id}.json"));
    ensure!(path.is_file(), "找不到工作流 {id}");
    let mut tx = TxBuilder::new(env, format!("删除工作流「{id}」"));
    tx.categorize(Category::Workflow);
    tx.describe("只删除工作流路由配置，关联的 Prompt 文件和 Orca 定时任务本身都不会动。");
    tx.delete(&path)?;
    Ok(tx.finish())
}

pub fn plan_toggle_orca(env: &Env, automation_id: &str, enabled: bool) -> Result<ChangePlan> {
    ensure!(!automation_id.trim().is_empty(), "缺少 Orca 任务 ID");
    let action = if enabled { "开启" } else { "暂停" };
    let mut tx = TxBuilder::new(env, format!("{action} Orca 定时任务"));
    tx.categorize(Category::Workflow);
    tx.describe(format!("通过本地 orca CLI {action}该定时任务。"));
    let cmd = orca::edit_spec(env, automation_id, None, None, None, Some(enabled))?;
    let undo = orca::edit_spec(env, automation_id, None, None, None, Some(!enabled)).ok();
    tx.run(cmd, undo, format!("{action} Orca 定时任务 {automation_id}"));
    Ok(tx.finish())
}

/// 限制只能读写用户主目录下的普通文本文件，防止越界
fn locate_prompt(env: &Env, raw: &str) -> Result<PathBuf> {
    let raw = raw.trim();
    ensure!(!raw.is_empty(), "未设置关联文件路径");
    let expanded = env.expand(raw);
    let home = env.home.canonicalize().unwrap_or_else(|_| env.home.clone());
    let path = expanded.canonicalize().with_context(|| format!("找不到文件：{raw}"))?;
    ensure!(path.starts_with(&home), "只能查看和编辑主目录（~）下的文件：{raw}");
    ensure!(path.is_file(), "目标不是普通文件：{raw}");
    let size = std::fs::metadata(&path)?.len();
    ensure!(size <= MAX_PROMPT_BYTES, "文件过大（超过 512 KB），请在外部编辑器打开");
    Ok(path)
}

pub fn read_prompt(env: &Env, raw_path: &str) -> Result<Document> {
    let path = locate_prompt(env, raw_path)?;
    memory::read_document(&path, env.tilde(&path))
}

pub fn plan_save_prompt(env: &Env, raw_path: &str, text: String, base_hash: &str) -> Result<SavePlan> {
    let path = locate_prompt(env, raw_path)?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or(raw_path);
    let mut tx = TxBuilder::new(env, format!("修改工作流文件 {name}"));
    tx.categorize(Category::Workflow);
    tx.describe(format!("保存对 {} 的修改。", env.tilde(&path)));
    memory::plan_document_save(tx, &path, text, base_hash)
}

pub fn reveal_prompt(env: &Env, raw_path: &str) -> Result<()> {
    let path = locate_prompt(env, raw_path)?;
    shell::reveal(&path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infra::fs_tx::ChangeService;

    fn sample_workflow() -> Workflow {
        Workflow {
            id: "bug-triage".into(),
            name: "飞书项目 Bug 初判与自动修复".into(),
            description: "多模型流水线".into(),
            orca_automation_id: None,
            steps: vec![
                WorkflowStep {
                    id: "precheck".into(),
                    name: "前置筛单".into(),
                    role: "过滤已处理工单".into(),
                    enabled: true,
                    kind: StepKind::Script,
                    slot: None,
                    agent: None,
                    model: None,
                    effort: None,
                    prompt_file: Some("~/.claude/bug-triage/precheck.sh".into()),
                    syncs_orca_entry: false,
                    condition: String::new(),
                },
                WorkflowStep {
                    id: "autofix".into(),
                    name: "独立 Worktree 自动修复".into(),
                    role: "按共识改码并补单测".into(),
                    enabled: true,
                    kind: StepKind::Agent,
                    slot: None,
                    agent: Some("codex".into()),
                    model: Some("gpt-6.3-astra".into()),
                    effort: Some("high".into()),
                    prompt_file: Some("~/.claude/bug-triage/autofix-prompt.md".into()),
                    syncs_orca_entry: false,
                    condition: "Luca 本人引入的小 bug".into(),
                },
            ],
        }
    }

    #[test]
    fn 新建_编辑_删除工作流且可撤销() {
        let d = tempfile::tempdir().unwrap();
        let home = std::fs::canonicalize(d.path()).unwrap();
        let env = Env { app_data: home.join("data"), home: home.clone() };
        let svc = ChangeService::new(env.clone());

        let mut wf = sample_workflow();
        let plan = plan_save(&env, &wf).unwrap();
        svc.execute(&plan).unwrap();

        let loaded = load_all(&env.workflows_dir());
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].steps[1].model.as_deref(), Some("gpt-6.3-astra"));

        // 切换模型和开关步骤
        wf.steps[1].agent = Some("antigravity".into());
        wf.steps[1].model = None;
        wf.steps[1].enabled = false;
        let done = svc.execute(&plan_save(&env, &wf).unwrap()).unwrap();
        let updated = load_all(&env.workflows_dir());
        assert_eq!(updated[0].steps[1].agent.as_deref(), Some("antigravity"));
        assert!(!updated[0].steps[1].enabled);

        // 撤销回到 codex / gpt-6.3-astra
        svc.execute(&svc.plan_restore(&done.backup_id).unwrap()).unwrap();
        let restored = load_all(&env.workflows_dir());
        assert_eq!(restored[0].steps[1].agent.as_deref(), Some("codex"));
        assert!(restored[0].steps[1].enabled);

        // 删除并撤销
        let del = svc.execute(&plan_delete(&env, "bug-triage").unwrap()).unwrap();
        assert!(load_all(&env.workflows_dir()).is_empty());
        svc.execute(&svc.plan_restore(&del.backup_id).unwrap()).unwrap();
        assert_eq!(load_all(&env.workflows_dir()).len(), 1);
    }

    #[test]
    fn 读写工作流关联的提示词文件与越界拦截() {
        let d = tempfile::tempdir().unwrap();
        let home = std::fs::canonicalize(d.path()).unwrap();
        let env = Env { app_data: home.join("data"), home: home.clone() };
        let file = home.join(".claude/bug-triage/prompt.md");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "# 原始内容\n").unwrap();

        let doc = read_prompt(&env, "~/.claude/bug-triage/prompt.md").unwrap();
        assert_eq!(doc.text, "# 原始内容\n");

        let SavePlan::Ready(plan) = plan_save_prompt(&env, "~/.claude/bug-triage/prompt.md", "# 更新后\n".into(), &doc.hash).unwrap() else {
            panic!("should be ready");
        };
        ChangeService::new(env.clone()).execute(&plan).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "# 更新后\n");

        // 越界文件拒绝
        assert!(read_prompt(&env, "/etc/hosts").is_err());
        assert!(read_prompt(&env, "~/../../etc/hosts").is_err());
    }

    #[test]
    fn 主次模型统一设置_自动展开同步工作流且支持对调撤销() {
        let d = tempfile::tempdir().unwrap();
        let home = std::fs::canonicalize(d.path()).unwrap();
        let env = Env { app_data: home.join("data"), home: home.clone() };
        let svc = ChangeService::new(env.clone());

        // 初始：主次都是 agy
        let init = ModelRoles::default();
        svc.execute(&plan_save_roles(&env, &init).unwrap()).unwrap();

        let wf = Workflow {
            id: "bug-triage".into(),
            name: "Bug 流水线".into(),
            description: String::new(),
            orca_automation_id: None,
            steps: vec![
                WorkflowStep {
                    id: "autofix".into(),
                    name: "自动修复".into(),
                    role: String::new(),
                    enabled: true,
                    kind: StepKind::Agent,
                    slot: Some(ModelSlot::Primary),
                    agent: Some("claude".into()), // 应被当前主模型覆盖为 antigravity
                    model: None,
                    effort: None,
                    prompt_file: None,
                    syncs_orca_entry: false,
                    condition: String::new(),
                },
                WorkflowStep {
                    id: "review".into(),
                    name: "独立 Review".into(),
                    role: String::new(),
                    enabled: true,
                    kind: StepKind::Agent,
                    slot: Some(ModelSlot::Secondary),
                    agent: Some("claude".into()),
                    model: None,
                    effort: None,
                    prompt_file: None,
                    syncs_orca_entry: false,
                    condition: String::new(),
                },
                WorkflowStep {
                    id: "lint".into(),
                    name: "固定轻量检查".into(),
                    role: String::new(),
                    enabled: true,
                    kind: StepKind::Agent,
                    slot: None,
                    agent: Some("antigravity".into()),
                    model: Some("flash".into()),
                    effort: None,
                    prompt_file: None,
                    syncs_orca_entry: false,
                    condition: String::new(),
                },
            ],
        };
        svc.execute(&plan_save(&env, &wf).unwrap()).unwrap();
        let saved = load_all(&env.workflows_dir());
        assert_eq!(saved[0].steps[0].agent.as_deref(), Some("antigravity"));
        assert_eq!(saved[0].steps[1].agent.as_deref(), Some("antigravity"));

        // 统一把次模型切成 Codex / gpt-6.3-astra / high
        let next = ModelRoles {
            primary: ModelTarget { agent: "antigravity".into(), model: None, effort: None },
            secondary: ModelTarget { agent: "codex".into(), model: Some("gpt-6.3-astra".into()), effort: Some("high".into()) },
        };
        let done = svc.execute(&plan_save_roles(&env, &next).unwrap()).unwrap();
        let expanded = load_all(&env.workflows_dir());
        assert_eq!(expanded[0].steps[0].agent.as_deref(), Some("antigravity"));
        assert_eq!(expanded[0].steps[1].agent.as_deref(), Some("codex"));
        assert_eq!(expanded[0].steps[1].model.as_deref(), Some("gpt-6.3-astra"));
        assert_eq!(expanded[0].steps[1].effort.as_deref(), Some("high"));
        // 固定节点不受影响
        assert_eq!(expanded[0].steps[2].model.as_deref(), Some("flash"));

        // 撤销同时还原 model-roles.json 和 bug-triage.json
        svc.execute(&svc.plan_restore(&done.backup_id).unwrap()).unwrap();
        assert_eq!(load_roles(&env).secondary.agent, "antigravity");
        assert_eq!(load_all(&env.workflows_dir())[0].steps[1].agent.as_deref(), Some("antigravity"));
    }
}
