import { useShared } from '@/lib/context';
import { ALL } from '@/lib/navigation';

import { AgentDot } from './AgentBadge';
import { Segmented } from './ui';

/** 各页统一的 Agent 切换。`counts` 给出时在名字后面带数量；`single` 时必须选一家，没有「全部」 */
export function AgentTabs({ value, onChange, counts, single }: { value: string; onChange: (v: string) => void; counts?: Record<string, number>; single?: boolean }) {
  const { agents } = useShared();
  const total = counts && Object.values(counts).reduce((a, b) => a + b, 0);
  const number = (n: number | undefined) => n !== undefined && <span className="tabular text-[11px] opacity-70">{n}</span>;
  return (
    <Segmented
      label="Agent"
      value={value}
      onChange={onChange}
      options={[
        ...(single ? [] : [{ value: ALL, label: <>全部{number(total)}</> }]),
        ...agents.map((a) => ({
          value: a.id,
          label: (
            <>
              <AgentDot id={a.id} />
              {a.name}
              {number(counts && (counts[a.id] ?? 0))}
            </>
          ),
        })),
      ]}
    />
  );
}
