import { useState } from 'react';

import { Button, Dialog, Field, Input } from '@/components/ui';
import { useShared } from '@/lib/context';

import { previewSaveWorkflow, type OrcaAutomation, type Workflow } from './api';

const ID_RE = /^[a-z0-9][a-z0-9_-]{0,63}$/;

export function NewWorkflowDialog({
  takenIds,
  automations,
  fromOrca,
  onClose,
  onCreated,
}: {
  takenIds: string[];
  automations: OrcaAutomation[];
  fromOrca?: OrcaAutomation;
  onClose: () => void;
  onCreated: (id: string) => void;
}) {
  const { confirmPlan } = useShared();
  const [name, setName] = useState(fromOrca?.name ?? '');
  const [id, setId] = useState(fromOrca ? `orca-${fromOrca.id.slice(0, 8)}` : '');
  const [description, setDescription] = useState(fromOrca ? `由 Orca 定时任务「${fromOrca.name}」纳管的工作流` : '');
  const [orcaId, setOrcaId] = useState(fromOrca?.id ?? '');

  const trimmedId = id.trim();
  const dup = takenIds.includes(trimmedId);
  const valid = ID_RE.test(trimmedId) && !dup && name.trim().length > 0;

  const submit = async () => {
    const linked = automations.find((a) => a.id === orcaId);
    const steps: Workflow['steps'] = [];
    if (linked?.precheck) {
      steps.push({
        id: 'precheck',
        name: '前置检查',
        role: '决定本轮是否需要启动 Agent',
        enabled: true,
        kind: 'script',
        slot: null,
        agent: null,
        model: null,
        effort: null,
        prompt_file: linked.precheck,
        syncs_orca_entry: false,
        condition: '',
      });
    }
    steps.push({
      id: 'entry',
      name: linked ? `${linked.name} · 执行` : '主执行节点',
      role: '执行核心分析或开发任务',
      enabled: true,
      kind: 'agent',
      slot: 'primary',
      agent: linked?.agent || 'antigravity',
      model: linked?.model ?? null,
      effort: linked?.effort ?? null,
      prompt_file: null,
      syncs_orca_entry: Boolean(linked),
      condition: '',
    });
    const wf: Workflow = {
      id: trimmedId,
      name: name.trim(),
      description: description.trim(),
      orca_automation_id: orcaId || null,
      steps,
    };
    if (await confirmPlan(() => previewSaveWorkflow(wf))) {
      onCreated(trimmedId);
      onClose();
    }
  };

  return (
    <Dialog
      title={fromOrca ? `纳管「${fromOrca.name}」为可视化工作流` : '新建工作流'}
      onClose={onClose}
      footer={
        <>
          <Button variant="text" onClick={onClose}>
            取消
          </Button>
          <Button variant="filled" disabled={!valid} onClick={() => void submit()}>
            创建
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <Field label="工作流名称">
          <Input value={name} placeholder="例如：需求评审与实现流水线" onChange={(e) => setName(e.target.value)} />
        </Field>
        <Field label="工作流 ID（文件名）" hint={dup ? '这个 ID 已存在' : '保存在 ~/.agents/workflows/<ID>.json，仅支持小写字母、数字、- 和 _'}>
          <Input value={id} placeholder="code-review-flow" onChange={(e) => setId(e.target.value.toLowerCase())} />
        </Field>
        <Field label="简介（可选）">
          <Input value={description} placeholder="一句话说明这条多模型工作流用于什么场景" onChange={(e) => setDescription(e.target.value)} />
        </Field>
        {automations.length > 0 && (
          <Field label="关联 Orca 定时任务（可选）" hint="关联后可在界面里直接启停定时任务、同步入口模型、查看运行记录">
            <select
              value={orcaId}
              onChange={(e) => setOrcaId(e.target.value)}
              className="h-9 w-full rounded-xl border border-outline bg-surface px-3 text-[13px] outline-none focus:border-primary"
            >
              <option value="">不关联（纯手动工作流）</option>
              {automations.map((a) => (
                <option key={a.id} value={a.id}>
                  {a.name}（{a.schedule}）
                </option>
              ))}
            </select>
          </Field>
        )}
      </div>
    </Dialog>
  );
}
