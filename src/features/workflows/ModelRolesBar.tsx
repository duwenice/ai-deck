import { ArrowLeftRight, Pencil } from 'lucide-react';
import { useState } from 'react';

import { AgentDot } from '@/components/AgentBadge';
import { Button, Chip, Dialog, Field, IconButton, Input, Segmented } from '@/components/ui';
import { useShared } from '@/lib/context';

import { previewSaveRoles, type ModelRoles, type ModelSlot, type ModelTarget, type Workflow } from './api';

const EFFORTS = [
  { value: '', label: '默认' },
  { value: 'low', label: 'Low' },
  { value: 'medium', label: 'Medium' },
  { value: 'high', label: 'High' },
  { value: 'xhigh', label: 'XHigh' },
];

const EFFORT_LABEL: Record<string, string> = {
  low: 'Low',
  medium: 'Medium',
  high: 'High',
  xhigh: 'XHigh',
};

function TargetEditor({
  title,
  hint,
  value,
  presets,
  onChange,
}: {
  title: string;
  hint: string;
  value: ModelTarget;
  presets: Record<string, string[]>;
  onChange: (next: ModelTarget) => void;
}) {
  const { agents } = useShared();
  const options = presets[value.agent] ?? [];
  return (
    <div className="space-y-3 rounded-2xl bg-surface-low p-4">
      <div>
        <div className="text-[13px] font-semibold">{title}</div>
        <div className="text-[11px] text-muted">{hint}</div>
      </div>
      <div className="grid grid-cols-3 gap-2">
        {agents.map((a) => {
          const active = value.agent === a.id;
          return (
            <button
              key={a.id}
              type="button"
              onClick={() => value.agent !== a.id && onChange({ agent: a.id, model: null, effort: value.effort })}
              className={`flex items-center gap-2 rounded-2xl border px-3 py-2 text-left text-xs font-medium transition ${
                active ? 'border-primary bg-primary-container text-on-primary-container' : 'border-outline/60 bg-surface hover:bg-surface-high'
              }`}
            >
              <AgentDot id={a.id} />
              <span className="truncate">{a.name}</span>
            </button>
          );
        })}
      </div>
      <Field label="指定模型" hint="留空跟随该 Agent 默认模型">
        <Input
          value={value.model ?? ''}
          placeholder="跟随 Agent 默认模型"
          onChange={(e) => onChange({ ...value, model: e.target.value || null })}
        />
      </Field>
      {options.length > 0 && (
        <div className="-mt-1.5 flex flex-wrap gap-1.5">
          {options.map((m) => (
            <button
              key={m}
              type="button"
              onClick={() => onChange({ ...value, model: m })}
              className={`rounded-full px-2.5 py-1 font-mono text-[11px] transition ${
                (value.model ?? '').trim() === m ? 'bg-primary-container font-medium text-on-primary-container' : 'bg-surface text-muted hover:text-on-surface'
              }`}
            >
              {m}
            </button>
          ))}
          {value.model && (
            <button type="button" onClick={() => onChange({ ...value, model: null })} className="rounded-full bg-surface px-2.5 py-1 text-[11px] text-muted hover:text-on-surface">
              清空（用默认）
            </button>
          )}
        </div>
      )}
      <div className="flex items-center justify-between gap-2">
        <span className="text-xs font-medium text-muted">推理强度</span>
        <Segmented
          label={`${title}推理强度`}
          value={value.effort ?? ''}
          onChange={(e) => onChange({ ...value, effort: e || null })}
          options={EFFORTS}
        />
      </div>
    </div>
  );
}

