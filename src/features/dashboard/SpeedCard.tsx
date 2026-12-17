import { Gauge } from 'lucide-react';

import { Card, CardTitle, Empty, Tip } from '@/components/ui';
import { count, speed } from '@/lib/format';

import { rankBy, type ModelStat } from './models';

export const SPEED_HINT = '按本机日志里的时间推算，包含等待首字的时间，所以实际速度只会更快（≥）。只统计输出超过 1000 Token、且没有同时调用多个工具的回复。';

export function SpeedCard({ models }: { models: ModelStat[] }) {
  const ranked = rankBy(models, 'speed');
  const timed = ranked.filter((m) => m.speed?.tok_per_sec);
  const untimed = ranked.length - timed.length;
  const max = timed[0]?.speed?.tok_per_sec ?? 1;
  return (
    <Card>
      <CardTitle
        icon={<Gauge size={16} />}
        extra={untimed > 0 && timed.length > 0 && <span className="text-[11px] text-muted">另有 {untimed} 个模型没有可靠计时</span>}
      >
        <span className="inline-flex items-center gap-1">
          模型速度 <Tip align="left">{SPEED_HINT}</Tip>
        </span>
      </CardTitle>
      {timed.length === 0 && <Empty>这段时间没有可靠的计时</Empty>}
      <ol className="tabular grid grid-cols-1 gap-x-8 gap-y-2.5 md:grid-cols-2">
        {timed.map((m) => (
          <li key={m.key} className="text-xs">
            <div className="flex items-baseline gap-2">
              <span aria-hidden className="size-2 shrink-0 rounded-full" style={{ background: m.color }} />
              <span className="selectable truncate" title={m.name}>
                {m.name}
              </span>
              <span className="ml-auto shrink-0 text-[11px] text-muted">
                {count(m.speed!.timed_samples)} 次计时 · 平均 {m.speed!.avg_duration_sec!.toFixed(0)} 秒
              </span>
              <span className="w-24 shrink-0 text-right">
                <span className="font-semibold">{speed(m.speed!.tok_per_sec!, m.speed!.is_lower_bound)}</span>
                <span className="text-[11px] text-muted"> token/秒</span>
              </span>
            </div>
            <div className="mt-1 h-1 overflow-hidden rounded-full bg-surface-high">
              <div className="h-full rounded-full" style={{ width: `${(m.speed!.tok_per_sec! / max) * 100}%`, background: m.color }} />
            </div>
          </li>
        ))}
      </ol>
    </Card>
  );
}
