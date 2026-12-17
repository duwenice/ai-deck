import { RefreshCw } from 'lucide-react';
import { useState } from 'react';

import { IconButton } from '@/components/ui';
import { useShared } from '@/lib/context';
import { errorText } from '@/lib/ipc';

import { refreshQuota, type QuotaCard, type RefreshOutcome } from './api';
import { UpdatedAt } from './WindowBar';

const MESSAGES: Record<Exclude<RefreshOutcome, 'updated'>, string> = {
  failed: '额度查询失败，原因写在页面上',
  too_soon: '刚刚查过，30 秒内不重复查询',
  running: '正在查询，请稍候',
  unavailable: '登录后才能查询额度',
};

/** 向官方命令查一次这个账号的额度；`small` 用在卡片底部 */
export function RefreshButton({ card, small }: { card: QuotaCard; small?: boolean }) {
  const { toast } = useShared();
  const [busy, setBusy] = useState(false);
  const refresh = async () => {
    setBusy(true);
    try {
      const outcome = await refreshQuota(card);
      if (outcome !== 'updated') toast(MESSAGES[outcome], outcome === 'failed');
    } catch (e) {
      toast(errorText(e), true);
    }
    setBusy(false);
  };
  return (
    <IconButton label={busy ? '正在查询额度，大约 10 秒' : '刷新额度'} className={small ? '!size-6' : ''} disabled={busy} onClick={() => void refresh()}>
      <RefreshCw size={small ? 12 : 15} className={busy ? 'animate-spin' : ''} />
    </IconButton>
  );
}

export const failureText = (error: string) => `最近一次查询失败：${error}`;

/** 额度卡片底部：什么时候更新的、有没有查失败、手动刷新 */
export function QuotaStatus({ card, now }: { card: QuotaCard; now: number }) {
  const { report } = card;
  if (report.updated_at === null && !report.error && !card.refreshable) return null;
  return (
    <div className="space-y-0.5">
      <div className="flex min-h-6 items-center gap-1">
        <UpdatedAt report={report} now={now} />
        {card.refreshable && <RefreshButton small card={card} />}
      </div>
      {report.error && (
        <p className="selectable line-clamp-2 text-[11px] text-warn" title={report.error}>
          {failureText(report.error)}
        </p>
      )}
    </div>
  );
}
