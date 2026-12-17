import { Clock, Play, Plus, RefreshCw, RotateCcw, Save, Trash2, Workflow as WorkflowIcon } from 'lucide-react';
import { useEffect, useMemo, useState } from 'react';

import { AgentDot } from '@/components/AgentBadge';
import { Button, Card, Chip, Confirm, Empty, IconButton, Notice, Page, Switch } from '@/components/ui';
import { useShared } from '@/lib/context';
import { ago, clock, upcoming } from '@/lib/format';
import { errorText, useQuery } from '@/lib/ipc';
import { useNavigation, useViewState } from '@/lib/navigation';

import {
  loadWorkflows,
  previewDeleteWorkflow,
  previewSaveWorkflow,
  previewToggleOrca,
  runOrcaNow,
  type OrcaAutomation,
  type Workflow,
  type WorkflowStep,
} from './api';
import { ModelRolesBar } from './ModelRolesBar';
import { NewWorkflowDialog } from './NewWorkflowDialog';
import { RunsPanel } from './RunsPanel';
import { StepCard } from './StepCard';
import { StepEditorDialog } from './StepEditorDialog';
import { StepPromptDialog } from './StepPromptDialog';

function ChainDots({ steps }: { steps: WorkflowStep[] }) {
  const { agent } = useShared();
  const agentSteps = steps.filter((s) => s.kind === 'agent' && s.agent);
  if (agentSteps.length === 0) return null;
  return (
    <div className="mt-1.5 flex items-center gap-1">
      {agentSteps.map((s, i) => (
        <span key={s.id} className="inline-flex items-center gap-1">
          <span
            title={`${s.name}：${agent(s.agent!).name}${s.model ? ` / ${s.model}` : ''}${s.enabled ? '' : '（已跳过）'}`}
            className={`size-2 rounded-full ${s.enabled ? '' : 'opacity-30'}`}
            style={{ background: agent(s.agent!).color }}
          />
          {i < agentSteps.length - 1 && <span className="text-[9px] text-muted">→</span>}
        </span>
      ))}
    </div>
  );
}

const RUN_STATUS_LABEL: Record<string, { label: string; tone: 'ok' | 'warn' | 'error' | 'neutral' }> = {
  completed: { label: '上次成功', tone: 'ok' },
  skipped_precheck: { label: '上次跳过', tone: 'neutral' },
  failed: { label: '上次失败', tone: 'error' },
  cancelled: { label: '上次取消', tone: 'warn' },
};

