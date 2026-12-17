import { ArrowDown, ArrowUp, FileText, Link2, SlidersHorizontal, Terminal, Trash2 } from 'lucide-react';

import { AgentDot } from '@/components/AgentBadge';
import { Button, Chip, IconButton, Switch } from '@/components/ui';
import { useShared } from '@/lib/context';

import type { WorkflowStep } from './api';

const EFFORT_LABEL: Record<string, string> = {
  low: 'Low',
  medium: 'Medium',
  high: 'High',
  xhigh: 'XHigh',
};

export function StepCard({
  step,
  index,
  total,
  onToggle,
  onEdit,
  onEditPrompt,
  onMove,
  onRemove,
}: {
  step: WorkflowStep;
  index: number;
  total: number;
  onToggle: (enabled: boolean) => void;
  onEdit: () => void;
  onEditPrompt: () => void;
  onMove: (delta: -1 | 1) => void;
  onRemove: () => void;
}) {
  const { agent } = useShared();
  const isAgent = step.kind === 'agent';
  const info = isAgent && step.agent ? agent(step.agent) : null;
  const accent = !step.enabled ? 'var(--m-outline)' : info ? info.color : 'var(--m-muted)';

  return (
    <div className="relative">
      <div
        className={`group relative overflow-hidden rounded-2xl border transition ${
          step.enabled ? 'border-outline/50 bg-surface-low hover:border-outline' : 'border-outline/30 bg-surface-low/50 opacity-65'
        }`}
      >
        <div aria-hidden className="absolute inset-y-0 left-0 w-1" style={{ background: accent }} />
        <div className="space-y-2.5 py-3.5 pl-4 pr-3.5">
          <div className="flex flex-wrap items-center gap-2">
            <span
              className="tabular grid size-5 shrink-0 place-items-center rounded-full text-[11px] font-semibold"
              style={{ background: step.enabled ? `${accent}20` : 'var(--m-surface-high)', color: step.enabled ? accent : 'var(--m-muted)' }}
            >
              {index + 1}
            </span>
            <h3 className="text-[13px] font-semibold">{step.name}</h3>
            <span className="font-mono text-[11px] text-muted">#{step.id}</span>
            {step.syncs_orca_entry && (
              <Chip tone="primary" title="保存时自动同步更新关联 Orca 定时任务的执行 Agent 与模型">
                <Link2 size={10} />
                Orca 入口
              </Chip>
            )}
            {isAgent && step.slot === 'primary' && (
              <Chip tone="primary" title="跟随顶部「主模型」设置，切换主模型时会自动同步">
                跟随主模型
              </Chip>
            )}
            {isAgent && step.slot === 'secondary' && (
              <Chip tone="neutral" title="跟随顶部「次模型」设置，切换次模型时会自动同步">
                跟随次模型
              </Chip>
            )}
            {!isAgent && (
              <Chip>
                <Terminal size={10} />
                脚本
              </Chip>
            )}
            {!step.enabled && <Chip tone="warn">已跳过</Chip>}
            <div className="ml-auto flex shrink-0 items-center gap-1">
              <IconButton label="上移一步" className="!size-7" disabled={index === 0} onClick={() => onMove(-1)}>
                <ArrowUp size={13} />
              </IconButton>
              <IconButton label="下移一步" className="!size-7" disabled={index === total - 1} onClick={() => onMove(1)}>
                <ArrowDown size={13} />
              </IconButton>
              <IconButton label="删除步骤" className="!size-7 hover:!text-error" onClick={onRemove}>
                <Trash2 size={13} />
              </IconButton>
              <Switch label={`${step.enabled ? '停用' : '启用'}步骤 ${step.name}`} checked={step.enabled} onChange={onToggle} />
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            {isAgent && info ? (
              <button
                type="button"
                onClick={onEdit}
                title="点击切换 Agent、模型或推理强度"
                className="inline-flex items-center gap-2 rounded-xl border border-outline/50 bg-surface px-3 py-1.5 text-xs transition hover:border-primary"
              >
                <AgentDot id={info.id} />
                <span className="font-semibold">{info.name}</span>
                <span className="text-muted">·</span>
                <span className="font-mono text-[11px] text-on-surface">{step.model || '默认模型'}</span>
                {step.effort && (
                  <>
                    <span className="text-muted">·</span>
                    <span className="text-[11px] text-primary">{EFFORT_LABEL[step.effort] ?? step.effort}</span>
                  </>
                )}
              </button>
            ) : (
              <span className="inline-flex items-center gap-1.5 rounded-xl bg-surface px-3 py-1.5 text-xs text-muted">
                <Terminal size={13} />
                本机脚本检查
              </span>
            )}

            <Button className="!h-7 px-2.5 text-[11px]" onClick={onEdit}>
              <SlidersHorizontal size={12} />
              {isAgent ? '换模型 / 配置' : '配置'}
            </Button>
            {step.prompt_file && (
              <Button variant="text" className="!h-7 px-2.5 text-[11px]" onClick={onEditPrompt}>
                <FileText size={12} />
                查看 / 编辑文件
              </Button>
            )}
          </div>

          {(step.role || step.condition || step.prompt_file) && (
            <div className="space-y-0.5 text-[11px] text-muted">
              {step.role && <p>{step.role}</p>}
              {step.condition && <p className="text-on-surface/75">触发条件：{step.condition}</p>}
              {step.prompt_file && <p className="selectable truncate font-mono opacity-80">{step.prompt_file}</p>}
            </div>
          )}
        </div>
      </div>

      {index < total - 1 && (
        <div aria-hidden className="flex justify-center py-1">
          <div className="flex flex-col items-center text-muted/60">
            <div className="h-3 w-px bg-outline/70" />
            <ArrowDown size={13} className="-mt-1" />
          </div>
        </div>
      )}
    </div>
  );
}