function RolesDialog({
  roles,
  presets,
  onClose,
  onSaved,
}: {
  roles: ModelRoles;
  presets: Record<string, string[]>;
  onClose: () => void;
  onSaved: () => void;
}) {
  const { confirmPlan } = useShared();
  const [primary, setPrimary] = useState<ModelTarget>({ ...roles.primary });
  const [secondary, setSecondary] = useState<ModelTarget>({ ...roles.secondary });

  const swap = () => {
    setPrimary(secondary);
    setSecondary(primary);
  };

  const submit = async () => {
    if (await confirmPlan(() => previewSaveRoles({ primary, secondary }))) {
      onSaved();
      onClose();
    }
  };

  return (
    <Dialog
      wide
      title="统一设置主 / 次模型"
      onClose={onClose}
      footer={
        <>
          <Button variant="text" className="mr-auto" onClick={swap}>
            <ArrowLeftRight size={14} />
            对调主次
          </Button>
          <Button variant="text" onClick={onClose}>
            取消
          </Button>
          <Button variant="filled" onClick={() => void submit()}>
            预览并全局同步
          </Button>
        </>
      }
    >
      <div className="space-y-3">
        <p className="text-xs text-muted">
          保存在 <span className="font-mono">~/.agents/model-roles.json</span>。保存时会自动把所有绑定了「跟随主模型 / 跟随次模型」的工作流节点与 Orca 入口一并更新。
        </p>
        <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
          <TargetEditor
            title="主模型（主力执行）"
            hint="负责日常主力开发、Bug 初判与自动修复等主流程"
            value={primary}
            presets={presets}
            onChange={setPrimary}
          />
          <TargetEditor
            title="次模型（对照 / Review）"
            hint="负责独立方案挑战、只读代码 Review 与交叉校验"
            value={secondary}
            presets={presets}
            onChange={setSecondary}
          />
        </div>
      </div>
    </Dialog>
  );
}

export function ModelRolesBar({
  roles,
  workflows,
  presets,
  onSaved,
}: {
  roles: ModelRoles;
  workflows: Workflow[];
  presets: Record<string, string[]>;
  onSaved: () => void;
}) {
  const { agent, confirmPlan } = useShared();
  const [editing, setEditing] = useState(false);

  const countSlot = (slot: ModelSlot) => workflows.reduce((n, w) => n + w.steps.filter((s) => s.kind === 'agent' && s.slot === slot).length, 0);
  const primaryCount = countSlot('primary');
  const secondaryCount = countSlot('secondary');
  const same =
    roles.primary.agent === roles.secondary.agent &&
    (roles.primary.model ?? '') === (roles.secondary.model ?? '') &&
    (roles.primary.effort ?? '') === (roles.secondary.effort ?? '');

  const quickSwap = () => {
    if (same) return;
    void confirmPlan(() => previewSaveRoles({ primary: roles.secondary, secondary: roles.primary })).then((ok) => ok && onSaved());
  };

  const renderSlot = (label: string, badgeTone: 'primary' | 'neutral', target: ModelTarget, boundCount: number) => {
    const info = agent(target.agent);
    return (
      <button
        type="button"
        onClick={() => setEditing(true)}
        className="group flex min-w-0 flex-1 items-center gap-2.5 rounded-2xl border border-outline/40 bg-surface-low px-3.5 py-2.5 text-left transition hover:border-primary"
      >
        <Chip tone={badgeTone}>{label}</Chip>
        <AgentDot id={info.id} />
        <div className="min-w-0 flex-1">
          <div className="flex items-baseline gap-1.5 truncate text-xs">
            <span className="font-semibold">{info.name}</span>
            <span className="text-muted">·</span>
            <span className="truncate font-mono text-[11px] text-on-surface/85">{target.model || '默认模型'}</span>
            {target.effort && <span className="text-[11px] text-primary">· {EFFORT_LABEL[target.effort] ?? target.effort}</span>}
          </div>
        </div>
        {boundCount > 0 && <span className="shrink-0 text-[11px] text-muted">{boundCount} 个节点跟随</span>}
        <Pencil size={12} className="shrink-0 text-muted opacity-0 transition group-hover:opacity-100" />
      </button>
    );
  };

  return (
    <>
      <div className="mb-3 flex flex-wrap items-center gap-2">
        {renderSlot('主模型', 'primary', roles.primary, primaryCount)}
        <IconButton label={same ? '当前主次模型相同' : '一键对调主 / 次模型'} disabled={same} onClick={quickSwap}>
          <ArrowLeftRight size={15} />
        </IconButton>
        {renderSlot('次模型', 'neutral', roles.secondary, secondaryCount)}
      </div>
      {editing && <RolesDialog roles={roles} presets={presets} onClose={() => setEditing(false)} onSaved={onSaved} />}
    </>
  );
}
