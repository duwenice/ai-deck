import { useEffect, useState } from 'react';

import { ago, clock, upcoming, until } from '@/lib/format';

import type { QuotaReport, QuotaWindow } from './api';

const STALE_SECONDS = 30 * 60;

export function useNow(everyMs: number) {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), everyMs);
    return () => clearInterval(t);
  }, [everyMs]);
  return now;
}

export const isExpired = (w: QuotaWindow, now: number) => w.resets_at !== null && w.resets_at * 1000 <= now;

/** 平时用 Agent 自己的颜色，快用完才变色 */
const barColor = (used: number, accent: string) => (used >= 95 ? '#ef4444' : used >= 80 ? '#f59e0b' : accent);

export const runsOutAt = (w: QuotaWindow, now: number) => (w.forecast?.kind === 'runs_out' && !isExpired(w, now) ? w.forecast.at : null);

/** 左边是窗口名和倒计时，右边只放百分比，上下几行才能对齐成一条线 */
function Line({ name, detail, title, value, strong }: { name: string; detail?: string; title?: string; value: string; strong?: boolean }) {
  return (
    <div className="flex items-baseline gap-1.5">
      <span className="shrink-0 text-xs font-medium">{name}</span>
      {detail && (
        <span className="tabular min-w-0 truncate text-[11px] text-muted" title={title}>
          · {detail}
        </span>
      )}
      <span className={`tabular ml-auto shrink-0 pl-2 text-right ${strong ? 'text-[13px] font-semibold' : 'text-xs text-muted'}`}>{value}</span>
    </div>
  );
}

export function WindowBar({ w, now, accent, forecast = true }: { w: QuotaWindow; now: number; accent: string; forecast?: boolean }) {
  const expired = isExpired(w, now);
  const used = expired ? 0 : Math.min(100, Math.max(0, w.used_percent ?? 0));
  const known = !expired && w.used_percent !== null;
  const detail = expired ? '已重置' : w.resets_at !== null ? `${until(w.resets_at, now)}重置` : undefined;
  const outAt = runsOutAt(w, now);
  return (
    <div>
      <Line
        name={w.label}
        detail={detail}
        title={w.resets_at === null ? undefined : `${clock(w.resets_at)} 重置`}
        value={known ? `${w.used_percent!.toFixed(0)}%` : expired ? '—' : '未知'}
        strong={known}
      />
      <div
        role="progressbar"
        aria-label={`${w.label}额度已用`}
        aria-valuenow={known || expired ? Math.round(used) : undefined}
        className="mt-1 h-1.5 overflow-hidden rounded-full bg-on-surface/8"
      >
        {used > 0 && <div className="h-full min-w-1.5 rounded-full transition-[width]" style={{ width: `${used}%`, background: barColor(used, accent) }} />}
      </div>
      {forecast && outAt !== null && (
        <p className="tabular mt-1 text-[11px] text-warn" title="按最近的使用速度推算，只作参考">
          预计 {upcoming(outAt, now)} 用完
        </p>
      )}
    </div>
  );
}

/** 分组计的额度里，整组都没用过的收成一行，不占地方 */
export function WindowBars({ windows, now, accent, forecast }: { windows: QuotaWindow[]; now: number; accent: string; forecast?: boolean }) {
  const groups = [...new Set(windows.map((w) => w.group))];
  return groups.map((group) => {
    const own = windows.filter((w) => w.group === group);
    if (group !== null && own.every((w) => w.used_percent === 0)) return <Line key={group} name={group} detail="未使用" value="0%" />;
    return own.map((w) => <WindowBar key={w.label} w={w} now={now} accent={accent} forecast={forecast} />);
  });
}

export const isStale = (report: QuotaReport, now: number) => report.updated_at !== null && now / 1000 - report.updated_at > STALE_SECONDS;

/** 超过 30 分钟没更新时变成提醒色，免得把旧数字当成现在的 */
export function UpdatedAt({ report, now }: { report: QuotaReport; now: number }) {
  if (report.updated_at === null) return null;
  const stale = isStale(report, now);
  return (
    <span className={`text-[11px] ${stale ? 'text-warn' : 'text-muted'}`} title={stale ? `${report.source}。已经超过 30 分钟没有更新` : report.source}>
      更新于 {ago(report.updated_at, now)}
    </span>
  );
}