export function WorkflowsPage() {
  const { revision, confirmPlan, applyPlan, toast } = useShared();
  const { setDirty, discards, leave } = useNavigation();
  const { data, error, loading, reload } = useQuery(`workflows:${revision}`, loadWorkflows);
  const [selectedId, setSelectedId] = useViewState<string | null>('workflows.id', null);
  const [draft, setDraft] = useState<Workflow | null>(null);
  const [editingStep, setEditingStep] = useState<{ index: number | null; step: WorkflowStep | null } | null>(null);
  const [promptView, setPromptView] = useState<{ title: string; path: string } | null>(null);
  const [creating, setCreating] = useState<{ open: true; fromOrca?: OrcaAutomation } | null>(null);
  const [confirmRun, setConfirmRun] = useState<OrcaAutomation | null>(null);

  const workflows = data?.workflows ?? [];
  const automations = data?.automations ?? [];

  // 默认选中第一条工作流
  useEffect(() => {
    if (!selectedId && workflows.length > 0) {
      setSelectedId(workflows[0]!.id);
    } else if (selectedId && data && !workflows.some((w) => w.id === selectedId)) {
      setSelectedId(workflows[0]?.id ?? null);
    }
  }, [selectedId, workflows, data, setSelectedId]);

  const active = useMemo(() => workflows.find((w) => w.id === selectedId) ?? null, [workflows, selectedId]);
  const current = draft ?? active;
  const dirty = draft !== null && active !== null && JSON.stringify(draft) !== JSON.stringify(active);

  useEffect(() => {
    setDraft(null);
  }, [selectedId, revision]);

  useEffect(() => {
    setDirty(dirty);
    return () => setDirty(false);
  }, [dirty, setDirty]);

  useEffect(() => {
    setDraft(null);
  }, [discards]);

  const linkedOrca = useMemo(
    () => (current?.orca_automation_id ? automations.find((a) => a.id === current.orca_automation_id) ?? null : null),
    [current, automations],
  );
  const unlinkedAutomations = useMemo(
    () => automations.filter((a) => !workflows.some((w) => w.orca_automation_id === a.id)),
    [automations, workflows],
  );

  const mutate = (updater: (wf: Workflow) => Workflow) => {
    if (!current) return;
    setDraft(updater(structuredClone(current)));
  };

  const save = async () => {
    if (!draft) return;
    if (await confirmPlan(() => previewSaveWorkflow(draft))) {
      setDraft(null);
      reload();
    }
  };

  const removeWorkflow = () => {
    if (!active) return;
    leave(() => {
      void confirmPlan(() => previewDeleteWorkflow(active.id)).then((done) => {
        if (done) {
          setDraft(null);
          reload();
        }
      });
    });
  };

  const toggleOrca = (auto: OrcaAutomation, enabled: boolean) => {
    void applyPlan(() => previewToggleOrca(auto.id, enabled)).then((ok) => ok && reload());
  };

  const triggerRunNow = (auto: OrcaAutomation) => {
    void runOrcaNow(auto.id).then(
      () => {
        toast(`已触发「${auto.name}」立即运行`);
        reload();
      },
      (e) => toast(errorText(e), true),
    );
  };

  return (
    <Page
      fill
      title="工作流"
      subtitle="可视化管理多模型流水线、每步 Agent 与模型分配，并联动 Orca 定时任务"
      actions={
        <>
          <IconButton label="刷新工作流与 Orca 状态" onClick={reload}>
            <RefreshCw size={15} className={loading ? 'animate-spin' : ''} />
          </IconButton>
          <Button variant="filled" onClick={() => leave(() => setCreating({ open: true }))}>
            <Plus size={14} />
            新建工作流
          </Button>
        </>
      }
    >
      <div className="flex h-full min-h-0 flex-col">
        {data && <ModelRolesBar roles={data.roles} workflows={workflows} presets={data.model_presets} onSaved={reload} />}
        <div className="grid min-h-0 flex-1 grid-cols-[minmax(250px,300px)_minmax(0,1fr)] gap-3">
        {/* 左侧工作流列表 */}
        <aside className="flex min-h-0 min-w-0 flex-col gap-2 overflow-y-auto pr-1">
          {error && <Notice tone="error">{error}</Notice>}
          {data?.orca_error && (
            <Notice tone="warn">
              读取 Orca 定时任务失败：{data.orca_error}
            </Notice>
          )}
          <div className="space-y-1">
            {workflows.map((w) => {
              const auto = w.orca_automation_id ? automations.find((a) => a.id === w.orca_automation_id) : null;
              const isSelected = w.id === selectedId;
              return (
                <button
                  key={w.id}
                  type="button"
                  aria-current={isSelected ? 'true' : undefined}
                  onClick={() => w.id !== selectedId && leave(() => setSelectedId(w.id))}
                  className={`block w-full rounded-2xl px-3.5 py-2.5 text-left transition ${
                    isSelected ? 'bg-secondary-container text-on-secondary-container' : 'bg-surface-low hover:bg-surface-high'
                  }`}
                >
                  <div className="flex items-center gap-2">
                    <span className="min-w-0 flex-1 truncate text-[13px] font-semibold">{w.name}</span>
                    <span className="shrink-0 text-[11px] text-muted">{w.steps.length} 步</span>
                  </div>
                  {auto ? (
                    <div className="mt-1 flex items-center gap-1.5 text-[11px] text-muted">
                      <span className={`size-1.5 rounded-full ${auto.enabled ? 'bg-ok' : 'bg-muted/40'}`} />
                      <span>{auto.schedule}</span>
                      {!auto.enabled && <span>· 已暂停</span>}
                    </div>
                  ) : (
                    w.description && <p className="mt-0.5 line-clamp-1 text-[11px] text-muted">{w.description}</p>
                  )}
                  <ChainDots steps={w.steps} />
                </button>
              );
            })}
            {data && workflows.length === 0 && (
              <Card>
                <Empty>还没有工作流，点右上角「新建工作流」开始</Empty>
              </Card>
            )}
          </div>

          {unlinkedAutomations.length > 0 && (
            <div className="mt-2 space-y-1.5 border-t border-outline/40 pt-3">
              <div className="px-1 text-[11px] font-medium text-muted">未纳管的 Orca 定时任务</div>
              {unlinkedAutomations.map((a) => (
                <div key={a.id} className="rounded-2xl bg-surface-low px-3.5 py-2.5 text-xs">
                  <div className="flex items-center gap-2">
                    <AgentDot id={a.agent} />
                    <span className="min-w-0 flex-1 truncate font-medium">{a.name}</span>
                    <Switch label={`${a.enabled ? '暂停' : '开启'} ${a.name}`} checked={a.enabled} onChange={(v) => toggleOrca(a, v)} />
                  </div>
                  <div className="mt-1 flex items-center justify-between gap-2 text-[11px] text-muted">
                    <span>{a.schedule}</span>
                    <Button variant="text" className="!h-6 px-2 text-[11px]" onClick={() => leave(() => setCreating({ open: true, fromOrca: a }))}>
                      纳管为工作流
                    </Button>
                  </div>
                </div>
              ))}
            </div>
          )}

          {data && <p className="selectable mt-auto px-1 pt-2 font-mono text-[10px] text-muted/80">{data.dir}</p>}
        </aside>

        {/* 右侧可视化流程图 */}
        {current ? (
          <section className="flex min-h-0 min-w-0 flex-col gap-3 overflow-y-auto pr-1">
            <Card className="space-y-3">
              <div className="flex flex-wrap items-start gap-3">
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <WorkflowIcon size={16} className="text-primary" />
                    <h2 className="text-base font-semibold">{current.name}</h2>
                    {dirty && <Chip tone="warn">有未保存改动</Chip>}
                  </div>
                  {current.description && <p className="mt-1 text-xs text-muted">{current.description}</p>}
                </div>
                <div className="flex shrink-0 items-center gap-1.5">
                  {dirty && (
                    <>
                      <Button variant="text" onClick={() => setDraft(null)}>
                        <RotateCcw size={13} />
                        还原
                      </Button>
                      <Button variant="filled" onClick={() => void save()}>
                        <Save size={13} />
                        保存并同步
                      </Button>
                    </>
                  )}
                  <IconButton label="删除工作流配置" className="hover:!text-error" onClick={removeWorkflow}>
                    <Trash2 size={15} />
                  </IconButton>
                </div>
              </div>

              {linkedOrca && (
                <div className="flex flex-wrap items-center gap-x-3 gap-y-2 rounded-2xl bg-surface-mid px-3.5 py-2.5 text-xs">
                  <span className="inline-flex items-center gap-1.5 font-medium">
                    <Clock size={13} className="text-primary" />
                    Orca 定时：{linkedOrca.schedule}
                  </span>
                  {linkedOrca.next_run_at && linkedOrca.enabled && (
                    <span className="text-muted" title={clock(linkedOrca.next_run_at)}>
                      下次 {upcoming(linkedOrca.next_run_at)}
                    </span>
                  )}
                  {linkedOrca.last_run_at && linkedOrca.last_run_status && (
                    <Chip tone={(RUN_STATUS_LABEL[linkedOrca.last_run_status] ?? { tone: 'neutral' }).tone}>
                      {(RUN_STATUS_LABEL[linkedOrca.last_run_status] ?? { label: linkedOrca.last_run_status }).label} · {ago(linkedOrca.last_run_at)}
                    </Chip>
                  )}
                  <div className="ml-auto flex items-center gap-2">
                    <Button className="!h-7 px-2.5 text-[11px]" onClick={() => setConfirmRun(linkedOrca)}>
                      <Play size={12} />
                      立即运行
                    </Button>
                    <Switch label="启停 Orca 定时任务" checked={linkedOrca.enabled} onChange={(v) => toggleOrca(linkedOrca, v)} />
                  </div>
                </div>
              )}
            </Card>

            {/* 节点流程图 */}
            <div className="space-y-0">
              {current.steps.map((step, i) => (
                <StepCard
                  key={step.id}
                  step={step}
                  index={i}
                  total={current.steps.length}
                  onToggle={(enabled) =>
                    mutate((wf) => {
                      wf.steps[i]!.enabled = enabled;
                      return wf;
                    })
                  }
                  onEdit={() => setEditingStep({ index: i, step })}
                  onEditPrompt={() => step.prompt_file && setPromptView({ title: step.name, path: step.prompt_file })}
                  onMove={(delta) =>
                    mutate((wf) => {
                      const target = i + delta;
                      if (target < 0 || target >= wf.steps.length) return wf;
                      const [moved] = wf.steps.splice(i, 1);
                      wf.steps.splice(target, 0, moved!);
                      return wf;
                    })
                  }
                  onRemove={() =>
                    mutate((wf) => {
                      wf.steps.splice(i, 1);
                      return wf;
                    })
                  }
                />
              ))}

              <div className="pt-2">
                <button
                  type="button"
                  onClick={() => setEditingStep({ index: null, step: null })}
                  className="flex h-11 w-full items-center justify-center gap-1.5 rounded-2xl border border-dashed border-outline/70 text-xs font-medium text-muted transition hover:border-primary hover:bg-surface-low hover:text-primary"
                >
                  <Plus size={14} />
                  添加步骤节点
                </button>
              </div>
            </div>

            {linkedOrca && <RunsPanel automationId={linkedOrca.id} />}
          </section>
        ) : (
          <div className="grid place-items-center rounded-2xl bg-surface-low p-8 text-center text-xs text-muted">
            <div className="space-y-3">
              <p>选择左侧工作流查看多模型编排，或新建一条工作流</p>
              <Button onClick={() => setCreating({ open: true })}>
                <Plus size={14} />
                新建工作流
              </Button>
            </div>
          </div>
        )}
        </div>
      </div>

      {editingStep && current && data && (
        <StepEditorDialog
          initial={editingStep.step}
          takenIds={current.steps.map((s) => s.id)}
          hasOrca={Boolean(current.orca_automation_id)}
          roles={data.roles}
          presets={data.model_presets}
          onClose={() => setEditingStep(null)}
          onSave={(next) =>
            mutate((wf) => {
              if (next.syncs_orca_entry) {
                wf.steps.forEach((s) => {
                  s.syncs_orca_entry = false;
                });
              }
              if (editingStep.index === null) wf.steps.push(next);
              else wf.steps[editingStep.index] = next;
              return wf;
            })
          }
        />
      )}

      {promptView && <StepPromptDialog title={promptView.title} path={promptView.path} onClose={() => setPromptView(null)} />}

      {creating && (
        <NewWorkflowDialog
          takenIds={workflows.map((w) => w.id)}
          automations={automations}
          fromOrca={creating.fromOrca}
          onClose={() => setCreating(null)}
          onCreated={(id) => {
            setSelectedId(id);
            reload();
          }}
        />
      )}

      {confirmRun && (
        <Confirm
          title={`立即运行「${confirmRun.name}」？`}
          action="立即运行"
          onClose={() => setConfirmRun(null)}
          onConfirm={() => triggerRunNow(confirmRun)}
        >
          这会通过 Orca 直接拉起一轮会话（手动运行会跳过前置检查脚本）。确定现在执行吗？
        </Confirm>
      )}
    </Page>
  );
}
