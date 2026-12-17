import { Card, Disclosure, Tip } from '@/components/ui';
import { count, tokens, usd } from '@/lib/format';

import type { Dashboard } from './api';
import type { ModelStat } from './models';

const HEADS = ['模型', '总 Token', '输入', '缓存写入', '缓存读取', '输出', '请求', '估算费用'];

export function ModelTable({ data, models }: { data: Dashboard; models: ModelStat[] }) {
  return (
    <Card>
      <Disclosure
        summary={
          <>
            <h2 className="text-[13px] font-semibold">模型明细</h2>
            <Tip align="left">
              费用按公开 API 单价估算，不是实际账单；单价核对于 {data.prices_checked_at}，没有公开单价的模型不计费用。
              {data.first_day && ` 这段时间最早的记录是 ${data.first_day}。`}
            </Tip>
          </>
        }
        extra={`${models.length} 个模型`}
      >
        <div className="mt-3 overflow-x-auto">
          <table className="tabular w-full text-right text-xs">
            <thead className="text-[11px] text-muted">
              <tr>
                {HEADS.map((h, i) => (
                  <th key={h} scope="col" className={`whitespace-nowrap pb-2 font-medium ${i === 0 ? 'text-left' : 'pl-4'}`}>
                    {h}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {models.map((m) => (
                <tr key={m.key} className="border-t border-outline/40">
                  <td className="py-1.5 text-left">
                    <span className="flex items-center gap-2">
                      <span aria-hidden className="size-2 shrink-0 rounded-full" style={{ background: m.color }} />
                      <span className="selectable whitespace-nowrap">{m.name}</span>
                    </span>
                  </td>
                  <td className="pl-4 font-semibold">{tokens(m.sum.total)}</td>
                  <td className="pl-4">{tokens(m.sum.input)}</td>
                  <td className="pl-4">{tokens(m.sum.cache_write_short + m.sum.cache_write_long)}</td>
                  <td className="pl-4">{tokens(m.sum.cache_read)}</td>
                  <td className="pl-4">{tokens(m.sum.output)}</td>
                  <td className="pl-4">{count(m.sum.requests)}</td>
                  <td className="pl-4" title={m.priced ? undefined : '没有公开单价，未计入费用'}>
                    {m.priced ? usd(m.sum.cost) : '—'}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </Disclosure>
    </Card>
  );
}
