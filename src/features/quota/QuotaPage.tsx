import { AgentTabs } from '@/components/AgentTabs';
import { Button, Notice, Page, Segmented } from '@/components/ui';
import { loadStatusline, previewStatusline } from '@/features/dashboard/api';
import { useShared } from '@/lib/context';
import { ago, stamp } from '@/lib/format';
import { useQuery } from '@/lib/ipc';
import { useViewState } from '@/lib/navigation';

import { loadHistory, loadQuota, type QuotaCard, type QuotaHistory } from './api';
import { AttributionCard } from './AttributionCard';
import { CurrentCycle } from './CurrentCycle';
import { CycleHistory } from './CycleHistory';
import { groupName, type Kind, type Unit } from './cycles';
import { failureText, RefreshButton } from './QuotaStatus';
import { useNow } from './WindowBar';

/** Claude 默认 1–2 小时才落一次缓存，开启实时记录后每次回复都会同步当前额度 */
function SyncNotice({ version }: { version: string }) {
  const { confirmPlan } = useShared();
  const { data } = useQuery(`statusline:${version}`, loadStatusline);
  if (!data || (data.enabled && !data.outdated)) return null;
  const ready = data.exists && data.supported;
  const text = data.enabled
    ? 'Claude 实时记录脚本有新版，更新后能识别官方中途上调的额度。'
    : 'Claude 默认隔 1–2 小时才更新一次额度，5 小时峰值容易漏记。开启实时记录后，每次回复都会自动同步当前额度（纯本地、不联网）。';
  return (
    <Notice
      tone="neutral"
      action={
        ready && (
          <Button className="!h-7" onClick={() => void confirmPlan(() => previewStatusline(true))}>
            {data.enabled ? '更新' : '开启实时记录'}
          </Button>
        )
      }
    >
      {text}
      {!ready && !data.enabled && '需要先在 Claude 里配置终端状态栏。'}
    </Notice>
  );
}

/** 数字没变时不会多记一条，所以「最近一次」还要看 `updatedAt`（刚读到额度的时间） */
function sampling(history: QuotaHistory | undefined, updatedAt: number | null, now: number): string {
  if (!history) return '正在读取';
  if (history.last_sample_at === null) return '还没有额度记录';
  return `记录从 ${stamp(history.first_sample_at!).slice(0, 5)} 开始，最近一次 ${ago(Math.max(history.last_sample_at, updatedAt ?? 0), now)}`;
}

function Detail({ card, history, version, now }: { card: QuotaCard; history: QuotaHistory | undefined; version: string; now: number }) {
  const { agent } = useShared();
  const accent = agent(card.agent).color;
  const id = `${card.agent}/${card.seat}`;
  const groups = [...new Set([...card.report.windows.map((w) => w.group), ...(history?.groups.map((g) => g.group) ?? [])])];
  const [groupPick, setGroup] = useViewState<string | null>(`quota.group:${id}`, null);
  const group = groups.includes(groupPick) ? groupPick : (groups[0] ?? null);
  const own = history?.groups.find((g) => g.group === group);
  const kinds = (['weekly', 'five_hour'] as Kind[]).filter((k) => k === 'weekly' || (own?.five_hour.length ?? 0) > 0);
  const [kindPick, setKind] = useViewState<Kind>('quota.kind', 'weekly');
  const kind = kinds.includes(kindPick) ? kindPick : 'weekly';
  const [unit, setUnit] = useViewState<Unit>('quota.unit', 'tokens');
  const cycles = own?.[kind] ?? [];
  const [start, setStart] = useViewState<number | null>(`quota.cycle:${id}:${group}:${kind}`, null);
  const cycle = cycles.find((c) => c.start === start) ?? cycles.at(-1);
  return (
    <>
      {groups.length > 1 && (
        <Segmented label="额度分组" value={groupName(group)} onChange={(name) => setGroup(groups.find((g) => groupName(g) === name) ?? null)} options={groups.map((g) => ({ value: groupName(g), label: groupName(g) }))} />
      )}
      <CurrentCycle windows={card.report.windows.filter((w) => w.group === group)} history={own} unit={unit} accent={accent} now={now} />
      {history && (
        <CycleHistory cycles={cycles} kinds={kinds} kind={kind} onKind={setKind} unit={unit} onUnit={setUnit} selected={cycle?.start} onSelect={setStart} accent={accent} />
      )}
      {cycle && <AttributionCard target={card} group={group} cycle={cycle} unit={unit} accent={accent} version={version} />}
    </>
  );
}

export function QuotaPage() {
  const { revision, quotaRevision } = useShared();
  const now = useNow(30_000);
  const version = `${revision}:${quotaRevision}`;
  const [agent, setAgent] = useViewState('quota.agent', 'claude');
  const [seat, setSeat] = useViewState(`quota.seat:${agent}`, 'default');
  const quota = useQuery(`quota-page:${version}`, loadQuota);
  const cards = quota.data?.filter((c) => c.agent === agent) ?? [];
  const card = cards.find((c) => c.seat === seat) ?? cards[0];
  const key = card && `${card.agent}/${card.seat}`;
  const loaded = useQuery(`quota-history:${version}:${key}`, async () => (card ? { key, history: await loadHistory({ agent: card.agent, seat: card.seat }) } : undefined));
  const history = loaded.data && loaded.data.key === key ? loaded.data.history : undefined;
  const error = quota.error ?? loaded.error;
  return (
    <Page
      title="额度"
      subtitle={sampling(history, card?.report.updated_at ?? null, now)}
      actions={
        <>
          {cards.length > 1 && card && <Segmented label="账号" value={card.seat} onChange={setSeat} options={cards.map((c) => ({ value: c.seat, label: c.seat_name }))} />}
          <AgentTabs single value={agent} onChange={setAgent} />
          {card?.refreshable && <RefreshButton key={key} card={card} />}
        </>
      }
    >
      <div className="space-y-3">
        {error && <Notice tone="error">{error}</Notice>}
        {card?.report.error && <Notice tone="neutral">{failureText(card.report.error)}</Notice>}
        {agent === 'claude' && <SyncNotice version={version} />}
        {card && <Detail key={key} card={card} history={history} version={version} now={now} />}
      </div>
    </Page>
  );
}
