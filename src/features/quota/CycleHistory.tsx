import { ChartColumn } from 'lucide-react';
import { Bar, BarChart, CartesianGrid, Cell, ResponsiveContainer, Tooltip, XAxis, YAxis } from 'recharts';

import { Card, CardTitle, Chip, Empty, Segmented } from '@/components/ui';
import { stamp, tokens, usd } from '@/lib/format';

import type { Cycle } from './api';
import { changeText, KIND_LABEL, mainShare, MAYBE_CHANGED, modelName, spanOf, TAGS, tokenChange, UNIT_LABEL, weekText, type Kind, type Unit } from './cycles';

/** 5 小时的周期很多，图上只画最近的，表里全有 */
const CHART_MAX = 40;

function Tags({ cycle }: { cycle: Cycle }) {
  return (
    <span className="flex flex-wrap gap-1">
      {cycle.current && <Chip tone="ok">进行中</Chip>}
      {cycle.tags.map((t) => (
        <Chip key={t} tone={TAGS[t].tone} title={TAGS[t].hint}>
          {TAGS[t].label}
        </Chip>
      ))}
      {cycle.maybe_changed && (
        <Chip tone="primary" title={MAYBE_CHANGED}>
          限额可能调整过
        </Chip>
      )}
    </span>
  );
}

interface TipProps {
  active?: boolean;
  payload?: readonly { payload?: unknown }[];
}

function CycleTip({ active, payload, kind }: TipProps & { kind: Kind }) {
  const c = payload?.[0]?.payload as Cycle | undefined;
  if (!active || !c) return null;
  const rows: [string, string][] = [
    ['推算 Token 限额', c.limit_tokens === null ? '用量不够，不推算' : `≈ ${tokens(c.limit_tokens)} Token`],
    ['折算 API 费用', c.limit_usd === null ? '—' : `≈ ${usd(c.limit_usd)}`],
    ['最多用到', `${c.used.toFixed(0)}%`],
    ['本机已用', `${tokens(c.tokens)} Token · ${usd(c.cost)}`],
    ...(kind === 'weekly' ? [['1 周 ≈ 5 小时窗口', weekText(c)] as [string, string]] : []),
    ['主要模型', `${modelName(c.models[0]?.model)} ${mainShare(c)}`],
  ];
  return (
    <div className="tabular w-64 space-y-0.5 rounded-xl bg-surface-high px-3 py-2 text-[11px] shadow-lg">
      <div className="mb-1 font-semibold">{spanOf(c)}</div>
      {rows.map(([k, v]) => (
        <div key={k} className="flex gap-3">
          <span className="shrink-0 text-muted">{k}</span>
          <span className="ml-auto truncate">{v}</span>
        </div>
      ))}
      <div className="pt-1">
        <Tags cycle={c} />
      </div>
    </div>
  );
}

const TICK = { fontSize: 11, fill: 'var(--m-on-surface-variant)' };

function Chart({ cycles, kind, unit, selected, onSelect, accent }: { cycles: Cycle[]; kind: Kind; unit: Unit; selected: number | undefined; onSelect: (start: number) => void; accent: string }) {
  const shown = cycles.slice(-CHART_MAX);
  const dataKey = unit === 'tokens' ? 'limit_tokens' : 'limit_usd';
  if (!shown.some((c) => c[dataKey] !== null)) return <Empty>用量都还不够，暂时画不出趋势</Empty>;
  return (
    <ResponsiveContainer width="100%" height="100%">
      <BarChart
        data={shown}
        margin={{ top: 6, right: 6, left: 0, bottom: 0 }}
        onClick={(state) => {
          const c = shown[Number(state.activeTooltipIndex ?? -1)];
          if (c) onSelect(c.start);
        }}
      >
        <CartesianGrid vertical={false} stroke="var(--m-outline)" strokeOpacity={0.5} strokeDasharray="3 4" />
        <XAxis dataKey="start" tickLine={false} axisLine={false} tick={TICK} minTickGap={22} tickFormatter={(v: number) => stamp(v).slice(0, 5)} />
        <YAxis
          width={54}
          tickLine={false}
          axisLine={false}
          tick={TICK}
          tickFormatter={(v: number) => (unit === 'tokens' ? tokens(v) : v >= 1000 ? `$${(v / 1000).toFixed(1)}K` : `$${v}`)}
        />
        <Tooltip isAnimationActive={false} cursor={{ fill: 'var(--m-surface-high)', opacity: 0.6 }} content={<CycleTip kind={kind} />} />
        <Bar dataKey={dataKey} maxBarSize={34} radius={[5, 5, 0, 0]} isAnimationActive={false} className="cursor-pointer">
          {shown.map((c) => (
            <Cell key={c.start} fill={accent} fillOpacity={c.start === selected ? 1 : c.tags.includes('small_sample') ? 0.25 : 0.5} />
          ))}
        </Bar>
      </BarChart>
    </ResponsiveContainer>
  );
}

