//! Tauri 命令：只做参数转换，业务都在各领域 Service 里。
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

use crate::agents::claude::statusline::{self, StatuslineStatus};
use crate::app::App;
use crate::core::{AgentInfo, McpDefinition, Seat, SeatConfig};
use crate::health::{self, HealthReport};
use crate::infra::fs_tx::{ApplyResult, BackupView, PlanView};
use crate::mcp::McpOverview;
use crate::memory::{Conflict, Document, IndexState, InstructionFile, MemoryOverview, NewMemory, SavePlan, SearchHit};
use crate::infra::autostart::{self, AutostartStatus};
use crate::quota::history::{QuotaHistory, Span};
use crate::quota::{self, QuotaCard, RefreshOutcome, Trigger};
use crate::seats::{self, LaunchAction, SeatView};
use crate::settings::{Settings, TERMINALS};
use crate::skills::{self, NewSkill, SkillDetail, SkillOverview};
use crate::tray::{self, TrayOption};
use crate::usage::consumption::Attribution;
use crate::usage::pricing::{CustomPrice, PriceTable};
use crate::usage::query::{Dashboard, Filter, HeatDay};
use crate::workflows::{self, ModelRoles, OrcaRun, Workflow, WorkflowOverview};
use crate::{background, infra::shell, popover, usage::scanner::ScanReport, window};

type Shared<'a> = State<'a, Arc<App>>;
type Reply<T> = Result<T, String>;

fn fail(e: anyhow::Error) -> String {
    crate::infra::mask::text(&format!("{e:#}"))
}

#[derive(Deserialize)]
pub struct SeatRef {
    agent: String,
    seat: String,
}

fn find(app: &App, r: &SeatRef) -> Reply<Seat> {
    app.seats.find(&app.registry, &r.agent, &r.seat).map_err(fail)
}

#[derive(Serialize)]
pub struct AgentView {
    #[serde(flatten)]
    info: AgentInfo,
    can_create_seat: bool,
}

#[tauri::command(async)]
pub fn agents(app: Shared) -> Vec<AgentView> {
    app.registry.iter().map(|a| AgentView { info: a.info(), can_create_seat: seats::can_create(&app.env, a) }).collect()
}

#[tauri::command(async)]
pub fn usage_dashboard(app: Shared, filter: Filter) -> Reply<Dashboard> {
    app.usage.dashboard(&filter).map_err(fail)
}

#[tauri::command(async)]
pub fn usage_heatmap(app: Shared, agent: Option<String>) -> Reply<Vec<HeatDay>> {
    app.usage.heatmap(agent.as_deref()).map_err(fail)
}

#[tauri::command(async)]
pub fn usage_scan(app: Shared, handle: AppHandle) -> Reply<ScanReport> {
    background::refresh_now(&handle, &app).map_err(fail)
}

#[tauri::command(async)]
pub fn usage_prices(app: Shared) -> PriceTable {
    app.usage.prices()
}

#[tauri::command(async)]
pub fn usage_price_save(app: Shared, price: CustomPrice) -> Reply<()> {
    app.usage.save_price(&price).map_err(fail)
}

#[tauri::command(async)]
pub fn usage_price_remove(app: Shared, id: String) -> Reply<()> {
    app.usage.remove_price(&id).map_err(fail)
}

#[tauri::command(async)]
pub fn quota_overview(app: Shared) -> Vec<QuotaCard> {
    quota::overview(&app.env, &app.registry, &app.seat_list(), &app.usage)
}

#[tauri::command(async)]
pub fn quota_refresh(app: Shared, handle: AppHandle, target: SeatRef) -> Reply<RefreshOutcome> {
    let outcome = app.refresh_quota(&find(&app, &target)?, Trigger::Manual).map_err(fail)?;
    if matches!(outcome, RefreshOutcome::Updated | RefreshOutcome::Failed) {
        background::quota_updated(&handle, &app);
    }
    Ok(outcome)
}

#[tauri::command(async)]
pub fn quota_history(app: Shared, target: SeatRef) -> Reply<QuotaHistory> {
    app.quota_history(&find(&app, &target)?).map_err(fail)
}

