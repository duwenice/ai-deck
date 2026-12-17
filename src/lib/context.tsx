import { listen } from '@tauri-apps/api/event';
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';

import { PlanDialog } from '@/components/PlanDialog';

import { call, errorText, useQuery } from './ipc';
import type { Agent, ApplyResult, PlanView } from './types';

export interface ScanProgress {
  done: number;
  total: number;
  bytes_done: number;
  bytes_total: number;
}

interface Toast {
  id: number;
  text: string;
  error: boolean;
  /** 有值时带「撤销」按钮 */
  backup?: string;
}

interface Shared {
  agents: Agent[];
  agent: (id: string) => Agent;
  /** 每次扫描完成或配置变更后 +1，各页面据此重新取数 */
  revision: number;
  /** 额度单独更新时 +1，只有额度相关的视图跟着刷新 */
  quotaRevision: number;
  scan: ScanProgress | null;
  startScan: () => void;
  toast: (text: string, error?: boolean) => void;
  /** 重操作：弹窗确认后执行。返回是否真的执行了 */
  confirmPlan: (load: () => Promise<PlanView>) => Promise<boolean>;
  /** 轻操作：直接备份并执行，提示里可撤销。返回是否真的执行了 */
  applyPlan: (load: () => Promise<PlanView>) => Promise<boolean>;
}

const Context = createContext<Shared | null>(null);

export const useShared = () => {
  const v = useContext(Context);
  if (!v) throw new Error('缺少 SharedProvider');
  return v;
};

interface Pending {
  plan: PlanView;
  settle: (applied: boolean) => void;
}

export function SharedProvider({ children }: { children: ReactNode }) {
  const agents = useQuery('agents', () => call<Agent[]>('agents'));
  const [revision, setRevision] = useState(0);
  const [quotaRevision, setQuotaRevision] = useState(0);
  const [scan, setScan] = useState<ScanProgress | null>(null);
  const [toasts, setToasts] = useState<Toast[]>([]);
  const [pending, setPending] = useState<Pending | null>(null);

  const push = useCallback((text: string, error: boolean, backup?: string) => {
    const id = Date.now() + Math.random();
    setToasts((t) => [...t.slice(-2), { id, text, error, backup }]);
    setTimeout(() => setToasts((t) => t.filter((x) => x.id !== id)), error ? 9000 : backup ? 6000 : 3500);
  }, []);
  const toast = useCallback((text: string, error = false) => push(text, error), [push]);

  useEffect(() => {
    const subscriptions = [
      listen<ScanProgress>('scan-progress', (e) => setScan(e.payload)),
      listen('scan-finished', () => {
        setScan(null);
        setRevision((r) => r + 1);
      }),
      listen('quota-updated', () => setQuotaRevision((r) => r + 1)),
      listen<string>('scan-failed', (e) => {
        setScan(null);
        toast(`扫描失败：${e.payload}`, true);
      }),
    ];
    return () => subscriptions.forEach((s) => void s.then((off) => off()));
  }, [toast]);

  const startScan = useCallback(() => {
    setScan({ done: 0, total: 0, bytes_done: 0, bytes_total: 0 });
    call('usage_scan').catch((e) => {
      setScan(null);
      toast(errorText(e), true);
    });
  }, [toast]);

  const execute = useCallback(
    async (plan: PlanView, text: string, undoable: boolean) => {
      const r = await call<ApplyResult>('change_apply', { id: plan.id });
      push(text, false, undoable ? r.backup_id : undefined);
      setRevision((x) => x + 1);
    },
    [push],
  );

  // 连点几个开关时排队执行：后一个要基于前一个写完的文件
  const queue = useRef<Promise<unknown>>(Promise.resolve());
  const applyPlan = useCallback(
    (load: () => Promise<PlanView>) => {
      const job = queue.current.then(async () => {
        try {
          const plan = await load();
          if (plan.items.length === 0) {
            toast(plan.warnings[0] ?? '已经是这个状态了');
            return false;
          }
          await execute(plan, [plan.title, ...plan.warnings].join('。'), true);
          return true;
        } catch (e) {
          toast(errorText(e), true);
          return false;
        }
      });
      queue.current = job;
      return job;
    },
    [execute, toast],
  );

  const confirmPlan = useCallback(
    async (load: () => Promise<PlanView>) => {
      try {
        const plan = await load();
        if (plan.items.length === 0) {
          toast(plan.warnings[0] ?? '已经是这个状态了');
          return false;
        }
        return await new Promise<boolean>((settle) => setPending({ plan, settle }));
      } catch (e) {
        toast(errorText(e), true);
        return false;
      }
    },
    [toast],
  );

  const close = (applied: boolean) => {
    pending?.settle(applied);
    setPending(null);
  };

  const undo = async (toastId: number, backup: string) => {
    setToasts((t) => t.filter((x) => x.id !== toastId));
    try {
      const plan = await call<PlanView>('backup_restore_preview', { id: backup });
      // 之后又被改过时，撤销会丢掉后来的内容，这种要先问
      if (plan.warnings.length > 0) await confirmPlan(() => Promise.resolve(plan));
      else await execute(plan, `已${plan.title}`, false);
    } catch (e) {
      toast(errorText(e), true);
    }
  };

  const apply = async (plan: PlanView) => {
    try {
      await execute(plan, `已完成：${plan.title}`, true);
      close(true);
    } catch (e) {
      toast(errorText(e), true);
      close(false);
    }
  };

  const list = agents.data;
  const value = useMemo<Shared>(
    () => ({
      agents: list ?? [],
      agent: (id) => list?.find((a) => a.id === id) ?? { id, name: id, color: '#888888', binary: id, can_create_seat: false },
      revision,
      quotaRevision,
      scan,
      startScan,
      toast,
      confirmPlan,
      applyPlan,
    }),
    [list, revision, quotaRevision, scan, startScan, toast, confirmPlan, applyPlan],
  );

  return (
    <Context value={value}>
      {children}
      {pending && <PlanDialog plan={pending.plan} onApply={() => apply(pending.plan)} onCancel={() => close(false)} />}
      <div aria-live="polite" className="pointer-events-none fixed inset-x-0 bottom-5 z-50 flex flex-col items-center gap-2">
        {toasts.map((t) => (
          <div
            key={t.id}
            className={`selectable pointer-events-auto flex max-w-xl items-center gap-3 rounded-xl px-4 py-2.5 shadow-lg ${
              t.error ? 'bg-error-container text-error' : 'bg-on-surface text-surface'
            }`}
          >
            {t.text}
            {t.backup && (
              <button type="button" className="shrink-0 font-semibold underline-offset-2 hover:underline" onClick={() => void undo(t.id, t.backup!)}>
                撤销
              </button>
            )}
          </div>
        ))}
      </div>
    </Context>
  );
}
