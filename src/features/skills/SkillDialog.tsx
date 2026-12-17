import { FolderOpen, Save, Trash2 } from 'lucide-react';
import { useEffect, useState } from 'react';

import { Markdown } from '@/components/markdown';
import { Diff } from '@/components/PlanDialog';
import { Button, Dialog, Notice, Segmented } from '@/components/ui';
import type { Conflict } from '@/features/memory/api';
import { useShared } from '@/lib/context';
import { errorText, useQuery } from '@/lib/ipc';

import { loadSkill, previewDeleteSkill, previewSaveSkill, revealSkill } from './api';

const toEditor = (text: string) => text.replace(/\r\n/g, '\n');
const toFile = (text: string, original: string) => (original.includes('\r\n') ? text.replace(/\n/g, '\r\n') : text);

export function SkillDialog({ name, onClose }: { name: string; onClose: () => void }) {
  const { revision, applyPlan, confirmPlan, toast } = useShared();
  const { data, error, reload } = useQuery(`skill:${name}:${revision}`, () => loadSkill(name));
  const [draft, setDraft] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [conflict, setConflict] = useState<Conflict | null>(null);

  const editing = draft !== null;
  const dirty = data !== undefined && draft !== null && draft !== toEditor(data.text);

  useEffect(() => {
    setDraft(null);
    setConflict(null);
  }, [name]);

  const save = async (baseHash?: string) => {
    if (!data || draft === null || saving) return;
    setSaving(true);
    try {
      const reply = await previewSaveSkill(name, toFile(draft, data.text), baseHash ?? data.hash);
      if (reply.status === 'conflict') {
        setConflict(reply);
      } else if (await applyPlan(() => Promise.resolve(reply.plan))) {
        setConflict(null);
        setDraft(null);
        reload();
      }
    } catch (e) {
      toast(errorText(e), true);
    }
    setSaving(false);
  };

  const remove = async () => {
    if (await confirmPlan(() => previewDeleteSkill(name))) {
      onClose();
    }
  };

  return (
    <Dialog
      wide
      title={name}
      onClose={onClose}
      footer={
        <>
          <span className="selectable mr-auto min-w-0 break-all font-mono text-[11px] text-muted">{data?.source}</span>
          <Button variant="danger" disabled={!data || saving} onClick={() => void remove()}>
            <Trash2 size={14} />
            删除
          </Button>
          <Button disabled={!data} onClick={() => void revealSkill(name).catch((e) => toast(errorText(e), true))}>
            <FolderOpen size={14} />
            在 Finder 中显示
          </Button>
          {editing && (
            <Button variant="filled" disabled={!dirty || saving} onClick={() => void save()}>
              <Save size={14} />
              {saving ? '保存中…' : '保存'}
            </Button>
          )}
        </>
      }
    >
      <div className="space-y-3">
        <div className="flex items-center justify-between gap-2">
          <div className="text-xs text-muted">{dirty ? <span className="text-warn">有未保存的修改</span> : '查看或直接编辑 SKILL.md，保存前会自动备份'}</div>
          <Segmented
            label="显示方式"
            value={editing ? 'edit' : 'preview'}
            disabled={!data}
            onChange={(v) => {
              if (v === 'edit') setDraft(toEditor(data!.text));
              else {
                setConflict(null);
                setDraft(null);
              }
            }}
            options={[
              { value: 'preview', label: '预览' },
              { value: 'edit', label: '编辑' },
            ]}
          />
        </div>
        {error && <Notice tone="error">{error}</Notice>}
        {conflict && (
          <Notice
            tone="warn"
            action={
              <div className="flex shrink-0 items-center gap-1.5">
                <Button
                  variant="danger"
                  onClick={() => {
                    const hash = conflict.current_hash;
                    setConflict(null);
                    void save(hash);
                  }}
                >
                  覆盖保存
                </Button>
                <Button
                  onClick={() => {
                    setConflict(null);
                    setDraft(null);
                    reload();
                  }}
                >
                  重新载入
                </Button>
              </div>
            }
          >
            <div>{conflict.message}</div>
            <Diff lines={conflict.diff} />
          </Notice>
        )}
        {data && editing && (
          <textarea
            aria-label={`编辑 ${name}`}
            spellCheck={false}
            rows={20}
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            className="w-full resize-y rounded-2xl border border-outline bg-surface px-4 py-3 font-mono text-xs leading-relaxed outline-none focus:border-primary"
          />
        )}
        {data && !editing && <Markdown source={data.text} />}
      </div>
    </Dialog>
  );
}