/// 某个周期（起止都是秒）里的钱花在哪
#[tauri::command(async)]
pub fn quota_attribution(app: Shared, target: SeatRef, group: Option<String>, from: i64, to: i64) -> Reply<Attribution> {
    let span = Span { agent: &target.agent, seat: &target.seat, group: group.as_deref(), from, to };
    span.attribution(&app.usage, &app.registry).map_err(fail)
}

#[tauri::command(async)]
pub fn statusline_status(app: Shared) -> StatuslineStatus {
    statusline::status(&app.env)
}

#[tauri::command(async)]
pub fn statusline_preview(app: Shared, enable: bool) -> Reply<PlanView> {
    statusline::plan(&app.env, enable).map(|p| app.changes.stage(p)).map_err(fail)
}

#[tauri::command(async)]
pub fn seat_overview(app: Shared) -> Vec<SeatView> {
    app.seats.overview(&app.registry)
}

#[tauri::command(async)]
pub fn seat_create_preview(app: Shared, agent: String, slug: String, name: String) -> Reply<PlanView> {
    app.seats.plan_create(&app.registry, &agent, &slug, &name).map(|p| app.changes.stage(p)).map_err(fail)
}

#[tauri::command(async)]
pub fn seat_register(app: Shared, agent: String, slug: String, name: String, dir: String) -> Reply<()> {
    app.seats.register(&app.registry, &agent, &slug, &name, &dir).map_err(fail)
}

#[tauri::command(async)]
pub fn seat_unregister(app: Shared, target: SeatRef) -> Reply<()> {
    app.seats.unregister(&target.agent, &target.seat).map_err(fail)
}

#[tauri::command(async)]
pub fn seat_rename(app: Shared, target: SeatRef, name: String) -> Reply<()> {
    app.seats.rename(&target.agent, &target.seat, &name).map_err(fail)
}

#[tauri::command(async)]
pub fn seat_reveal(app: Shared, target: SeatRef) -> Reply<()> {
    app.seats.reveal(&app.registry, &target.agent, &target.seat).map_err(fail)
}

#[tauri::command(async)]
pub fn seat_config_get(app: Shared, target: SeatRef) -> Reply<SeatConfig> {
    app.seats.read_config(&app.registry, &target.agent, &target.seat).map_err(fail)
}

#[tauri::command(async)]
pub fn seat_config_preview(app: Shared, target: SeatRef, model: Option<String>, proxy: Option<String>) -> Reply<PlanView> {
    app.seats
        .plan_update_config(&app.registry, &target.agent, &target.seat, model.as_deref(), proxy.as_deref())
        .map(|p| app.changes.stage(p))
        .map_err(fail)
}

#[tauri::command(async)]
pub fn seat_acknowledge_account(app: Shared, target: SeatRef) -> Reply<()> {
    app.seats.acknowledge_account(&app.registry, &target.agent, &target.seat).map_err(fail)
}

#[tauri::command(async)]
pub fn seat_launch(app: Shared, target: SeatRef, action: LaunchAction) -> Reply<()> {
    app.seats.launch(&app.registry, &app.settings(), &target.agent, &target.seat, action).map_err(fail)
}

#[tauri::command(async)]
pub fn skill_overview(app: Shared) -> SkillOverview {
    skills::overview(&app.env, &app.registry, &app.seat_list())
}

#[tauri::command(async)]
pub fn skill_set_preview(app: Shared, target: SeatRef, name: String, mode: String) -> Reply<PlanView> {
    let seat = find(&app, &target)?;
    skills::plan_set(&app.env, &app.registry, &seat, &name, &mode).map(|p| app.changes.stage(p)).map_err(fail)
}

#[tauri::command(async)]
pub fn skill_detail(app: Shared, name: String) -> Reply<SkillDetail> {
    skills::detail(&app.env, &app.registry, &app.seat_list(), &name).map_err(fail)
}

