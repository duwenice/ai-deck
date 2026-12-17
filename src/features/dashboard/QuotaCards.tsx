import { Zap } from 'lucide-react';

import { AgentBadge } from '@/components/AgentBadge';
import { Card, Chip, Tip } from '@/components/ui';
import { loadQuota, type QuotaCard } from '@/features/quota/api';
import { QuotaStatus } from '@/features/quota/QuotaStatus';
import { useNow, WindowBars } from '@/features/quota/WindowBar';
import { useShared } from '@/lib/context';
import { count, tokens } from '@/lib/format';
import { useQuery } from '@/lib/ipc';

import { loadStatusline, previewStatusline } from './api';

function SeatQuota({ card, now, onSync }: { card: QuotaCard; now: number; onSync?: () => void }) {
  const { agent } = useShared();
  const { report } = card;
  return (
    <Card className="flex flex-col gap-3">
      <div className="flex items-center gap-2">
        <AgentBadge id={card.agent} />
        {card.seat !== 'default' && <span className="truncate text-xs text-muted">{card.seat_name}</span>}
        {report.plan && <Chip>{report.plan}</Chip>}
        {onSync && (
          <button
            type="button"
            title="跟随 Claude 终端状态栏刷新额度，不发额外请求"
            onClick={onSync}
            className="ml-auto inline-flex shrink-0 items-center gap-1 rounded-full px-2 py-0.5 text-[11px] text-muted transition hover:bg-surface-high hover:text-primary"
          >
            <Zap size={11} />
            开启实时同步
          </button>
        )}
      </div>
      <WindowBars windows={report.windows} now={now} accent={agent(card.agent).color} />
      {report.note && (
        <p className="flex items-center gap-1 text-xs text-muted">
          {report.note}
          <Tip>{report.source}</Tip>
        </p>
      )}
      <div className="mt-auto grid grid-cols-2 gap-2">
        {card.local.map((l) => (
          <div key={l.label} className="rounded-xl bg-surface-mid px-3 py-2">
            <div className="text-[11px] text-muted">{l.label}用量</div>
            <div className="tabular text-sm font-semibold">{tokens(l.total)}</div>
            <div className="tabular text-[11px] text-muted">
              {count(l.sessions)} 会话 · {count(l.requests)} 次
            </div>
          </div>
        ))}
      </div>
      <QuotaStatus card={card} now={now} />
    </Card>
  );
}

export function QuotaCards() {
  const { revision, quotaRevision, confirmPlan } = useShared();
  const now = useNow(30_000);
  // 快照由 statusline 随时写入，不必等下一次日志扫描
  const quota = useQuery(`quota:${revision}:${quotaRevision}:${Math.floor(now / 60_000)}`, loadQuota);
  const statusline = useQuery(`statusline:${revision}`, loadStatusline);
  const status = statusline.data;
  const canSync = status?.exists && status.supported && !status.enabled;
  const sync = () => void confirmPlan(() => previewStatusline(true));
  return (
    <div className="grid grid-cols-[repeat(auto-fit,minmax(min(100%,280px),1fr))] gap-3">
      {quota.data?.map((c) => (
        <SeatQuota key={`${c.agent}/${c.seat}`} card={c} now={now} onSync={canSync && c.agent === 'claude' && c.seat === 'default' ? sync : undefined} />
      ))}
    </div>
  );
}
