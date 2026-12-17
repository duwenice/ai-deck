import { CalendarDays } from 'lucide-react';
import { useRef, useState } from 'react';

import { Card, CardTitle, Segmented } from '@/components/ui';
import { useShared } from '@/lib/context';
import { count, tokens, usd } from '@/lib/format';
import { useQuery } from '@/lib/ipc';

import { loadHeatmap, type HeatDay } from './api';

type Metric = 'tokens' | 'requests' | 'cost';

const CELL = 12;
const STEP = 15;
const LEFT = 22;
const TOP = 16;
const WEEKDAYS = ['一', '二', '三', '四', '五', '六', '日'];
const LEVELS = ['var(--m-surface-high)', ...[28, 50, 74, 100].map((n) => `color-mix(in srgb, var(--m-heat) ${n}%, var(--m-surface-high))`)];

/** 用量差距常有几十倍，按有用量的日子四等分，才不会只剩一两格有颜色 */
function leveler(values: number[]) {
  const sorted = values.filter((v) => v > 0).sort((a, b) => a - b);
  const cuts = [0.25, 0.5, 0.75].map((q) => sorted[Math.floor(q * sorted.length)] ?? 0);
  return (v: number) => (v <= 0 ? 0 : 1 + cuts.filter((c) => v >= c).length);
}

/** 每月第一个周一所在的列标月份；离前一个标签太近就不标 */
function months(days: HeatDay[]) {
  const labels: { week: number; text: string }[] = [];
  for (let i = 0; i < days.length; i += 7) {
    const month = days[i]!.day.slice(5, 7);
    const changed = i === 0 || days[i - 7]!.day.slice(5, 7) !== month;
    const last = labels.at(-1);
    if (!changed) continue;
    if (last && i / 7 - last.week < 3) labels.pop();
    labels.push({ week: i / 7, text: `${Number(month)}月` });
  }
  return labels;
}

/** 点一格看那一天，再点一次回到原来的时间范围 */
export function HeatmapCard({ agent, selected, onSelect }: { agent: string | null; selected: string | null; onSelect: (day: string) => void }) {
  const { revision } = useShared();
  const { data } = useQuery(`heat:${revision}:${agent}`, () => loadHeatmap(agent));
  const [metric, setMetric] = useState<Metric>('tokens');
  const [hover, setHover] = useState<{ day: HeatDay; x: number; y: number } | null>(null);
  const box = useRef<HTMLDivElement>(null);
  if (!data) return null;
  const level = leveler(data.map((d) => d[metric]));
  const active = data.filter((d) => d.requests > 0).length;
  const weeks = Math.ceil(data.length / 7);
  const point = (day: HeatDay, el: Element) => {
    const [cell, frame] = [el.getBoundingClientRect(), box.current!.getBoundingClientRect()];
    const x = cell.left - frame.left + cell.width / 2;
    setHover({ day, x: Math.min(Math.max(x, 84), frame.width - 84), y: cell.top - frame.top });
  };
  return (
    <Card>
      <CardTitle
        icon={<CalendarDays size={16} />}
        extra={
          <Segmented
            label="热力图指标"
            value={metric}
            onChange={setMetric}
            options={[
              { value: 'tokens', label: 'Token' },
              { value: 'requests', label: '请求' },
              { value: 'cost', label: '费用' },
            ]}
          />
        }
      >
        用量热力图 <span className="ml-1 text-[11px] font-normal text-muted">最近 53 周，{active} 天有用量，点一格看当天</span>
      </CardTitle>
      <div ref={box} className="relative" onMouseLeave={() => setHover(null)}>
        <svg viewBox={`0 0 ${LEFT + weeks * STEP} ${TOP + 7 * STEP}`} className="block w-full" role="img" aria-label={`最近 53 周每日用量热力图，${active} 天有用量`}>
          {months(data).map((m) => (
            <text key={m.week} x={LEFT + m.week * STEP} y={9} fontSize={9} fill="var(--m-on-surface-variant)">
              {m.text}
            </text>
          ))}
          {WEEKDAYS.map((w, i) =>
            i % 2 === 0 ? (
              <text key={w} x={0} y={TOP + i * STEP + 9.5} fontSize={9} fill="var(--m-on-surface-variant)">
                {w}
              </text>
            ) : null,
          )}
          {data.map((d, i) => (
            <rect
              key={d.day}
              x={LEFT + Math.floor(i / 7) * STEP}
              y={TOP + (i % 7) * STEP}
              width={CELL}
              height={CELL}
              rx={3}
              fill={LEVELS[level(d[metric])]}
              stroke={selected === d.day ? 'var(--m-primary)' : hover?.day.day === d.day ? 'var(--m-on-surface)' : 'none'}
              strokeWidth={selected === d.day ? 2 : 1}
              className="cursor-pointer"
              onClick={() => onSelect(d.day)}
              onMouseEnter={(e) => point(d, e.currentTarget)}
            />
          ))}
        </svg>
        {hover && (
          <div
            className="tabular pointer-events-none absolute z-20 w-40 -translate-x-1/2 -translate-y-full rounded-xl bg-on-surface px-3 py-2 text-[11px] text-surface shadow-lg"
            style={{ left: hover.x, top: hover.y - 6 }}
          >
            <div className="font-semibold">{hover.day.day}</div>
            {hover.day.requests === 0 ? (
              <div>没有用量</div>
            ) : (
              [
                ['Token', tokens(hover.day.tokens)],
                ['请求', count(hover.day.requests)],
                ['估算费用', usd(hover.day.cost)],
              ].map(([k, v]) => (
                <div key={k} className="flex justify-between">
                  <span className="opacity-70">{k}</span>
                  {v}
                </div>
              ))
            )}
          </div>
        )}
        <div className="mt-1 flex items-center justify-end gap-1 text-[11px] text-muted">
          少
          {LEVELS.map((c) => (
            <span key={c} aria-hidden className="size-2.5 rounded-[3px]" style={{ background: c }} />
          ))}
          多
        </div>
      </div>
    </Card>
  );
}