#[tauri::command(async)]
pub fn skill_reveal(app: Shared, name: String) -> Reply<()> {
    skills::reveal(&app.env, &app.registry, &app.seat_list(), &name).map_err(fail)
}

#[tauri::command(async)]
pub fn skill_save_preview(app: Shared, name: String, text: String, base_hash: String) -> Reply<SaveReply> {
    skills::plan_save(&app.env, &app.registry, &app.seat_list(), &name, text, &base_hash)
        .map(|p| stage_save(&app, p))
        .map_err(fail)
}

#[tauri::command(async)]
pub fn skill_create_preview(app: Shared, skill: NewSkill, targets: Vec<SeatRef>) -> Reply<PlanView> {
    let enabled = targets.iter().map(|t| find(&app, t)).collect::<Reply<Vec<_>>>()?;
    skills::plan_create(&app.env, &app.registry, &app.seat_list(), &enabled, &skill).map(|p| app.changes.stage(p)).map_err(fail)
}

#[tauri::command(async)]
pub fn skill_delete_preview(app: Shared, name: String) -> Reply<PlanView> {
    skills::plan_delete(&app.env, &app.registry, &app.seat_list(), &name)
        .map(|p| app.changes.stage(p))
        .map_err(fail)
}

#[tauri::command(async)]
pub fn mcp_overview(app: Shared) -> Reply<McpOverview> {
    app.mcp.overview(&app.registry, &app.seat_list()).map_err(fail)
}

#[tauri::command(async)]
pub fn mcp_reveal(app: Shared, name: String) -> Reply<McpDefinition> {
    app.mcp.reveal(&name).map_err(fail)
}

#[tauri::command(async)]
pub fn mcp_toggle_preview(app: Shared, target: SeatRef, name: String, enabled: bool) -> Reply<PlanView> {
    let seat = find(&app, &target)?;
    app.mcp.plan_toggle(&app.registry, &seat, &name, enabled).map(|p| app.changes.stage(p)).map_err(fail)
}

#[tauri::command(async)]
pub fn mcp_save_preview(app: Shared, name: String, def: McpDefinition, targets: Vec<SeatRef>) -> Reply<PlanView> {
    let seats = targets.iter().map(|t| find(&app, t)).collect::<Reply<Vec<_>>>()?;
    app.mcp.plan_save(&app.registry, &name, &def, &seats).map(|p| app.changes.stage(p)).map_err(fail)
}

#[tauri::command(async)]
pub fn mcp_save_template(app: Shared, name: String, def: McpDefinition) -> Reply<()> {
    app.mcp.save_template(&app.registry, &name, &def).map_err(fail)
}

#[tauri::command(async)]
pub fn mcp_remove_preview(app: Shared, name: String) -> Reply<PlanView> {
    app.mcp.plan_remove(&app.registry, &app.seat_list(), &name).map(|p| app.changes.stage(p)).map_err(fail)
}

#[tauri::command(async)]
pub fn mcp_forget(app: Shared, name: String) -> Reply<()> {
    app.mcp.forget(&app.registry, &app.seat_list(), &name).map_err(fail)
}

/// 要么给出待确认的清单，要么说明文件在别处被改过
#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum SaveReply {
    Ready { plan: PlanView },
    Conflict(Conflict),
}

fn stage_save(app: &App, plan: SavePlan) -> SaveReply {
    match plan {
        SavePlan::Ready(plan) => SaveReply::Ready { plan: app.changes.stage(plan) },
        SavePlan::Conflict(conflict) => SaveReply::Conflict(conflict),
    }
}

#[tauri::command(async)]
pub fn memory_overview(app: Shared) -> MemoryOverview {
    app.shared_memory().overview()
}

#[tauri::command(async)]
pub fn memory_search(app: Shared, query: String) -> Vec<SearchHit> {
    app.shared_memory().search(&query)
}

#[tauri::command(async)]
pub fn memory_read(app: Shared, file: String) -> Reply<Document> {
    app.shared_memory().read(&file).map_err(fail)
}

