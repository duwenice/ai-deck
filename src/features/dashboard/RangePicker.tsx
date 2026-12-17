import { CalendarRange } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';

import { Button, Input, Segmented } from '@/components/ui';
import { isoDay } from '@/lib/format';

import type { DaySpan, Preset, Range } from './api';

const PRESETS: { value: Preset; label: string }[] = [
  { value: 'today', label: '今日' },
  { value: '7d', label: '7 天' },
  { value: '30d', label: '30 天' },
  { value: 'all', label: '全部' },
];

const short = (day: string) => day.slice(5).replace('-', '/');

export const spanText = ({ from, to }: DaySpan) => (from === to ? short(from) : `${short(from)}–${short(to)}`);

/** 一周从周一开始，和热力图一致 */
function shortcuts(): { label: string; span: DaySpan }[] {
  const now = new Date();
  const day = (offset: number) => isoDay(new Date(now.getFullYear(), now.getMonth(), now.getDate() + offset));
  const monday = -((now.getDay() + 6) % 7);
  return [
    { label: '昨天', span: { from: day(-1), to: day(-1) } },
    { label: '本周', span: { from: day(monday), to: day(0) } },
    { label: '上周', span: { from: day(monday - 7), to: day(monday - 1) } },
    { label: '本月', span: { from: day(1 - now.getDate()), to: day(0) } },
  ];
}

function Panel({ initial, onApply }: { initial: DaySpan; onApply: (span: DaySpan) => void }) {
  const [span, setSpan] = useState(initial);
  const today = isoDay(new Date());
  const valid = span.from !== '' && span.to !== '' && span.from <= span.to;
  return (
    <div role="dialog" aria-label="自定义时间范围" className="absolute right-0 top-full z-40 mt-2 w-72 rounded-2xl border border-outline/50 bg-surface p-3 shadow-xl">
      <div className="grid grid-cols-4 gap-1">
        {shortcuts().map((s) => (
          <button
            key={s.label}
            type="button"
            onClick={() => onApply(s.span)}
            className="h-7 rounded-lg bg-surface-mid text-xs transition hover:bg-secondary-container hover:text-on-secondary-container"
          >
            {s.label}
          </button>
        ))}
      </div>
      <form
        className="mt-3 space-y-2"
        onSubmit={(e) => {
          e.preventDefault();
          if (valid) onApply(span);
        }}
      >
        {(['from', 'to'] as const).map((end) => (
          <label key={end} className="flex items-center gap-3 text-xs text-muted">
            <span className="shrink-0">{end === 'from' ? '开始' : '结束'}</span>
            <Input type="date" required max={today} value={span[end]} onChange={(e) => setSpan({ ...span, [end]: e.target.value })} className="tabular !h-8" />
          </label>
        ))}
        <div className="flex items-center pt-1">
          <span className="text-[11px] text-warn">{!valid && span.from > span.to && span.to !== '' && '开始日期不能晚于结束日期'}</span>
          <Button type="submit" variant="filled" className="ml-auto !h-7" disabled={!valid}>
            应用
          </Button>
        </div>
      </form>
    </div>
  );
}

export function RangePicker({ value, onChange }: { value: Range; onChange: (range: Range) => void }) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const custom = typeof value === 'object' ? value.custom : null;
  useEffect(() => {
    if (!open) return;
    const onDown = (e: PointerEvent) => !root.current?.contains(e.target as Node) && setOpen(false);
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && setOpen(false);
    window.addEventListener('pointerdown', onDown);
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('pointerdown', onDown);
      window.removeEventListener('keydown', onKey);
    };
  }, [open]);
  return (
    <div ref={root} className="relative flex items-center gap-1">
      <Segmented label="时间范围" value={typeof value === 'string' ? value : null} onChange={onChange} options={PRESETS} />
      <button
        type="button"
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-pressed={custom !== null}
        title={custom ? `${custom.from} 至 ${custom.to}` : '选择起止日期'}
        onClick={() => setOpen(!open)}
        className={`tabular inline-flex h-8 items-center gap-1.5 whitespace-nowrap rounded-full px-3 text-xs font-medium transition ${
          custom ? 'bg-primary-container text-on-primary-container' : 'bg-surface-mid text-muted hover:text-on-surface'
        }`}
      >
        <CalendarRange size={13} />
        {custom ? spanText(custom) : '自定义'}
      </button>
      {open && (
        <Panel
          initial={custom ?? shortcuts()[1]!.span}
          onApply={(span) => {
            setOpen(false);
            onChange({ custom: span });
          }}
        />
      )}
    </div>
  );
}
