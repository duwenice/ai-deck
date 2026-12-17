import { ChevronRight, FolderGit2, MessagesSquare } from 'lucide-react';
import { useState } from 'react';

import { Card, CardTitle, Empty, Notice, Tip } from '@/components/ui';
import type { Sum } from '@/features/dashboard/api';
import { count, percent, stamp, tokens, usd } from '@/lib/format';
import { useQuery } from '@/lib/ipc';
import type { SeatRef } from '@/lib/types';

import { loadAttribution, type Attribution, type Cycle } from './api';
import { modelName, spanOf, type Unit } from './cycles';

const repoName = (repo: string) => repo || '未识别项目';
const treeName = (name: string) => name || '主工作区';

const shareOf = (part: Sum, total: Sum, unit: Unit) =>
  unit === 'tokens' || total.cost <= 0 ? part.total / Math.max(1, total.total) : part.cost / total.cost;

function Share({ name, sessions, sum, total, unit, accent, nested }: { name: string; sessions: number; sum: Sum; total: Sum; unit: Unit; accent: string; nested?: boolean }) {
  const share = shareOf(sum, total, unit);
  const byToken = unit === 'tokens';
  return (
    <div className="min-w-0 flex-1 text-left">
      <div className="flex items-baseline gap-2 text-xs">
        <span className={`truncate ${nested ? 'text-muted' : 'font-medium'}`} title={name}>
          {name}
        </span>
        <span className="tabular shrink-0 text-[11px] text-muted">{sessions} 个会话</span>
        <span className="tabular ml-auto shrink-0 font-semibold" title={byToken ? `折算约 ${usd(sum.cost)}` : `${tokens(sum.total)} Token`}>
          {byToken ? tokens(sum.total) : usd(sum.cost)}
        </span>
        <span className="tabular w-11 shrink-0 text-right text-[11px] text-muted">{percent(share)}</span>
      </div>
      <div className={`mt-1 overflow-hidden rounded-full bg-on-surface/8 ${nested ? 'h-[3px]' : 'h-1.5'}`}>
        <div className="h-full rounded-full" style={{ width: `${share * 100}%`, background: accent, opacity: nested ? 0.55 : 1 }} />
      </div>
    </div>
  );
}

function Repos({ data, unit, accent }: { data: Attribution; unit: Unit; accent: string }) {
  const [open, setOpen] = useState<string | null>(null);
  return (
    <ul className="max-h-96 space-y-0.5 overflow-y-auto pr-2">
      {data.repos.map((r) => {
        const split = r.worktrees.length > 1 || r.worktrees[0]?.name !== '';
        const expanded = open === r.repo;
        return (
          <li key={r.repo}>
            <button
              type="button"
              disabled={!split}
              aria-expanded={split ? expanded : undefined}
              onClick={() => setOpen(expanded ? null : r.repo)}
              className="flex w-full items-center gap-1.5 rounded-lg px-1 py-1.5 transition enabled:hover:bg-surface-high/70"
            >
              <ChevronRight size={13} className={`shrink-0 text-muted transition-transform ${expanded ? 'rotate-90' : ''} ${split ? '' : 'invisible'}`} />
              <Share name={repoName(r.repo)} sessions={r.sessions} sum={r.sum} total={data.total} unit={unit} accent={accent} />
            </button>
            {expanded && (
              <ul className="mb-1.5 ml-6 space-y-2 border-l border-outline/40 py-1 pl-3 pr-1">
                {r.worktrees.map((w) => (
                  <li key={w.name} className="flex">
                    <Share nested name={treeName(w.name)} sessions={w.sessions} sum={w.sum} total={data.total} unit={unit} accent={accent} />
                  </li>
                ))}
              </ul>
            )}
          </li>
        );
      })}
    </ul>
  );
}