#[tauri::command(async)]
pub fn memory_save_preview(app: Shared, file: String, text: String, base_hash: String) -> Reply<SaveReply> {
    app.shared_memory().plan_save(&file, text, &base_hash).map(|p| stage_save(&app, p)).map_err(fail)
}

#[tauri::command(async)]
pub fn memory_create_preview(app: Shared, memory: NewMemory) -> Reply<PlanView> {
    app.shared_memory().plan_create(&memory).map(|p| app.changes.stage(p)).map_err(fail)
}

#[tauri::command(async)]
pub fn memory_delete_preview(app: Shared, file: String) -> Reply<PlanView> {
    app.shared_memory().plan_delete(&file).map(|p| app.changes.stage(p)).map_err(fail)
}

#[tauri::command(async)]
pub fn memory_set_index_preview(app: Shared, file: String, state: IndexState) -> Reply<PlanView> {
    app.shared_memory().plan_set_index(&file, state).map(|p| app.changes.stage(p)).map_err(fail)
}

#[tauri::command(async)]
pub fn memory_reveal(app: Shared, file: String) -> Reply<()> {
    app.shared_memory().locate(&file).and_then(|path| shell::reveal(&path)).map_err(fail)
}

#[tauri::command(async)]
pub fn instruction_list(app: Shared) -> Vec<InstructionFile> {
    app.with_instructions(|i| i.list())
}

#[tauri::command(async)]
pub fn instruction_read(app: Shared, id: String) -> Reply<Document> {
    app.with_instructions(|i| i.read(&id)).map_err(fail)
}

#[tauri::command(async)]
pub fn instruction_save_preview(app: Shared, id: String, text: String, base_hash: String) -> Reply<SaveReply> {
    app.with_instructions(|i| i.plan_save(&id, text, &base_hash)).map(|p| stage_save(&app, p)).map_err(fail)
}

#[tauri::command(async)]
pub fn instruction_reveal(app: Shared, id: String) -> Reply<()> {
    app.with_instructions(|i| i.reveal(&id)).map_err(fail)
}

#[tauri::command(async)]
pub fn instruction_add(app: Shared, path: String) -> Reply<()> {
    let added = app.with_instructions(|i| i.check_extra(&path)).map_err(fail)?;
    let mut settings = app.settings();
    settings.extra_instructions.push(added);
    app.save_settings(settings).map_err(fail)
}

/// 只从列表移除，文件不动
#[tauri::command(async)]
pub fn instruction_remove(app: Shared, id: String) -> Reply<()> {
    let extra_instructions = app.with_instructions(|i| i.without(&id)).map_err(fail)?;
    app.save_settings(Settings { extra_instructions, ..app.settings() }).map_err(fail)
}

#[tauri::command(async)]
pub fn health_check(app: Shared) -> HealthReport {
    health::check(&app.env, &app.registry, &app.seat_list(), &app.mcp)
}

#[tauri::command(async)]
pub fn health_fix_preview(app: Shared, fix: String) -> Reply<PlanView> {
    health::plan_fix(&app.env, &app.registry, &app.seat_list(), &fix).map(|p| app.changes.stage(p)).map_err(fail)
}

#[tauri::command(async)]
pub fn workflow_overview(app: Shared) -> WorkflowOverview {
    workflows::overview(&app.env)
}

#[tauri::command(async)]
pub fn workflow_roles_get(app: Shared) -> ModelRoles {
    workflows::load_roles(&app.env)
}

#[tauri::command(async)]
pub fn workflow_roles_save_preview(app: Shared, roles: ModelRoles) -> Reply<PlanView> {
    workflows::plan_save_roles(&app.env, &roles).map(|p| app.changes.stage(p)).map_err(fail)
}

#[tauri::command(async)]
pub fn workflow_save_preview(app: Shared, workflow: Workflow) -> Reply<PlanView> {
    workflows::plan_save(&app.env, &workflow).map(|p| app.changes.stage(p)).map_err(fail)
}

#[tauri::command(async)]
pub fn workflow_delete_preview(app: Shared, id: String) -> Reply<PlanView> {
    workflows::plan_delete(&app.env, &id).map(|p| app.changes.stage(p)).map_err(fail)
}

