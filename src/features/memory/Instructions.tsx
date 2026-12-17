import { Plus, X } from 'lucide-react';
import { useState } from 'react';

import { AgentBadge } from '@/components/AgentBadge';
import { Button, Chip, Dialog, Field, IconButton, Input, Notice } from '@/components/ui';
import { useShared } from '@/lib/context';
import { errorText, useQuery } from '@/lib/ipc';
import { useNavigation, useViewState } from '@/lib/navigation';

import { addInstruction, loadInstructions, previewSaveInstruction, readInstruction, removeInstruction, revealInstruction, type InstructionFile } from './api';
import { DocumentPane } from './DocumentPane';

const SCOPES: Record<InstructionFile['scope'], { label: string; hint: string }> = {
  global: { label: '账号级', hint: '这个账号的所有会话都会读到' },
  workspace: { label: '工作区级', hint: '只有在这个目录下打开的会话会读到' },
  extra: { label: '手动添加', hint: '你自己加进列表的文件' },
};

function AddDialog({ onClose, onAdded }: { onClose: () => void; onAdded: () => void }) {
  const [path, setPath] = useState('');
  const [error, setError] = useState<string | null>(null);
  const submit = () => void addInstruction(path).then(onAdded, (e) => setError(errorText(e)));
  return (
    <Dialog
      title="添加指令文件"
      onClose={onClose}
      footer={
        <>
          <Button variant="text" onClick={onClose}>
            取消
          </Button>
          <Button variant="filled" disabled={!path.trim()} onClick={submit}>
            添加
          </Button>
        </>
      }
    >
      <div className="space-y-3">
        <Field label="文件路径" hint="已经存在的 Markdown 文件。这里只是加进列表，不会改动文件">
          <Input autoFocus value={path} placeholder="~/work/CLAUDE.md" onChange={(e) => setPath(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && path.trim() && submit()} />
        </Field>
        {error && <Notice tone="error">{error}</Notice>}
      </div>
    </Dialog>
  );
}

export function Instructions() {
  const { agents, revision, toast } = useShared();
  const { leave } = useNavigation();
  const { data, error, reload } = useQuery(`instructions:${revision}`, loadInstructions);
  const [selected, setSelected] = useViewState<string | null>('memory.instruction', null);
  const [adding, setAdding] = useState(false);
  const files = data ?? [];
  const current = files.find((f) => f.id === selected) ?? files.find((f) => f.exists) ?? files[0];
  const groups = [...agents.map((a) => a.id), null].map((agent) => ({ agent, files: files.filter((f) => f.agent === agent) })).filter((g) => g.files.length > 0);
  return (
    <div className="grid h-full min-h-0 grid-cols-[minmax(240px,320px)_minmax(0,1fr)] gap-3">
      <div className="flex min-h-0 min-w-0 flex-col gap-3">
        {error && <Notice tone="error">{error}</Notice>}
        <div className="-mr-2 min-h-0 flex-1 space-y-4 overflow-y-auto pr-2">
          {groups.map((g) => (
            <section key={g.agent ?? 'extra'} className="space-y-1">
              {g.agent ? <AgentBadge id={g.agent} /> : <h2 className="px-1 text-xs font-semibold text-muted">手动添加</h2>}
              {g.files.map((f) => (
                <button
                  key={f.id}
                  type="button"
                  aria-current={f.id === current?.id ? 'true' : undefined}
                  onClick={() => f.id !== current?.id && leave(() => setSelected(f.id))}
                  className={`block w-full rounded-xl px-3 py-2 text-left transition ${f.id === current?.id ? 'bg-secondary-container text-on-secondary-container' : 'hover:bg-surface-high'}`}
                >
                  <div className="flex items-center gap-2">
                    <span className="min-w-0 flex-1 truncate text-xs font-semibold">{f.label}</span>
                    {!f.exists && <span className="shrink-0 text-[11px] text-muted">未创建</span>}
                  </div>
                  <div className="truncate font-mono text-[11px] text-muted" title={f.path}>
                    {f.path}
                  </div>
                </button>
              ))}
            </section>
          ))}
        </div>
        <Button onClick={() => leave(() => setAdding(true))}>
          <Plus size={14} />
          添加指令文件
        </Button>
      </div>
      {current && (
        <DocumentPane
          key={current.id}
          title={current.label}
          source={{
            read: () => readInstruction(current.id),
            save: (text, hash) => previewSaveInstruction(current.id, text, hash),
            reveal: () => revealInstruction(current.id),
          }}
          meta={<Chip title={SCOPES[current.scope].hint}>{SCOPES[current.scope].label}</Chip>}
          actions={
            current.scope === 'extra' && (
              <IconButton label="从列表移除，不删除文件" onClick={() => leave(() => void removeInstruction(current.id).then(reload, (e) => toast(errorText(e), true)))}>
                <X size={15} />
              </IconButton>
            )
          }
        />
      )}
      {adding && (
        <AddDialog
          onClose={() => setAdding(false)}
          onAdded={() => {
            setAdding(false);
            reload();
          }}
        />
      )}
    </div>
  );
}
