import { useState } from 'react';

import { AgentDot } from '@/components/AgentBadge';
import { Button, Dialog, Field, Input, Segmented, Switch } from '@/components/ui';
import { useShared } from '@/lib/context';

import type { ModelRoles, ModelSlot, StepKind, WorkflowStep } from './api';

const EFFORTS = [
  { value: '', label: '默认' },
  { value: 'low', label: 'Low' },
  { value: 'medium', label: 'Medium' },
  { value: 'high', label: 'High' },
  { value: 'xhigh', label: 'XHigh' },
];

const ID_RE = /^[A-Za-z0-9_-]{1,48}$/;

export function StepEditorDialog({
  initial,
  takenIds,
  hasOrca,
  roles,
  presets,
  onSave,
  onClose,
}: {
  initial: WorkflowStep | null;
  takenIds: string[];
  hasOrca: boolean;
  roles: ModelRoles;
  presets: Record<string, string[]>;
  onSave: (step: WorkflowStep) => void;
  onClose: () => void;
}) {
  const { agents, agent: agentInfo } = useShared();
  const isNew = initial === null;
  const [id, setId] = useState(initial?.id ?? '');
  const [name, setName] = useState(initial?.name ?? '');
  const [role, setRole] = useState(initial?.role ?? '');
  const [kind, setKind] = useState<StepKind>(initial?.kind ?? 'agent');
  const [enabled, setEnabled] = useState(initial?.enabled ?? true);
  const [source, setSource] = useState<'primary' | 'secondary' | 'custom'>(initial?.slot ?? (isNew ? 'primary' : 'custom'));
  const [agent, setAgent] = useState(initial?.agent ?? roles.primary.agent);
  const [model, setModel] = useState(initial?.model ?? '');
  const [effort, setEffort] = useState(initial?.effort ?? '');
  const [promptFile, setPromptFile] = useState(initial?.prompt_file ?? '');
  const [condition, setCondition] = useState(initial?.condition ?? '');
  const [syncsOrca, setSyncsOrca] = useState(initial?.syncs_orca_entry ?? false);

  const trimmedId = id.trim();
  const dup = isNew && takenIds.includes(trimmedId);
  const resolvedTarget = source === 'primary' ? roles.primary : source === 'secondary' ? roles.secondary : null;
  const valid = ID_RE.test(trimmedId) && !dup && name.trim().length > 0 && (kind === 'script' || source !== 'custom' || agent.length > 0);
  const modelOptions = presets[agent] ?? [];

  const submit = () => {
    const slot: ModelSlot | null = kind === 'agent' && source !== 'custom' ? source : null;
    const finalAgent = kind === 'agent' ? (resolvedTarget ? resolvedTarget.agent : agent) : null;
    const finalModel = kind === 'agent' ? (resolvedTarget ? resolvedTarget.model : model.trim() || null) : null;
    const finalEffort = kind === 'agent' ? (resolvedTarget ? resolvedTarget.effort : effort || null) : null;
    onSave({
      id: trimmedId,
      name: name.trim(),
      role: role.trim(),
      enabled,
      kind,
      slot,
      agent: finalAgent,
      model: finalModel,
      effort: finalEffort,
      prompt_file: promptFile.trim() ? promptFile.trim() : null,
      syncs_orca_entry: kind === 'agent' && hasOrca && syncsOrca,
      condition: condition.trim(),
    });
    onClose();
  };

  return (
    <Dialog
      title={isNew ? '添加步骤' : `配置步骤 · ${initial.name}`}
      onClose={onClose}
      footer={
        <>
          <Button variant="text" onClick={onClose}>
            取消
          </Button>
          <Button variant="filled" disabled={!valid} onClick={submit}>
            确定
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <div className="flex items-center justify-between gap-3">
          <Segmented
            label="步骤类型"
            value={kind}
            onChange={setKind}
            options={[
              { value: 'agent', label: 'Agent 节点' },
              { value: 'script', label: '脚本节点' },
            ]}
          />
          <label className="flex items-center gap-2 text-xs text-muted">
            启用此步骤
            <Switch label="启用此步骤" checked={enabled} onChange={setEnabled} />
          </label>
        </div>

        <div className="grid grid-cols-2 gap-3">
          <Field label="步骤名称">
            <Input value={name} placeholder="例如：独立 Worktree 自动修复" onChange={(e) => setName(e.target.value)} />
          </Field>
          <Field label="步骤 ID（脚本读取用）" hint={dup ? '这个 ID 已经被其它步骤用过了' : '仅字母、数字、- 和 _'}>
            <Input value={id} disabled={!isNew} placeholder="autofix" onChange={(e) => setId(e.target.value)} />
          </Field>
        </div>

        {kind === 'agent' && (
          <>
            <div className="space-y-1.5">
              <div className="text-xs font-medium text-muted">模型来源</div>
              <Segmented
                label="模型来源"
                value={source}
                onChange={setSource}
                options={[
                  { value: 'primary', label: '跟随主模型', hint: '在顶部切换主模型时自动同步这一步' },
                  { value: 'secondary', label: '跟随次模型', hint: '适合独立挑战与 Review，切换次模型时自动同步' },
                  { value: 'custom', label: '固定指定', hint: '不受全局主/次模型切换影响，适合固定轻量模型' },
                ]}
              />
            </div>

            {resolvedTarget ? (
              <div className="flex items-center gap-2 rounded-2xl bg-surface-low px-3.5 py-2.5 text-xs">
                <AgentDot id={resolvedTarget.agent} />
                <span className="font-semibold">{agentInfo(resolvedTarget.agent).name}</span>
                <span className="text-muted">·</span>
                <span className="font-mono text-[11px]">{resolvedTarget.model || '默认模型'}</span>
                {resolvedTarget.effort && <span className="text-[11px] text-primary">· {resolvedTarget.effort}</span>}
                <span className="ml-auto text-[11px] text-muted">由顶部「{source === 'primary' ? '主模型' : '次模型'}」统一管理</span>
              </div>
            ) : (
              <>
                <fieldset>
                  <legend className="mb-1.5 text-xs font-medium text-muted">执行 Agent</legend>
                  <div className="grid grid-cols-3 gap-2">
                    {agents.map((a) => {
                      const active = agent === a.id;
                      return (
                        <button
                          key={a.id}
                          type="button"
                          onClick={() => {
                            if (agent !== a.id) {
                              setAgent(a.id);
                              setModel('');
                            }
                          }}
                          className={`flex items-center gap-2 rounded-2xl border px-3 py-2.5 text-left text-xs font-medium transition ${
                            active ? 'border-primary bg-primary-container text-on-primary-container' : 'border-outline/60 bg-surface hover:bg-surface-high'
                          }`}
                        >
                          <AgentDot id={a.id} />
                          <span className="truncate">{a.name}</span>
                        </button>
                      );
                    })}
                  </div>
                </fieldset>

                <Field label="指定模型" hint="留空表示使用该 Agent 的默认模型；可点下方快捷预设">
                  <Input value={model} placeholder="跟随 Agent 默认模型" onChange={(e) => setModel(e.target.value)} />
                </Field>
                {modelOptions.length > 0 && (
                  <div className="-mt-2 flex flex-wrap gap-1.5">
                    {modelOptions.map((m) => (
                      <button
                        key={m}
                        type="button"
                        onClick={() => setModel(m)}
                        className={`rounded-full px-2.5 py-1 font-mono text-[11px] transition ${
                          model.trim() === m ? 'bg-primary-container font-medium text-on-primary-container' : 'bg-surface-low text-muted hover:text-on-surface'
                        }`}
                      >
                        {m}
                      </button>
                    ))}
                    {model.trim() && (
                      <button type="button" onClick={() => setModel('')} className="rounded-full bg-surface-low px-2.5 py-1 text-[11px] text-muted hover:text-on-surface">
                        清空（用默认）
                      </button>
                    )}
                  </div>
                )}

                <div className="space-y-1.5">
                  <div className="text-xs font-medium text-muted">推理强度（Effort）</div>
                  <Segmented label="推理强度" value={effort} onChange={setEffort} options={EFFORTS} />
                </div>
              </>
            )}

            {hasOrca && (
              <label className="flex items-center justify-between gap-3 rounded-2xl bg-surface-low px-3.5 py-2.5">
                <div>
                  <div className="text-xs font-medium">同步为 Orca 定时任务入口</div>
                  <div className="text-[11px] text-muted">保存工作流时，自动同步更新 Orca 定时任务的 Agent、模型和推理强度</div>
                </div>
                <Switch label="同步为 Orca 定时任务入口" checked={syncsOrca} onChange={setSyncsOrca} />
              </label>
            )}
          </>
        )}

        <Field label="职责说明" hint="一句话概括这一步做什么">
          <Input value={role} placeholder="例如：独立核实根因、改代码并补回归单测" onChange={(e) => setRole(e.target.value)} />
        </Field>
        <Field label="触发条件（可选）">
          <Input value={condition} placeholder="例如：命中 Luca 本人引入的后端小 bug 时触发" onChange={(e) => setCondition(e.target.value)} />
        </Field>
        <Field label="关联 Prompt / 脚本路径（可选）" hint="填写主目录下的文件路径（如 ~/.claude/bug-triage/prompt.md），可直接在线查看和编辑">
          <Input value={promptFile} placeholder="~/.claude/bug-triage/prompt.md" onChange={(e) => setPromptFile(e.target.value)} />
        </Field>
      </div>
    </Dialog>
  );
}
