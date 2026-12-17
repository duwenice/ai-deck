import { useState } from 'react';

import { Button, Dialog, Disclosure, Field, Input, Segmented } from '@/components/ui';
import { useShared } from '@/lib/context';
import { errorText } from '@/lib/ipc';
import type { Agent } from '@/lib/types';

import { previewCreate, registerSeat } from './api';

const ROOTS: Record<string, string> = { claude: '~/.claude-seats', codex: '~/.codex-seats' };

/** 目录名只能用英文；名称里没有英文（如「工作账号」）就按序号取一个没用过的 */
function suggestSlug(name: string, used: string[]): string {
  const base = name
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 28);
  for (let n = base ? 1 : 2; ; n++) {
    const slug = !base ? `account-${n}` : n === 1 ? base : `${base}-${n}`;
    if (!used.includes(slug)) return slug;
  }
}

export function NewSeatDialog({
  agents,
  initial,
  taken,
  onClose,
  onDone,
}: {
  agents: Agent[];
  /** 从哪个 Agent 的区块点进来的 */
  initial: string;
  taken: { agent: string; id: string }[];
  onClose: () => void;
  onDone: () => void;
}) {
  const { confirmPlan, toast } = useShared();
  const [agent, setAgent] = useState(initial);
  const [importing, setImporting] = useState(false);
  const [name, setName] = useState('');
  const [custom, setCustom] = useState('');
  const [dir, setDir] = useState('');
  const slug = custom || suggestSlug(name, taken.filter((t) => t.agent === agent).map((t) => t.id));
  const ready = importing ? dir !== '' : name.trim() !== '';

  const submit = async () => {
    onClose();
    if (!importing) {
      if (await confirmPlan(() => previewCreate({ agent, slug, name }))) onDone();
      return;
    }
    try {
      await registerSeat({ agent, slug: dir.replace(/\/+$/, '').split('/').pop() ?? '', name, dir });
      toast('已添加账号');
      onDone();
    } catch (e) {
      toast(errorText(e), true);
    }
  };

  return (
    <Dialog
      title="添加账号"
      onClose={onClose}
      footer={
        <>
          <Button variant="text" className="mr-auto" onClick={() => setImporting(!importing)}>
            {importing ? '改为新建账号' : '导入已有目录'}
          </Button>
          <Button variant="text" onClick={onClose}>
            取消
          </Button>
          <Button variant="filled" disabled={!ready} onClick={() => void submit()}>
            {importing ? '添加' : '创建'}
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <Segmented label="Agent" value={agent} onChange={setAgent} options={agents.map((a) => ({ value: a.id, label: a.name }))} />
        <Field label="名称">
          <Input autoFocus value={name} placeholder="工作账号" onChange={(e) => setName(e.target.value)} />
        </Field>
        {importing ? (
          <Field label="目录" hint="目录里的内容不会改动">
            <Input value={dir} placeholder={`${ROOTS[agent] ?? '~'}/work`} onChange={(e) => setDir(e.target.value.trim())} />
          </Field>
        ) : (
          <Disclosure summary={<span className="text-xs text-muted">保存位置</span>} extra={name.trim() || custom ? `${ROOTS[agent] ?? ''}/${slug}` : undefined}>
            <div className="mt-2">
              <Field label="目录名" hint="小写字母、数字和连字符，留空则自动生成">
                <Input value={custom} placeholder={slug} onChange={(e) => setCustom(e.target.value.trim().toLowerCase())} />
              </Field>
            </div>
          </Disclosure>
        )}
      </div>
    </Dialog>
  );
}
