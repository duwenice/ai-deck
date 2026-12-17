import { useState } from 'react';

import { Button, Dialog, Field, Input, Segmented, TextArea } from '@/components/ui';
import { useShared } from '@/lib/context';

import { previewCreateMemory, type MemoryKind } from './api';
import { KINDS } from './labels';

export function NewMemoryDialog({ onClose, onCreated }: { onClose: () => void; onCreated: (file: string) => void }) {
  const { applyPlan } = useShared();
  const [kind, setKind] = useState<MemoryKind>('feedback');
  const [name, setName] = useState('');
  const [title, setTitle] = useState('');
  const [description, setDescription] = useState('');
  const [body, setBody] = useState('');
  const [pin, setPin] = useState(true);
  const [busy, setBusy] = useState(false);

  const submit = async () => {
    setBusy(true);
    // 没建成就留着弹窗，写好的内容不丢
    if (await applyPlan(() => previewCreateMemory({ name, title, description, kind, body, pin }))) onCreated(`${name}.md`);
    else setBusy(false);
  };

  return (
    <Dialog
      title="新建记忆"
      onClose={onClose}
      footer={
        <>
          <Button variant="text" onClick={onClose}>
            取消
          </Button>
          <Button variant="filled" disabled={busy || !name || !description.trim()} onClick={() => void submit()}>
            创建
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <Segmented label="类型" value={kind} onChange={setKind} options={KINDS.map(({ value, label }) => ({ value, label }))} />
        <Field label="名称" hint="就是文件名，其它记忆用 [[名称]] 引用它">
          <Input autoFocus value={name} placeholder={`${kind}_short_name`} onChange={(e) => setName(e.target.value.trim())} />
        </Field>
        <Field label="标题" hint="显示在索引里，留空就用名称">
          <Input value={title} onChange={(e) => setTitle(e.target.value)} />
        </Field>
        <Field label="摘要" hint="一句话，Agent 靠它判断要不要打开这篇">
          <Input value={description} onChange={(e) => setDescription(e.target.value)} />
        </Field>
        <Field label="正文">
          <TextArea rows={8} value={body} onChange={setBody} />
        </Field>
        <label className="flex items-center gap-2.5 text-xs">
          <input type="checkbox" className="size-4 accent-[var(--m-primary)]" checked={pin} onChange={(e) => setPin(e.target.checked)} />
          同时加进常驻索引 MEMORY.md
        </label>
      </div>
    </Dialog>
  );
}
