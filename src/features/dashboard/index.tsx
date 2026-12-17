import { CircleDollarSign, Coins, Database, MessagesSquare, RefreshCw, Zap } from 'lucide-react';
import { useMemo, type ReactNode } from 'react';

import { AgentTabs } from '@/components/AgentTabs';
import { Card, IconButton, Notice, Page, Segmented, Tip } from '@/components/ui';
import { loadQuota } from '@/features/quota/api';
import { useShared } from '@/lib/context';
import { ago, count, percent, speed, tokens, usd } from '@/lib/format';
import { useQuery } from '@/lib/ipc';
import { ALL, useViewState } from '@/lib/navigation';

import { loadDashboard, type Dashboard, type Preset, type Range } from './api';
import { HeatmapCard } from './HeatmapCard';
import { modelStats } from './models';
import { ModelTable } from './ModelTable';
import { QuotaCards } from './QuotaCards';
import { RangePicker } from './RangePicker';
import { SPEED_HINT, SpeedCard } from './SpeedCard';
import { TrendCard } from './TrendCard';

function Stat({ icon, label, tip, tipAlign, value, unit, detail, bar }: { icon: ReactNode; label: string; tip?: ReactNode; tipAlign?: 'right'; value: string; unit?: string; detail: ReactNode; bar?: number }) {
  return (
    <Card className="flex flex-col">
      <div className="flex items-center gap-1.5 text-xs text-muted">
        <span className="text-primary">{icon}</span>
        {label}
        {tip && <Tip align={tipAlign}>{tip}</Tip>}
      </div>
      <div className="tabular mt-1.5 text-[22px] font-semibold leading-tight tracking-tight">
        {value}
        {unit && <span className="ml-1 text-xs font-normal tracking-normal text-muted">{unit}</span>}
      </div>
      {bar !== undefined && (
        <div className="mt-1.5 h-1 overflow-hidden rounded-full bg-surface-high">
          <div className="h-full rounded-full bg-ok" style={{ width: `${bar * 100}%` }} />
        </div>
      )}
      <div className="tabular mt-auto pt-1 text-[11px] text-muted">{detail}</div>
    </Card>
  );
}

function Stats({ data }: { data: Dashboard }) {
  const { totals: t, speed: s } = data;
  const written = t.cache_write_short + t.cache_write_long;
  const timed = s.tok_per_sec !== null;
  return (
    <div className="grid grid-cols-2 gap-3 md:grid-cols-3 lg:grid-cols-[1.4fr_1fr_1fr_1fr_1fr]">
      <Stat
        icon={<Coins size={14} />}
        label="Token"
        value={tokens(t.total)}
        detail={
          <span className="flex flex-wrap gap-x-2.5">
            <span>输入 {tokens(t.input)}</span>
            <span>输出 {tokens(t.output)}</span>
            <span>缓存 {tokens(t.cache_read + written)}</span>
          </span>
        }
      />
      <Stat
        icon={<MessagesSquare size={14} />}
        label="请求"
        value={count(t.requests)}
        detail={`${count(data.sessions)} 个会话`}
        tip={t.subagent_output > 0 ? `子 Agent 占全部输出的 ${percent(t.subagent_output / Math.max(1, t.output))}` : undefined}
      />
      <Stat
        icon={<CircleDollarSign size={14} />}
        label="估算费用"
        value={usd(t.cost)}
        detail="按公开 API 单价估算"
        tip={`不是实际账单。${t.unpriced > 0 ? `另有 ${tokens(t.unpriced)} Token 的模型没有公开单价，未计入。` : ''}`}
      />
      <Stat
        icon={<Database size={14} />}
        label="缓存命中率"
        value={data.hit_rate === null ? '—' : percent(data.hit_rate)}
        bar={data.hit_rate ?? 0}
        detail={`命中 ${tokens(t.cache_read)} · 写入 ${tokens(written)}`}
      />
      <Stat
        icon={<Zap size={14} />}
        label="输出速度"
        value={timed ? speed(s.tok_per_sec!, s.is_lower_bound) : '—'}
        unit={timed ? 'token/秒' : undefined}
        detail={timed ? `${count(s.timed_samples)} 次计时` : '没有可靠计时'}
        tip={SPEED_HINT}
        tipAlign="right"
      />
    </div>
  );
}

function ScanBar() {
  const { scan } = useShared();
  if (!scan) return null;
  const ratio = scan.bytes_total > 0 ? scan.bytes_done / scan.bytes_total : 0;
  return (
    <div role="status" className="flex items-center gap-3 rounded-2xl bg-surface-low px-4 py-2 text-xs text-muted">
      <span className="tabular shrink-0">
        {scan.total > 0 ? `正在统计用量 ${scan.done}/${scan.total}` : '正在统计用量…'}
      </span>
      <span className="h-1.5 flex-1 overflow-hidden rounded-full bg-surface-high">
        <span className="block h-full rounded-full bg-primary transition-[width]" style={{ width: `${ratio * 100}%` }} />
      </span>
    </div>
  );
}

export function DashboardPage() {
  const { agent: agentOf, revision, scan, startScan } = useShared();
  const [range, setRange] = useViewState<Range>('dashboard.range', '7d');
  const [preset, setPreset] = useViewState<Preset>('dashboard.preset', '7d');
  const [target, setTarget] = useViewState('dashboard.target', ALL);
  const pick = (next: Range) => {
    if (typeof next === 'string') setPreset(next);
    setRange(next);
  };
  const day = typeof range === 'object' && range.custom.from === range.custom.to ? range.custom.from : null;
  const [agent, seat] = target === ALL ? [null, null] : (target.split('/') as [string, string?]);
  const { data, error } = useQuery(`dash:${revision}:${JSON.stringify(range)}:${target}`, () => loadDashboard({ agent, seat: seat ?? null, range }));
  const models = useMemo(() => (data ? modelStats(data, agentOf) : []), [data, agentOf]);
  const seats = useQuery(`dash-seats:${revision}`, loadQuota).data?.filter((c) => c.agent === agent) ?? [];
  return (
    <Page
      title="仪表盘"
      subtitle={data?.last_scan ? `更新于 ${ago(data.last_scan)}` : '正在首次统计'}
      actions={
        <>
          <AgentTabs value={agent ?? ALL} onChange={setTarget} />
          <RangePicker value={range} onChange={pick} />
          <IconButton label="立即刷新" onClick={startScan} disabled={scan !== null}>
            <RefreshCw size={15} className={scan ? 'animate-spin' : ''} />
          </IconButton>
        </>
      }
    >
      <div className="space-y-3">
        <ScanBar />
        {error && <Notice tone="error">{error}</Notice>}
        {data && <Stats data={data} />}
        <QuotaCards />
        {agent && seats.length > 1 && (
          <Segmented
            label="账号"
            value={target}
            onChange={setTarget}
            options={[{ value: agent, label: '全部账号' }, ...seats.map((s) => ({ value: `${s.agent}/${s.seat}`, label: s.seat_name }))]}
          />
        )}
        {data && (
          <>
            <TrendCard data={data} models={models} />
            <SpeedCard models={models} />
            {models.length > 0 && <ModelTable data={data} models={models} />}
          </>
        )}
        <HeatmapCard agent={agent} selected={day} onSelect={(next) => pick(next === day ? preset : { custom: { from: next, to: next } })} />
      </div>
    </Page>
  );
}
