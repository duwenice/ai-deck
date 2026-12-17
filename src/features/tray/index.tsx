import { listen } from '@tauri-apps/api/event';
import { AppWindow, ChevronRight, RefreshCw } from 'lucide-react';
import { Fragment, useEffect, useLayoutEffect, useRef, useState } from 'react';

import logo from '@/assets/logo.png';
import { AgentDot } from '@/components/AgentBadge';
import { IconButton } from '@/components/ui';
import { loadDashboard, type Dashboard } from '@/features/dashboard/api';
import { loadQuota, type QuotaCard, type QuotaWindow } from '@/features/quota/api';
import { isExpired, runsOutAt, useNow } from '@/features/quota/WindowBar';
import { loadModelRoles, type ModelRoles } from '@/features/workflows/api';
import { useShared } from '@/lib/context';
import { ago, clock, speed, tokens, until, upcoming, usd } from '@/lib/format';
import { useQuery } from '@/lib/ipc';
import { syncTheme } from '@/lib/theme';

import { dismiss, fitHeight, openMainWindow, quit } from './api';

const COLLAPSE_STALE_SEC = 6 * 3600;

/** 窗口高度跟着内容走。藏着的时候也要量，这样第一次弹出就是对的高度 */
function useFitHeight() {
  const card = useRef<HTMLDivElement>(null);
  const last = useRef(0);
  useLayoutEffect(() => {
    const height = Math.ceil(card.current!.getBoundingClientRect().height);
    if (height === last.current) return;
    last.current = height;
    void fitHeight(height);
  });
  return card;
}

/** 每次弹出 +1，用来重新取数 */
function useOpened() {
  const [opened, setOpened] = useState(0);
  useEffect(() => {
    const subscription = listen('popover-shown', () => {
      syncTheme();
      if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
      setOpened((n) => n + 1);
    });
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && void dismiss();
    window.addEventListener('keydown', onKey);
    return () => {
      void subscription.then((off) => off());
      window.removeEventListener('keydown', onKey);
    };
  }, []);
  return opened;
}

const shortName = (name: string) => name.replace(' Code', '');
const barColor = (used: number, accent: string) => (used >= 95 ? '#ef4444' : used >= 80 ? '#f59e0b' : accent);

const isIdleCard = (c: QuotaCard, now: number) => c.report.windows.every((w) => isExpired(w, now));
const isVeryStale = (c: QuotaCard, now: number) => c.report.updated_at !== null && now / 1000 - c.report.updated_at > COLLAPSE_STALE_SEC;

function Today({ data }: { data: Dashboard | undefined }) {
  const { agent } = useShared();
  const s = data?.speed;
  const total = data?.totals.total ?? 0;
  const cells = [
    { label: '今日 Token', value: data ? tokens(total) : '—', cls: 'text-[21px] leading-6 tracking-tight' },
    { label: '估算费用', value: data ? usd(data.totals.cost) : '—', cls: 'text-[14px] text-ok' },
    { label: '输出速度', value: s?.tok_per_sec ? speed(s.tok_per_sec, s.is_lower_bound) : '—', unit: s?.tok_per_sec ? 't/s' : undefined, cls: 'text-[14px]' },
  ];
  return (
    <section aria-label="今日概览" className="px-3.5 py-2.5">
      <dl className="grid grid-flow-col grid-cols-[1fr_auto_auto] grid-rows-[auto_auto] items-baseline gap-x-4">
        {cells.map((c) => (
          <Fragment key={c.label}>
            <dt className="text-[11px] text-muted">{c.label}</dt>
            <dd className={`tabular font-semibold ${c.cls}`}>
              {c.value}
              {c.unit && <span className="ml-0.5 text-[11px] font-normal text-muted">{c.unit}</span>}
            </dd>
          </Fragment>
        ))}
      </dl>
      {data && total > 0 && (
        <>
          <div aria-hidden className="mt-2 flex h-[3px] gap-px overflow-hidden rounded-full bg-on-surface/6">
            {data.agents.map((a) => (
              <span key={a.agent} className="min-w-[3px]" style={{ flexGrow: a.sum.total / total, background: agent(a.agent).color }} />
            ))}
          </div>
          <div className="tabular mt-1.5 flex flex-wrap gap-x-3 text-[11px]">
            {data.agents.map((a) => (
              <span key={a.agent} className="inline-flex items-center gap-1">
                <AgentDot id={a.agent} />
                <span className="text-muted">{shortName(agent(a.agent).name)}</span>
                <span>{tokens(a.sum.total)}</span>
              </span>
            ))}
          </div>
        </>
      )}
    </section>
  );
}

