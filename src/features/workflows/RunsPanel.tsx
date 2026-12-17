import { History, RefreshCw } from 'lucide-react';

import { Card, Chip, Disclosure, Empty, IconButton, Notice } from '@/components/ui';
import { ago, clock } from '@/lib/format';
import { useQuery } from '@/lib/ipc';

import { loadOrcaRuns } from './api';

const STATUS: Record<string, { label: string; tone: 'ok' | 'warn' | 'error' | 'neutral' | 'primary' }> = {
  completed: { label: '已完成', tone: 'ok' },
  running: { label: '运行中', tone: 'primary' },
  queued: { label: '排队中', tone: 'primary' },
  skipped_precheck: { label: '前置跳过', tone: 'neutral' },
  failed: { label: '失败', tone: 'error' },
  cancelled: { label: '已取消', tone: 'warn' },
};

export function RunsPanel({ automationId }: { automationId: string }) {
  const { data, error, loading, reload } = useQuery(`orca-runs:${automationId}`, () => loadOrcaRuns(automationId, 10));
  return (
    <Card>
      <Disclosure
        summary={
          <>
            <History size={15} className="text-primary" />
            <h3 className="text-[13px] font-semibold">最近运行记录</h3>
          </>
        }
        extra={
          <div className="flex items-center gap-2" onClick={(e) => e.stopPropagation()}>
            <span>{data ? `最近 ${data.length} 次` : loading ? '读取中…' : ''}</span>
            <IconButton label="刷新运行记录" className="!size-6" onClick={reload}>
              <RefreshCw size={12} className={loading ? 'animate-spin' : ''} />
            </IconButton>
          </div>
        }
      >
        <div className="mt-2.5 space-y-1.5">
          {error && <Notice tone="error">{error}</Notice>}
          {data?.length === 0 && <Empty>暂无运行记录</Empty>}
          {data?.map((r) => {
            const st = STATUS[r.status] ?? { label: r.status, tone: 'neutral' as const };
            return (
              <div key={r.id} className="flex items-start gap-2.5 rounded-xl bg-surface-mid/70 px-3 py-2 text-xs">
                <span className="tabular shrink-0 font-mono text-[11px] text-muted">{r.run_number ? `#${r.run_number}` : '·'}</span>
                <Chip tone={st.tone}>{st.label}</Chip>
                <span className="min-w-0 flex-1 truncate text-muted" title={r.precheck_stdout ?? r.error ?? undefined}>
                  {r.precheck_stdout ?? (r.status === 'skipped_precheck' ? '前置检查未命中新任务' : r.error ?? (r.trigger === 'manual' ? '手动触发' : '定时触发'))}
                </span>
                {r.started_at !== null && (
                  <span className="shrink-0 text-[11px] text-muted" title={clock(r.started_at)}>
                    {ago(r.started_at)}
                  </span>
                )}
              </div>
            );
          })}
        </div>
      </Disclosure>
    </Card>
  );
}