#[tauri::command(async)]
pub fn workflow_orca_runs(app: Shared, automation_id: String, limit: Option<usize>) -> Reply<Vec<OrcaRun>> {
    workflows::orca::runs(&app.env, &automation_id, limit.unwrap_or(12)).map_err(fail)
}

#[tauri::command(async)]
pub fn workflow_orca_toggle_preview(app: Shared, automation_id: String, enabled: bool) -> Reply<PlanView> {
    workflows::plan_toggle_orca(&app.env, &automation_id, enabled).map(|p| app.changes.stage(p)).map_err(fail)
}

#[tauri::command(async)]
pub fn workflow_orca_run_now(app: Shared, automation_id: String) -> Reply<()> {
    workflows::orca::run_now(&app.env, &automation_id).map_err(fail)
}

#[tauri::command(async)]
pub fn workflow_prompt_read(app: Shared, path: String) -> Reply<Document> {
    workflows::read_prompt(&app.env, &path).map_err(fail)
}

#[tauri::command(async)]
pub fn workflow_prompt_save_preview(app: Shared, path: String, text: String, base_hash: String) -> Reply<SaveReply> {
    workflows::plan_save_prompt(&app.env, &path, text, &base_hash).map(|p| stage_save(&app, p)).map_err(fail)
}

#[tauri::command(async)]
pub fn workflow_prompt_reveal(app: Shared, path: String) -> Reply<()> {
    workflows::reveal_prompt(&app.env, &path).map_err(fail)
}

#[tauri::command(async)]
pub fn change_apply(app: Shared, id: String) -> Reply<ApplyResult> {
    app.changes.apply(&id).map_err(fail)
}

#[tauri::command(async)]
pub fn backup_list(app: Shared) -> Vec<BackupView> {
    app.changes.backups()
}

#[tauri::command(async)]
pub fn backup_restore_preview(app: Shared, id: String) -> Reply<PlanView> {
    app.changes.plan_restore(&id).map(|p| app.changes.stage(p)).map_err(fail)
}

#[derive(Serialize)]
pub struct SettingsView {
    settings: Settings,
    terminals: Vec<&'static str>,
    tray_options: Vec<TrayOption>,
    data_dir: String,
}

#[tauri::command(async)]
pub fn settings_get(app: Shared) -> SettingsView {
    SettingsView { settings: app.settings(), terminals: TERMINALS.to_vec(), tray_options: tray::options(&app), data_dir: app.env.tilde(&app.env.app_data) }
}

#[tauri::command(async)]
pub fn settings_save(app: Shared, handle: AppHandle, settings: Settings) -> Reply<()> {
    app.save_settings(settings).map_err(fail)?;
    tray::refresh(&handle, &app);
    Ok(())
}

fn current_exe() -> Reply<std::path::PathBuf> {
    std::env::current_exe().map_err(|e| format!("找不到应用自己的位置：{e}"))
}

#[tauri::command(async)]
pub fn autostart_status(app: Shared) -> Reply<AutostartStatus> {
    Ok(autostart::status(&app.env, &current_exe()?))
}

#[tauri::command(async)]
pub fn autostart_set(app: Shared, enabled: bool) -> Reply<AutostartStatus> {
    let exe = current_exe()?;
    autostart::set(&app.env, &exe, enabled).map_err(fail)?;
    Ok(autostart::status(&app.env, &exe))
}

#[tauri::command(async)]
pub fn popover_fit(handle: AppHandle, height: f64) -> Reply<()> {
    popover::fit(&handle, height).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn popover_dismiss(handle: AppHandle) {
    popover::dismiss(&handle);
}

#[tauri::command]
pub fn open_main_window(handle: AppHandle, destination: Option<window::Destination>) {
    popover::hide(&handle);
    window::open(&handle, destination);
}

#[tauri::command(async)]
pub fn open_external(url: String) -> Reply<()> {
    shell::open_url(&url).map_err(fail)
}

#[tauri::command]
pub fn quit(handle: AppHandle) {
    handle.exit(0);
}
