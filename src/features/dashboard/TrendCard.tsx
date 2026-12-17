import { AreaChart as AreaIcon, ChartColumn, ChartSpline } from 'lucide-react';
import { useState } from 'react';
import { Area, AreaChart, Bar, BarChart, CartesianGrid, Line, LineChart, ResponsiveContainer, Tooltip, XAxis, YAxis } from 'recharts';

import { Card, CardTitle, Empty, Segmented } from '@/components/ui';
import { count, percent, speed, tokens, usd } from '@/lib/format';

import type { Dashboard } from './api';
import { metricOf, rankBy, type Metric, type ModelStat } from './models';

const TOP = 6;
const REST = 'rest';

const METRICS: { value: Metric; label: string }[] = [
  { value: 'total', label: 'Token' },
  { value: 'cost', label: '费用' },
  { value: 'requests', label: '请求' },
  { value: 'speed', label: '速度' },
];

const show = (metric: Metric, v: number) =>
  metric === 'cost' ? usd(v) : metric === 'requests' ? count(v) : metric === 'speed' ? `${speed(v, true)} token/秒` : tokens(v);

const axis = (metric: Metric, v: number) => (metric === 'speed' ? String(v) : metric === 'cost' ? (v >= 1000 ? `$${(v / 1000).toFixed(1)}K` : `$${v}`) : tokens(v));

interface Serie {
  key: string;
  name: string;
  color: string;
}

type Point = { label: string } & Record<string, string | number | null>;

function series(data: Dashboard, models: ModelStat[], metric: Metric): { series: Serie[]; points: Point[] } {
  const ranked = rankBy(models, metric).filter((m) => metricOf(m, metric) > 0);
  const top = ranked.slice(0, TOP);
  const rest = metric === 'speed' ? [] : ranked.slice(TOP);
  const points = data.series.map((b) => {
    const point: Point = { label: data.granularity === 'day' ? b.key.slice(5).replace('-', '/') : b.key };
    for (const m of top) point[m.key] = metric === 'speed' ? (b.speeds[m.key] ?? null) : (b.models[m.key]?.[metric] ?? 0);
    if (rest.length > 0 && metric !== 'speed') point[REST] = rest.reduce((n, m) => n + (b.models[m.key]?.[metric] ?? 0), 0);
    return point;
  });
  return { series: [...top, ...(rest.length > 0 ? [{ key: REST, name: `其它 ${rest.length} 个`, color: 'var(--m-outline)' }] : [])], points };
}

interface TipProps {
  active?: boolean;
  label?: string | number;
  payload?: readonly { dataKey?: unknown; value?: unknown }[];
}

function ChartTip({ active, label, payload, list, metric }: TipProps & { list: Serie[]; metric: Metric }) {
  if (!active || !payload) return null;
  const rows = payload
    .map((p) => ({ serie: list.find((s) => s.key === p.dataKey), value: Number(p.value ?? 0) }))
    .filter((r) => r.serie && r.value > 0)
    .sort((a, b) => b.value - a.value);
  return (
    <div className="tabular min-w-44 rounded-xl bg-surface-high px-3 py-2 text-[11px] shadow-lg">
      <div className="mb-1 flex justify-between gap-4 font-semibold">
        <span>{label}</span>
        {metric !== 'speed' && <span>{show(metric, rows.reduce((n, r) => n + r.value, 0))}</span>}
      </div>
      {rows.length === 0 && <div className="text-muted">{metric === 'speed' ? '没有可靠计时' : '没有用量'}</div>}
      {rows.map(({ serie, value }) => (
        <div key={serie!.key} className="flex items-center gap-1.5">
          <span aria-hidden className="size-2 shrink-0 rounded-full" style={{ background: serie!.color }} />
          <span className="mr-auto max-w-44 truncate text-muted">{serie!.name}</span>
          <span className="pl-3">{show(metric, value)}</span>
        </div>
      ))}
    </div>
  );
}

const TICK = { fontSize: 11, fill: 'var(--m-on-surface-variant)' };
const MARGIN = { top: 6, right: 6, left: 0, bottom: 0 };