function Table({ cycles, kind, unit, selected, onSelect }: { cycles: Cycle[]; kind: Kind; unit: Unit; selected: number | undefined; onSelect: (start: number) => void }) {
  const weekly = kind === 'weekly';
  const byToken = unit === 'tokens';
  const head = ['最多用到', byToken ? '本机已用 Token' : '本机消耗', byToken ? '推算总 Token' : '推算限额', '较上次', ...(weekly ? ['1 周 ≈'] : [])];
  return (
    <div className="max-h-72 overflow-auto pr-2">
      <table className="tabular w-full text-right text-xs">
        <thead className="sticky top-0 z-10 bg-surface-low text-[11px] text-muted">
          <tr>
            <th scope="col" className="pb-1.5 pl-2 text-left font-medium">
              周期
            </th>
            {head.map((h) => (
              <th key={h} scope="col" className="whitespace-nowrap pb-1.5 pl-3 font-medium" title={h === '1 周 ≈' ? '相当于几个用满的 5 小时窗口' : undefined}>
                {h}
              </th>
            ))}
            <th scope="col" className="pb-1.5 pl-5 text-left font-medium">
              主要模型
            </th>
            <th scope="col" className="pb-1.5 pl-3 text-left font-medium">
              说明
            </th>
          </tr>
        </thead>
        <tbody>
          {cycles
            .map((c, idx) => ({ c, idx }))
            .reverse()
            .map(({ c, idx }) => {
              const limit = byToken ? (c.limit_tokens === null ? null : tokens(c.limit_tokens)) : c.limit_usd === null ? null : usd(c.limit_usd);
              const altLimit = byToken ? (c.limit_usd === null ? undefined : `折算约 ${usd(c.limit_usd)}`) : c.limit_tokens === null ? undefined : `约 ${tokens(c.limit_tokens)} Token`;
              const diff = byToken ? tokenChange(cycles, idx) : c.change;
              return (
                <tr
                  key={c.start}
                  aria-selected={c.start === selected}
                  onClick={() => onSelect(c.start)}
                  className={`cursor-pointer border-t border-outline/30 transition ${c.start === selected ? 'bg-primary-container/60' : 'hover:bg-surface-high/70'}`}
                >
                  <td className="whitespace-nowrap py-1.5 pl-2 text-left">
                    <button type="button" aria-label={`看 ${spanOf(c)} 用在哪`} className="rounded">
                      {spanOf(c)}
                    </button>
                  </td>
                  <td className="pl-3">{c.used.toFixed(0)}%</td>
                  <td className="whitespace-nowrap pl-3" title={byToken ? `折算约 ${usd(c.cost)}` : `${tokens(c.tokens)} Token`}>
                    {byToken ? tokens(c.tokens) : usd(c.cost)}
                  </td>
                  <td className="whitespace-nowrap pl-3 font-semibold" title={altLimit}>
                    {limit === null ? <span className="font-normal text-muted">—</span> : limit}
                  </td>
                  <td className="pl-3 text-muted">{changeText(diff)}</td>
                  {weekly && <td className="whitespace-nowrap pl-3">{weekText(c)}</td>}
                  <td className="max-w-36 truncate py-1.5 pl-5 text-left" title={c.models.map((m) => modelName(m.model)).join('、')}>
                    {modelName(c.models[0]?.model)}
                  </td>
                  <td className="py-1 pl-3 pr-2 text-left">
                    <Tags cycle={c} />
                  </td>
                </tr>
              );
            })}
        </tbody>
      </table>
    </div>
  );
}

export function CycleHistory({
  cycles,
  kinds,
  kind,
  onKind,
  unit,
  onUnit,
  selected,
  onSelect,
  accent,
}: {
  cycles: Cycle[];
  kinds: Kind[];
  kind: Kind;
  onKind: (kind: Kind) => void;
  unit: Unit;
  onUnit: (unit: Unit) => void;
  selected: number | undefined;
  onSelect: (start: number) => void;
  accent: string;
}) {
  return (
    <Card>
      <CardTitle
        icon={<ChartColumn size={16} />}
        extra={
          <>
            <Segmented
              label="统计口径"
              value={unit}
              onChange={onUnit}
              options={(['tokens', 'cost'] as Unit[]).map((u) => ({ value: u, label: UNIT_LABEL[u] }))}
            />
            {kinds.length > 1 && <Segmented label="限额类型" value={kind} onChange={onKind} options={kinds.map((k) => ({ value: k, label: KIND_LABEL[k] }))} />}
          </>
        }
      >
        历史周期 <span className="ml-1 text-[11px] font-normal text-muted">按官方重置时间分，点一个看用在哪</span>
      </CardTitle>
      {cycles.length === 0 ? (
        <Empty>还没有记录，用起来之后会自动积累</Empty>
      ) : (
        <div className="space-y-3">
          {cycles.length > 1 && (
            <div className="h-44">
              <Chart cycles={cycles} kind={kind} unit={unit} selected={selected} onSelect={onSelect} accent={accent} />
            </div>
          )}
          <Table cycles={cycles} kind={kind} unit={unit} selected={selected} onSelect={onSelect} />
        </div>
      )}
    </Card>
  );
}