function Sessions({ data, unit }: { data: Attribution; unit: Unit }) {
  const byToken = unit === 'tokens';
  return (
    <div className="max-h-96 overflow-y-auto pr-2.5">
      <table className="tabular w-full table-fixed text-right text-xs">
        <thead className="sticky top-0 z-10 bg-surface-low text-[11px] text-muted">
          <tr>
            <th scope="col" className="pb-1.5 text-left font-medium">
              会话
            </th>
            <th scope="col" className="w-12 pb-1.5 font-medium">
              请求
            </th>
            <th scope="col" className="w-15 pb-1.5 font-medium" title="平均每次请求带多少上下文">
              上下文
            </th>
            <th scope="col" className="w-14 pb-1.5 font-medium">
              命中率
            </th>
            <th scope="col" className="w-16 pb-1.5 font-medium">
              {byToken ? 'Token' : '费用'}
            </th>
          </tr>
        </thead>
        <tbody>
          {data.sessions.map((s) => (
            <tr key={s.session} className="border-t border-outline/30" title={`会话 ${s.session}\n${stamp(s.first_at)} – ${stamp(s.last_at)}\n${tokens(s.sum.total)} Token · 约 ${usd(s.sum.cost)}`}>
              <td className="py-1.5 text-left">
                <div className="truncate font-medium">
                  {repoName(s.repo)}
                  {s.worktree && <span className="font-normal text-muted"> / {s.worktree}</span>}
                </div>
                <div className="truncate text-[11px] text-muted">
                  {stamp(s.first_at)} · {modelName(s.main_model)}
                </div>
              </td>
              <td>{count(s.sum.requests)}</td>
              <td>{tokens(s.avg_context).replace(/\.\d(?=K)/, '')}</td>
              <td>{s.hit_rate === null ? '—' : percent(s.hit_rate)}</td>
              <td className="font-semibold">{byToken ? tokens(s.sum.total) : usd(s.sum.cost)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

export function AttributionCard({ target, group, cycle, unit, accent, version }: { target: SeatRef; group: string | null; cycle: Cycle; unit: Unit; accent: string; version: string }) {
  const key = `${target.agent}/${target.seat}/${group}/${cycle.start}/${cycle.end}`;
  const { data, error } = useQuery(`attribution:${version}:${key}`, () => loadAttribution(target, group, cycle.start, cycle.end).then((found) => ({ key, found })));
  const found = data?.key === key ? data.found : undefined;
  if (error) return <Notice tone="error">{error}</Notice>;
  return (
    <section aria-label="用量归因" className="space-y-2">
      <header className="flex flex-wrap items-center gap-x-2 px-1">
        <h2 className="text-[13px] font-semibold">用在哪了</h2>
        <span className="tabular text-[11px] text-muted">
          {spanOf(cycle)}
          {found && ` · 共 ${tokens(found.total.total)} Token · 约 ${usd(found.total.cost)} · ${found.session_count} 个会话`}
        </span>
        <Tip align="left">统计整个周期的本机用量。上方「本机已用」只算到最近一次读到额度百分比的时刻，所以可能略少。</Tip>
      </header>
      <div className="grid grid-cols-1 items-start gap-3 lg:grid-cols-2">
        <Card className="min-h-40">
          <CardTitle icon={<FolderGit2 size={16} />}>按仓库</CardTitle>
          {found && (found.repos.length > 0 ? <Repos data={found} unit={unit} accent={accent} /> : <Empty>这段时间本机没有用量</Empty>)}
        </Card>
        <Card className="min-h-40">
          <CardTitle icon={<MessagesSquare size={16} />}>
            {unit === 'tokens' ? '最耗 Token 的会话' : '最花钱的会话'}{' '}
            {found && found.session_count > found.sessions.length && <span className="ml-1 text-[11px] font-normal text-muted">前 {found.sessions.length} 个</span>}
          </CardTitle>
          {found && (found.sessions.length > 0 ? <Sessions data={found} unit={unit} /> : <Empty>这段时间本机没有用量</Empty>)}
        </Card>
      </div>
    </section>
  );
}
