import { CalendarDays, Clock3, Scale } from 'lucide-react';
import type { ReactNode } from 'react';

import { Card, CardTitle, Chip, Tip } from '@/components/ui';
import { stamp, tokens, upcoming, usd } from '@/lib/format';

import type { Cycle, GroupHistory, QuotaWindow } from './api';
import type { Unit } from './cycles';
import { isExpired, WindowBar } from './WindowBar';

function Fact({ label, children }: { label: ReactNode; children: ReactNode }) {
  return (
    <div className="flex items-baseline gap-3 border-t border-outline/30 py-1.5 text-xs">
      <dt className="flex shrink-0 items-center gap-1 text-muted">{label}</dt>
      <dd className="tabular ml-auto text-right">{children}</dd>
    </div>
  );
}

function Outlook({ w, now }: { w: QuotaWindow; now: number }) {
  if ((w.used_percent ?? 0) >= 100) return <span className="font-semibold text-error">已用完</span>;
  if (w.forecast?.kind === 'runs_out') return <span className="font-semibold text-warn">{upcoming(w.forecast.at, now)}</span>;
  return <span className="text-muted">{w.forecast ? '按当前节奏不会用完' : '用得还少，暂不预估'}</span>;
}

/** 还没推算出来时，给上一个推算过的周期作参考 */
function Limit({ cycle, previous, unit }: { cycle: Cycle | undefined; previous: Cycle | undefined; unit: Unit }) {
  if (cycle?.limit_tokens != null) {
    if (unit === 'tokens') {
      return (
        <>
          <span className="font-semibold">≈ {tokens(cycle.limit_tokens)} Token</span>
          {cycle.limit_usd !== null && <span className="ml-1.5 text-muted">约 {usd(cycle.limit_usd)}</span>}
        </>
      );
    }
    return (
      <>
        {cycle.limit_usd !== null && <span className="font-semibold">≈ {usd(cycle.limit_usd)}</span>}
        <span className="ml-1.5 text-muted">{tokens(cycle.limit_tokens)} Token</span>
      </>
    );
  }
  const prevVal = unit === 'tokens' ? previous?.limit_tokens : previous?.limit_usd;
  if (prevVal == null) return <span className="text-muted">用量不够，暂不推算</span>;
  return (
    <span className="text-muted" title={`${stamp(previous!.start)} 开始的周期`}>
      上次推算 ≈ {unit === 'tokens' ? `${tokens(prevVal)} Token` : usd(prevVal)}
    </span>
  );
}

function WindowCard({ icon, title, w, cycles, unit, accent, now }: { icon: ReactNode; title: string; w: QuotaWindow | undefined; cycles: Cycle[]; unit: Unit; accent: string; now: number }) {
  const cycle = cycles.find((c) => c.current && c.resets_at * 1000 > now);
  const previous = cycles.findLast((c) => c !== cycle && (unit === 'tokens' ? c.limit_tokens !== null : c.limit_usd !== null));
  const active = w !== undefined && !isExpired(w, now);
  return (
    <Card>
      <CardTitle icon={icon}>{title}</CardTitle>
      {w ? <WindowBar w={{ ...w, label: '已用' }} now={now} accent={accent} forecast={false} /> : <p className="text-xs text-muted">还没有读到额度</p>}
      <dl className="mt-3">
        <Fact
          label={
            <>
              推算总额度 <Tip align="left">按「本机已用 Token ÷ 官方已用百分比」反推，用到 5% 以上才推算，不是官方公布的数字。</Tip>
            </>
          }
        >
          <Limit cycle={cycle} previous={previous} unit={unit} />
        </Fact>
        <Fact label="预计用完">{active ? <Outlook w={w} now={now} /> : <span className="text-muted">—</span>}</Fact>
        <Fact label="本机已用">
          {cycle ? (
            unit === 'tokens' ? (
              <>
                {tokens(cycle.tokens)} Token
                <span className="ml-1.5 text-muted">约 {usd(cycle.cost)}</span>
              </>
            ) : (
              <>
                {usd(cycle.cost)}
                <span className="ml-1.5 text-muted">{tokens(cycle.tokens)} Token</span>
              </>
            )
          ) : (
            <span className="text-muted">—</span>
          )}
        </Fact>
      </dl>
    </Card>
  );
}

function Ratio({ weekly }: { weekly: Cycle[] }) {
  const known = weekly.filter((c) => c.week_ratio);
  const latest = known.at(-1);
  const ratio = latest?.week_ratio;
  return (
    <Card className="flex flex-col md:col-span-2 lg:col-span-1">
      <CardTitle
        icon={<Scale size={16} />}
        extra={<Tip align="right">一周的额度大约相当于几个用满的 5 小时窗口。只用官方百分比计算，不受模型换用或单价影响，比例变了就说明官方调整过额度配比。</Tip>}
      >
        1 周 ≈ 几个 5 小时
      </CardTitle>
      {latest && ratio ? (
        <div className="flex flex-1 flex-col gap-3 md:flex-row md:items-end md:justify-between lg:flex-col lg:items-stretch">
          <div>
            <div className="tabular text-[22px] font-semibold leading-tight tracking-tight">
              1 周 ≈ {ratio.windows.toFixed(1)}
              <span className="ml-1 text-xs font-normal tracking-normal text-muted">个 5 小时窗口</span>
            </div>
            <p className="tabular mt-1 text-[11px] text-muted">
              {latest.current ? '本周' : `${stamp(latest.start).slice(0, 5)} 那一周`}：周额度用了 {latest.used.toFixed(0)}%，各 5 小时窗口合计 {ratio.short_used.toFixed(0)}%
            </p>
          </div>
          {known.length > 1 && (
            <div className="flex flex-wrap gap-1">
              {known.slice(-5, -1).map((c) => (
                <Chip key={c.start} title={`${stamp(c.start)} 开始的那一周`}>
                  <span className="tabular">
                    {stamp(c.start).slice(0, 5)} · {c.week_ratio!.windows.toFixed(1)}
                  </span>
                </Chip>
              ))}
            </div>
          )}
        </div>
      ) : (
        <p className="text-xs text-muted">等这周多用几次后（周额度达 15% 且累计 5 小时额度达 30%），这里会自动算出 1 周大约相当于几个 5 小时窗口。</p>
      )}
    </Card>
  );
}

export function CurrentCycle({ windows, history, unit, accent, now }: { windows: QuotaWindow[]; history: GroupHistory | undefined; unit: Unit; accent: string; now: number }) {
  const of = (kind: string) => windows.find((w) => w.kind === kind);
  const short = of('5h') !== undefined || (history?.five_hour.length ?? 0) > 0;
  return (
    <div className={`grid grid-cols-1 gap-3 md:grid-cols-2 ${short ? 'lg:grid-cols-3' : ''}`}>
      {short && <WindowCard icon={<Clock3 size={16} />} title="5 小时窗口" w={of('5h')} cycles={history?.five_hour ?? []} unit={unit} accent={accent} now={now} />}
      <WindowCard icon={<CalendarDays size={16} />} title="7 天窗口" w={of('weekly')} cycles={history?.weekly ?? []} unit={unit} accent={accent} now={now} />
      {short && <Ratio weekly={history?.weekly ?? []} />}
    </div>
  );
}