const useSeatLabel = () => {
  const { agent } = useShared();
  return (c: QuotaCard) => (c.seat === 'default' ? agent(c.agent).name : `${agent(c.agent).name} · ${c.seat_name}`);
};

function SlimBar({ w, now, accent }: { w: QuotaWindow; now: number; accent: string }) {
  const expired = isExpired(w, now);
  const used = expired ? 0 : Math.min(100, Math.max(0, w.used_percent ?? 0));
  const known = !expired && w.used_percent !== null;
  const reset = expired ? '已重置' : w.resets_at !== null ? `${until(w.resets_at, now)}重置` : null;
  return (
    <div>
      <div className="flex items-baseline gap-1.5">
        <span className="shrink-0 text-[11px] font-medium">{w.label}</span>
        {reset && (
          <span className="tabular min-w-0 truncate text-[10px] text-muted" title={w.resets_at ? `${clock(w.resets_at)} 重置` : undefined}>
            {reset}
          </span>
        )}
        <span className={`tabular ml-auto shrink-0 text-right text-xs ${known ? 'font-semibold' : 'text-muted'}`}>
          {known ? `${w.used_percent!.toFixed(0)}%` : '—'}
        </span>
      </div>
      <div role="progressbar" aria-label={`${w.label}额度已用`} aria-valuenow={Math.round(used)} className="mt-1 h-1 overflow-hidden rounded-full bg-on-surface/8">
        {used > 0 && <div className="h-full min-w-1 rounded-full transition-[width]" style={{ width: `${used}%`, background: barColor(used, accent) }} />}
      </div>
    </div>
  );
}

function ActiveQuota({ card, now }: { card: QuotaCard; now: number }) {
  const { agent } = useShared();
  const label = useSeatLabel();
  const { report } = card;
  const accent = agent(card.agent).color;
  const groups = [...new Set(report.windows.map((w) => w.group))];
  const shown: QuotaWindow[] = [];
  const unusedGroups: string[] = [];
  for (const g of groups) {
    const own = report.windows.filter((w) => w.group === g);
    if (g !== null && own.every((w) => (w.used_percent ?? 0) === 0)) unusedGroups.push(g);
    else shown.push(...own);
  }
  const earliest = Math.min(...report.windows.map((w) => runsOutAt(w, now) ?? Infinity));
  const status = report.error ? (
    <span className="text-[11px] text-warn" title={report.error}>
      查询失败
    </span>
  ) : earliest !== Infinity ? (
    <span className="tabular text-[11px] text-warn" title="按最近的使用速度推算，只作参考">
      预计 {upcoming(earliest, now)} 用完
    </span>
  ) : report.updated_at !== null && now / 1000 - report.updated_at > 30 * 60 ? (
    <span className="text-[11px] text-muted">{ago(report.updated_at, now)}</span>
  ) : null;

  return (
    <button
      type="button"
      onClick={() => void openMainWindow(card.agent)}
      className="block w-full px-3.5 py-2.5 text-left transition hover:bg-on-surface/[0.03]"
    >
      <div className="flex items-center gap-1.5 text-xs">
        <AgentDot id={card.agent} />
        <span className="truncate font-semibold">{label(card)}</span>
        {report.plan && <span className="text-[11px] text-muted">{report.plan}</span>}
        <span className="ml-auto shrink-0">{status}</span>
      </div>
      <div className="mt-2 space-y-2">
        {shown.map((w) => (
          <SlimBar key={w.label} w={w} now={now} accent={accent} />
        ))}
      </div>
      {unusedGroups.length > 0 && <div className="mt-1.5 text-[10px] text-muted">{unusedGroups.join(' · ')} 未用</div>}
    </button>
  );
}

/** 超过 6 小时没更新或已全部重置的 Agent 折叠为单行摘要，把空间留给当前活跃主力 */
function CompactQuota({ card, now }: { card: QuotaCard; now: number }) {
  const label = useSeatLabel();
  const { report } = card;
  const idle = isIdleCard(card, now);
  const top = [...report.windows]
    .filter((w) => !isExpired(w, now) && (w.used_percent ?? 0) > 0)
    .sort((a, b) => (b.used_percent ?? 0) - (a.used_percent ?? 0))[0];
  const summary = idle
    ? '已重置'
    : [top ? `${top.label} ${top.used_percent!.toFixed(0)}%` : '0%', report.updated_at ? ago(report.updated_at, now) : null].filter(Boolean).join(' · ');

  return (
    <button
      type="button"
      onClick={() => void openMainWindow(card.agent)}
      className="flex w-full items-center gap-2 px-3.5 py-2 text-left text-xs transition hover:bg-on-surface/[0.03]"
    >
      <AgentDot id={card.agent} />
      <span className="truncate font-medium text-on-surface/80">{label(card)}</span>
      {report.plan && <span className="text-[11px] text-muted">{report.plan}</span>}
      <span className="tabular ml-auto shrink-0 text-[11px] text-muted">{summary}</span>
      <ChevronRight size={12} className="shrink-0 text-muted/60" />
    </button>
  );
}

