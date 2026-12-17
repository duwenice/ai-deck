import { FolderOpen, Save } from 'lucide-react';
import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';

import { Markdown, type LinkResolver } from '@/components/markdown';
import { Diff } from '@/components/PlanDialog';
import { Button, Dialog, IconButton, Notice, Segmented } from '@/components/ui';
import { useShared } from '@/lib/context';
import { ago, clock } from '@/lib/format';
import { errorText } from '@/lib/ipc';
import { useNavigation } from '@/lib/navigation';

import type { Conflict, MemoryDocument, SaveReply } from './api';

export interface DocumentSource {
  read: () => Promise<MemoryDocument>;
  save: (text: string, baseHash: string) => Promise<SaveReply>;
  reveal: () => Promise<void>;
}

/** 输入框只认 \n；原文件用 \r\n 的，保存时换回去，免得整篇都算改动 */
const toEditor = (text: string) => text.replace(/\r\n/g, '\n');
const toFile = (text: string, original: string) => (original.includes('\r\n') ? text.replace(/\n/g, '\r\n') : text);

function ConflictDialog({ conflict, onReload, onKeepMine, onClose }: { conflict: Conflict; onReload: () => void; onKeepMine: () => void; onClose: () => void }) {
  return (
    <Dialog
      wide
      title={conflict.message}
      onClose={onClose}
      footer={
        <>
          <Button variant="text" className="mr-auto" onClick={onClose}>
            继续编辑
          </Button>
          <Button variant="danger" onClick={onKeepMine}>
            仍用我的版本保存
          </Button>
          <Button variant="filled" onClick={onReload}>
            重新载入
          </Button>
        </>
      }
    >
      <p className="text-muted">
        红色是文件里现在的内容，绿色是你编辑的内容。「重新载入」会放弃你的修改；「仍用我的版本保存」会盖掉别处的改动，原文件会先备份。
      </p>
      <Diff lines={conflict.diff} />
    </Dialog>
  );
}

/**
 * 右侧的预览和编辑。由外层按文件设置 `key`，换文件就是全新的一份。
 * 有没保存的修改时不跟随后台刷新，保存时带上打开那一刻的指纹让后端核对。
 */
export function DocumentPane({ source, title, meta, actions, resolver }: { source: DocumentSource; title: string; meta?: ReactNode; actions?: ReactNode; resolver?: LinkResolver }) {
  const { revision, applyPlan, toast } = useShared();
  const { setDirty, discards, leave } = useNavigation();
  const [doc, setDoc] = useState<MemoryDocument | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [draft, setDraft] = useState<string | null>(null);
  const [conflict, setConflict] = useState<Conflict | null>(null);
  const [saving, setSaving] = useState(false);
  const dirty = doc !== null && draft !== null && draft !== toEditor(doc.text);

  const latest = useRef({ source, dirty });
  latest.current = { source, dirty };

  const load = useCallback(async () => {
    const next = await latest.current.source.read();
    setDoc(next);
    setError(null);
    return next;
  }, []);

  useEffect(() => {
    if (latest.current.dirty) return;
    let alive = true;
    latest.current.source.read().then(
      (next) => {
        // 读的这会儿用户可能已经开始改了
        if (!alive || latest.current.dirty) return;
        setDoc(next);
        setError(null);
        setDraft((d) => (d === null ? null : toEditor(next.text)));
      },
      (e) => alive && setError(errorText(e)),
    );
    return () => {
      alive = false;
    };
  }, [revision]);

  useEffect(() => {
    setDirty(dirty);
    return () => setDirty(false);
  }, [dirty, setDirty]);

  // 放弃后即使没有离开（例如接着取消了删除），也要回到没改过的样子
  const seen = useRef(discards);
  useEffect(() => {
    if (seen.current === discards) return;
    seen.current = discards;
    setDraft(null);
  }, [discards]);

  const save = async (baseHash?: string) => {
    if (!doc || draft === null || saving) return;
    setSaving(true);
    try {
      const reply = await source.save(toFile(draft, doc.text), baseHash ?? doc.hash);
      if (reply.status === 'conflict') setConflict(reply);
      else if (await applyPlan(() => Promise.resolve(reply.plan))) await load();
    } catch (e) {
      toast(errorText(e), true);
    }
    setSaving(false);
  };

  const onSave = useRef(save);
  onSave.current = save;
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!e.metaKey || e.key !== 's' || e.shiftKey || e.altKey || e.ctrlKey) return;
      e.preventDefault();
      if (latest.current.dirty && !document.querySelector('dialog[open]')) void onSave.current();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  const editing = draft !== null;
  const reload = () => {
    setConflict(null);
    void load().then(
      (next) => setDraft(toEditor(next.text)),
      (e) => toast(errorText(e), true),
    );
  };

  return (
    <section aria-label={title} className="flex h-full min-h-0 min-w-0 flex-col rounded-2xl bg-surface-low">
      <header className="space-y-1.5 border-b border-outline/40 px-4 py-3">
        <div className="flex flex-wrap items-center gap-x-2 gap-y-1.5">
          <h2 className="selectable min-w-0 truncate text-sm font-semibold" title={title}>
            {title}
          </h2>
          {dirty && <span className="shrink-0 text-[11px] text-warn">未保存</span>}
          <div className="ml-auto flex shrink-0 items-center gap-1">
            {editing && (
              <Button variant="filled" disabled={!dirty || saving} title="⌘S" onClick={() => void save()}>
                <Save size={13} />
                保存
              </Button>
            )}
            <Segmented
              label="显示方式"
              value={editing ? 'edit' : 'preview'}
              disabled={!doc}
              onChange={(v) => (v === 'edit' ? setDraft(toEditor(doc!.text)) : leave(() => setDraft(null)))}
              options={[
                { value: 'preview', label: '预览' },
                { value: 'edit', label: '编辑' },
              ]}
            />
            <IconButton label="在 Finder 中显示" disabled={!doc?.exists} onClick={() => void source.reveal().catch((e) => toast(errorText(e), true))}>
              <FolderOpen size={15} />
            </IconButton>
            {actions}
          </div>
        </div>
        <div className="flex flex-wrap items-center gap-x-2 gap-y-1 text-[11px] text-muted">
          {meta}
          {doc && <span className="selectable min-w-0 break-all font-mono">{doc.path}</span>}
          {doc?.modified != null && <span title={clock(doc.modified)}>修改于 {ago(doc.modified)}</span>}
        </div>
      </header>
      {error && (
        <div className="p-4">
          <Notice tone="error">{error}</Notice>
        </div>
      )}
      {doc && editing && (
        <textarea
          aria-label={`编辑 ${title}`}
          spellCheck={false}
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          className="min-h-0 flex-1 resize-none rounded-b-2xl bg-transparent px-4 py-3 font-mono text-xs leading-relaxed outline-none"
        />
      )}
      {doc && !editing && (
        <div className="min-h-0 flex-1 overflow-y-auto overflow-x-hidden px-4 py-3">
          {doc.text.trim() ? (
            <Markdown source={doc.text} resolver={resolver} />
          ) : (
            <p className="text-xs text-muted">{doc.exists ? '这个文件是空的' : '还没有创建这个文件。点「编辑」写入内容，保存后就会创建'}</p>
          )}
        </div>
      )}
      {conflict && (
        <ConflictDialog
          conflict={conflict}
          onClose={() => setConflict(null)}
          onReload={reload}
          onKeepMine={() => {
            setConflict(null);
            void save(conflict.current_hash);
          }}
        />
      )}
    </section>
  );
}
