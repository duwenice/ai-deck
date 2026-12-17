import { useState } from 'react';

import { AgentBadge } from '@/components/AgentBadge';
import { Button, Dialog, Field, Input, TextArea } from '@/components/ui';
import { useShared } from '@/lib/context';
import { seatKey } from '@/lib/types';

import { previewCreateSkill, type SkillTarget } from './api';

const NAME_RE = /^[A-Za-z0-9_-]{1,64}$/;

export function NewSkillDialog({ targets, onClose }: { targets: SkillTarget[]; onClose: () => void }) {
  const { confirmPlan } = useShared();
  const [name, setName] = useState('');
  const [description, setDescription] = useState('');
  const [body, setBody] = useState('# 技能说明\n\n在这里写下触发条件、执行步骤和注意事项。\n');
  const [selected, setSelected] = useState<string[]>(() => targets.map(seatKey));

  const trimmed = name.trim();
  const valid = NAME_RE.test(trimmed);

  const submit = async () => {
    const chosen = targets.filter((t) => selected.includes(seatKey(t))).map((t) => ({ agent: t.agent, seat: t.seat }));
    if (await confirmPlan(() => previewCreateSkill({ name: trimmed, description: description.trim(), body }, chosen))) {
      onClose();
    }
  };

  return (
    <Dialog
      title="新增技能"
      onClose={onClose}
      footer={
        <>
          <Button variant="text" onClick={onClose}>
            取消
          </Button>
          <Button variant="filled" disabled={!valid || !description.trim()} onClick={() => void submit()}>
            创建并预览
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <Field label="技能名称" hint="将创建在 ~/.agents/skills/<名称>/SKILL.md，仅支持英文字母、数字、- 和 _">
          <Input value={name} placeholder="my-skill" onChange={(e) => setName(e.target.value)} />
        </Field>
        <Field label="触发说明（description）" hint="Agent 会先读这段话，决定什么时候启用这个技能">
          <Input value={description} placeholder="例如：排查接口慢查询时使用" onChange={(e) => setDescription(e.target.value)} />
        </Field>
        <Field label="正文（Markdown）">
          <TextArea value={body} onChange={setBody} rows={8} placeholder="写下详细步骤、命令和规范…" />
        </Field>
        {targets.length > 0 && (
          <fieldset>
            <legend className="mb-1.5 text-xs font-medium text-muted">创建后启用到</legend>
            <div className="space-y-1">
              {targets.map((t) => {
                const key = seatKey(t);
                return (
                  <label key={key} className="flex items-center gap-2.5 rounded-xl bg-surface-low px-3 py-2">
                    <input
                      type="checkbox"
                      className="size-4 accent-[var(--m-primary)]"
                      checked={selected.includes(key)}
                      onChange={(e) => setSelected((s) => (e.target.checked ? [...s, key] : s.filter((k) => k !== key)))}
                    />
                    <AgentBadge id={t.agent} />
                    {t.seat !== 'default' && <span className="text-xs text-muted">{t.seat_name}</span>}
                  </label>
                );
              })}
            </div>
          </fieldset>
        )}
      </div>
    </Dialog>
  );
}