function RolesStrip({ roles }: { roles: ModelRoles }) {
  const { agent } = useShared();
  const render = (tag: string, target: ModelRoles['primary']) => {
    const info = agent(target.agent);
    return (
      <span className="inline-flex min-w-0 items-center gap-1">
        <span className="text-[10px] text-muted">{tag}</span>
        <AgentDot id={info.id} />
        <span className="truncate text-[11px] font-medium">{target.model || shortName(info.name)}</span>
      </span>
    );
  };
  return (
    <button
      type="button"
      onClick={() => void openMainWindow({ page: 'workflows' })}
      className="flex w-full items-center gap-2.5 px-3.5 py-2 text-left transition hover:bg-on-surface/[0.03]"
    >
      {render('主', roles.primary)}
      <span className="text-muted/40">·</span>
      {render('次', roles.secondary)}
      <span className="ml-auto inline-flex shrink-0 items-center gap-0.5 text-[11px] text-muted">
        工作流
        <ChevronRight size={12} className="opacity-60" />
      </span>
    </button>
  );
}

export function TrayPopover() {
  const { revision, quotaRevision, scan, startScan } = useShared();
  const card = useFitHeight();
  const opened = useOpened();
  const now = useNow(30_000);
  const today = useQuery(`tray-today:${revision}:${opened}`, () => loadDashboard({ agent: null, seat: null, range: 'today' }));
  const quota = useQuery(`tray-quota:${revision}:${quotaRevision}:${opened}`, loadQuota);
  const roles = useQuery(`tray-roles:${revision}:${opened}`, loadModelRoles);
  const cards = (quota.data ?? []).filter((c) => c.report.windows.length > 0);
  const activeCards = cards.filter((c) => !isIdleCard(c, now) && !isVeryStale(c, now));
  const compactCards = cards.filter((c) => isIdleCard(c, now) || isVeryStale(c, now));
  const error = today.error ?? quota.error;

  return (
    <div ref={card} className="flex max-h-[620px] flex-col overflow-hidden rounded-2xl border border-outline/45 bg-surface/92 dark:bg-surface-low/94">
      <header className="flex items-center gap-2 border-b border-outline/25 px-3.5 py-2">
        <img src={logo} alt="" draggable={false} className="size-5" />
        <h1 className="mr-auto text-[13px] font-semibold tracking-tight">ai-deck</h1>
        <IconButton label="立即刷新" className="!size-6" onClick={startScan} disabled={scan !== null}>
          <RefreshCw size={13} className={scan ? 'animate-spin' : ''} />
        </IconButton>
        <IconButton label="打开主窗口" className="!size-6" onClick={() => void openMainWindow()}>
          <AppWindow size={13} />
        </IconButton>
      </header>
      <div className="min-h-0 divide-y divide-outline/25 overflow-y-auto">
        {error && <p className="selectable px-3.5 py-2 text-xs text-error">{error}</p>}
        <Today data={today.data} />
        {activeCards.map((c) => (
          <ActiveQuota key={`${c.agent}/${c.seat}`} card={c} now={now} />
        ))}
        {compactCards.length > 0 && (
          <div className="divide-y divide-outline/15 bg-surface-mid/40 dark:bg-surface/30">
            {compactCards.map((c) => (
              <CompactQuota key={`${c.agent}/${c.seat}`} card={c} now={now} />
            ))}
          </div>
        )}
        {roles.data && <RolesStrip roles={roles.data} />}
      </div>
      <footer className="flex items-center gap-2 border-t border-outline/25 px-3.5 py-1.5 text-[11px] text-muted">
        <span className="mr-auto">{scan ? '正在统计用量…' : today.data?.last_scan ? `更新于 ${ago(today.data.last_scan, now)}` : '正在首次统计'}</span>
        <button type="button" onClick={() => void openMainWindow({ page: 'settings' })} className="rounded px-1.5 py-0.5 transition hover:bg-on-surface/8 hover:text-on-surface">
          设置
        </button>
        <button type="button" onClick={() => void quit()} className="rounded px-1.5 py-0.5 transition hover:bg-on-surface/8 hover:text-on-surface">
          退出
        </button>
      </footer>
    </div>
  );
}