function Chart({ data, models, metric, bars }: { data: Dashboard; models: ModelStat[]; metric: Metric; bars: boolean }) {
  const { series: list, points } = series(data, models, metric);
  if (list.length === 0) return <Empty>{metric === 'speed' ? '这段时间没有可靠的计时' : '这段时间没有用量'}</Empty>;
  const frame = [
    <CartesianGrid key="grid" vertical={false} stroke="var(--m-outline)" strokeOpacity={0.5} strokeDasharray="3 4" />,
    <XAxis key="x" dataKey="label" tickLine={false} axisLine={false} tick={TICK} minTickGap={22} />,
    <YAxis key="y" width={50} tickLine={false} axisLine={false} tick={TICK} tickFormatter={(v: number) => axis(metric, v)} />,
    <Tooltip
      key="tip"
      isAnimationActive={false}
      cursor={bars ? { fill: 'var(--m-surface-high)', opacity: 0.6 } : { stroke: 'var(--m-outline)' }}
      content={(p) => <ChartTip active={p.active} label={p.label} payload={p.payload} list={list} metric={metric} />}
    />,
  ];
  // 速度不能跨模型相加，只能各画各的
  const stack = metric === 'speed' ? undefined : 'all';
  return (
    <ResponsiveContainer width="100%" height="100%">
      {bars ? (
        <BarChart data={points} margin={MARGIN} barCategoryGap="22%">
          {frame}
          {list.map((s, i) => (
            <Bar key={s.key} dataKey={s.key} stackId={stack} fill={s.color} isAnimationActive={false} radius={!stack || i === list.length - 1 ? [4, 4, 0, 0] : 0} maxBarSize={30} />
          ))}
        </BarChart>
      ) : metric === 'speed' ? (
        <LineChart data={points} margin={MARGIN}>
          {frame}
          {list.map((s) => (
            <Line key={s.key} type="monotone" dataKey={s.key} stroke={s.color} strokeWidth={2} dot={{ r: 2, strokeWidth: 0, fill: s.color }} connectNulls isAnimationActive={false} />
          ))}
        </LineChart>
      ) : (
        <AreaChart data={points} margin={MARGIN}>
          {frame}
          {list.map((s) => (
            <Area key={s.key} type="monotone" dataKey={s.key} stackId={stack} stroke={s.color} strokeWidth={1.8} fill={s.color} fillOpacity={0.28} isAnimationActive={false} />
          ))}
        </AreaChart>
      )}
    </ResponsiveContainer>
  );
}

function Ranking({ models, metric }: { models: ModelStat[]; metric: Metric }) {
  const ranked = rankBy(models, metric);
  const base: Metric = metric === 'speed' ? 'total' : metric;
  const whole = models.reduce((n, m) => n + metricOf(m, base), 0);
  if (ranked.length === 0) return <Empty>这段时间没有用量</Empty>;
  return (
    <div className="h-full overflow-y-auto">
      <table className="tabular w-full table-fixed text-right text-[11px]">
        <thead className="sticky top-0 z-10 bg-surface-low text-muted">
          <tr>
            <th scope="col" className="pb-1.5 text-left font-medium">
              模型
            </th>
            {['Token', '请求', '费用', '速度', '命中率', '占比'].map((h) => (
              <th key={h} scope="col" className={`pb-1.5 font-medium ${h === '请求' || h === '速度' ? 'w-[46px]' : h === '费用' ? 'w-[60px]' : 'w-[52px]'}`}>
                {h}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {ranked.map((m) => (
            <tr key={m.key} className="border-t border-outline/30">
              <td className="py-[5px] text-left">
                <span className="flex items-center gap-1.5" title={m.name}>
                  <span aria-hidden className="size-2 shrink-0 rounded-full" style={{ background: m.color }} />
                  <span className="selectable truncate">{m.name}</span>
                </span>
              </td>
              <td className="font-semibold">{tokens(m.sum.total)}</td>
              <td>{count(m.sum.requests)}</td>
              <td title={m.priced ? undefined : '没有公开单价，未计入费用'}>{m.priced ? usd(m.sum.cost) : '—'}</td>
              <td title={m.speed?.tok_per_sec ? `${m.speed.timed_samples} 次计时` : '没有可靠计时'}>{m.speed?.tok_per_sec ? speed(m.speed.tok_per_sec, m.speed.is_lower_bound) : '—'}</td>
              <td>{m.hitRate === null ? '—' : percent(m.hitRate)}</td>
              <td className="text-muted">{whole > 0 ? percent(metricOf(m, base) / whole) : '—'}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

export function TrendCard({ data, models }: { data: Dashboard; models: ModelStat[] }) {
  const [metric, setMetric] = useState<Metric>('total');
  const [shape, setShape] = useState<'area' | 'bar'>('area');
  return (
    <Card>
      <CardTitle
        icon={<ChartSpline size={16} />}
        extra={
          <>
            <Segmented label="指标" value={metric} onChange={setMetric} options={METRICS} />
            <Segmented
              label="图表样式"
              value={shape}
              onChange={setShape}
              options={[
                { value: 'area', label: <AreaIcon size={14} aria-label="折线图" />, hint: '折线图' },
                { value: 'bar', label: <ChartColumn size={14} aria-label="柱状图" />, hint: '柱状图' },
              ]}
            />
          </>
        }
      >
        趋势
      </CardTitle>
      <div className="grid grid-cols-1 gap-5 lg:grid-cols-2">
        <div className="h-64">
          <Chart data={data} models={models} metric={metric} bars={shape === 'bar'} />
        </div>
        <div className="h-64">
          <Ranking models={models} metric={metric} />
        </div>
      </div>
    </Card>
  );
}
