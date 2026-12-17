import { FilePen, FolderPlus, Link2, Link2Off, TerminalSquare, Trash2 } from 'lucide-react';
import { useState, type ReactNode } from 'react';

import type { DiffLine, PlanView } from '@/lib/types';

import { Button, Dialog, Disclosure, Notice } from './ui';

const ICONS: Record<string, ReactNode> = {
  write: <FilePen size={15} />,
  delete: <Trash2 size={15} />,
  link: <Link2 size={15} />,
  unlink: <Link2Off size={15} />,
  mkdir: <FolderPlus size={15} />,
  run: <TerminalSquare size={15} />,
};

const LINE: Record<string, string> = {
  '+': 'bg-ok-container/60 text-ok',
  '-': 'bg-error-container/60 text-error',
  '@': 'text-muted',
};

export function Diff({ lines }: { lines: DiffLine[] }) {
  return (
    <pre className="selectable mt-2 max-h-72 overflow-auto rounded-xl bg-surface py-2 font-mono text-[11px] leading-[1.6]">
      {lines.map((l, i) => (
        <div key={i} className={`w-max min-w-full whitespace-pre px-3 ${LINE[l.tag] ?? ''}`}>
          {l.tag === '@' ? l.text : `${l.tag} ${l.text}`}
        </div>
      ))}
    </pre>
  );
}

/** 只用于重操作。正面讲清会发生什么，具体改了哪些文件收在技术详情里 */
export function PlanDialog({ plan, onApply, onCancel }: { plan: PlanView; onApply: () => Promise<void>; onCancel: () => void }) {
  const [busy, setBusy] = useState(false);
  return (
    <Dialog
      title={plan.title}
      onClose={() => !busy && onCancel()}
      footer={
        <>
          <span className="mr-auto text-xs text-muted">执行前会自动备份，可随时撤销</span>
          <Button variant="text" onClick={onCancel} disabled={busy}>
            取消
          </Button>
          <Button
            variant="filled"
            disabled={busy}
            onClick={() => {
              setBusy(true);
              void onApply();
            }}
          >
            {busy ? '执行中…' : '确认执行'}
          </Button>
        </>
      }
    >
      <div className="space-y-3">
        {plan.summary && <p className="text-[13px] leading-relaxed">{plan.summary}</p>}
        {plan.warnings.map((w) => (
          <Notice key={w} tone="warn">
            {w}
          </Notice>
        ))}
        <Disclosure summary={<span className="text-xs text-muted">查看技术详情（{plan.items.length} 项改动）</span>}>
          <div className="mt-2 space-y-2">
            {plan.items.map((item, i) => (
              <div key={i} className="rounded-2xl bg-surface-low px-4 py-3">
                <div className="flex items-start gap-2.5">
                  <span className="mt-0.5 text-primary">{ICONS[item.kind]}</span>
                  <div className="min-w-0 flex-1">
                    <div className="selectable break-all font-mono text-xs">{item.target}</div>
                    <div className="text-xs text-muted">{item.summary}</div>
                  </div>
                </div>
                {item.diff.length > 0 && <Diff lines={item.diff} />}
              </div>
            ))}
          </div>
        </Disclosure>
      </div>
    </Dialog>
  );
}
