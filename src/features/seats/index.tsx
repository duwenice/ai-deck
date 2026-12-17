import { Plus } from 'lucide-react';
import { useState } from 'react';

import { AgentBadge } from '@/components/AgentBadge';
import { AgentTabs } from '@/components/AgentTabs';
import { Button, CARD_GRID, Chip, Confirm, Notice, Page } from '@/components/ui';
import { loadDashboard } from '@/features/dashboard/api';
import { loadQuota } from '@/features/quota/api';
import { useNow } from '@/features/quota/WindowBar';
import { useShared } from '@/lib/context';
import { errorText, useQuery } from '@/lib/ipc';
import { ALL, useViewState } from '@/lib/navigation';

import { loadSeats, unregisterSeat, type SeatView } from './api';
import { NewSeatDialog } from './NewSeatDialog';
import { SeatCard } from './SeatCard';
import { RenameSeatDialog, SeatConfigDialog } from './SeatConfigDialog';

export function SeatsPage() {
  const { agents, revision, quotaRevision, toast } = useShared();
  const now = useNow(30_000);
  const { data, error, reload } = useQuery(`seats:${revision}`, loadSeats);
  const quota = useQuery(`seat-quota:${revision}:${quotaRevision}:${Math.floor(now / 60_000)}`, loadQuota);
  const today = useQuery(`seat-today:${revision}`, () => loadDashboard({ agent: null, seat: null, range: 'today' }));
  const [only, setOnly] = useViewState('seats.agent', ALL);
  const [creating, setCreating] = useState<string | null>(null);
  const [configuring, setConfiguring] = useState<SeatView | null>(null);
  const [renaming, setRenaming] = useState<SeatView | null>(null);
  const [removing, setRemoving] = useState<SeatView | null>(null);
  const seatsOf = (agent: string) => data?.filter((v) => v.seat.agent === agent) ?? [];
  return (
    <Page
      title="账号"
      subtitle="各 Agent 的账号、额度和今日用量"
      actions={<AgentTabs value={only} onChange={setOnly} counts={data && Object.fromEntries(agents.map((a) => [a.id, seatsOf(a.id).length]))} />}
    >
      <div className="space-y-6">
        {error && <Notice tone="error">{error}</Notice>}
        {data &&
          agents
            .filter((a) => only === ALL || a.id === only)
            .map((a) => {
              const seats = seatsOf(a.id);
              const cli = seats[0]?.cli ?? null;
              return (
                <section key={a.id} aria-label={`${a.name} 账号`} className="space-y-2.5">
                  <header className="flex min-h-8 flex-wrap items-center gap-2">
                    <AgentBadge id={a.id} />
                    <span className="text-xs text-muted">{seats.length} 个账号</span>
                    {cli ? (
                      <span className="selectable min-w-0 truncate font-mono text-[11px] text-muted" title="命令行程序的位置">
                        {cli}
                      </span>
                    ) : (
                      <Chip tone="warn" title={`安装 ${a.binary} 命令后才能从这里打开会话`}>
                        没有找到 {a.binary} 命令
                      </Chip>
                    )}
                    {a.can_create_seat && (
                      <Button className="ml-auto" onClick={() => setCreating(a.id)}>
                        <Plus size={14} />
                        添加账号
                      </Button>
                    )}
                  </header>
                  <div className={CARD_GRID}>
                    {seats.map((v) => (
                      <SeatCard
                        key={v.seat.id}
                        view={v}
                        quota={quota.data?.find((c) => c.agent === a.id && c.seat === v.seat.id)}
                        today={today.data?.seats.find((s) => s.agent === a.id && s.name === v.seat.id)?.sum}
                        now={now}
                        onChanged={reload}
                        onConfigure={() => setConfiguring(v)}
                        onRename={() => setRenaming(v)}
                        onRemove={() => setRemoving(v)}
                      />
                    ))}
                  </div>
                </section>
              );
            })}
      </div>
      {creating && (
        <NewSeatDialog agents={agents.filter((a) => a.can_create_seat)} initial={creating} onClose={() => setCreating(null)} onDone={reload} taken={data?.map((v) => v.seat) ?? []} />
      )}
      {configuring && <SeatConfigDialog view={configuring} onClose={() => setConfiguring(null)} onDone={reload} />}
      {renaming && <RenameSeatDialog view={renaming} onClose={() => setRenaming(null)} onDone={reload} />}
      {removing && (
        <Confirm
          title={`移除「${removing.seat.name}」？`}
          action="移除"
          onClose={() => setRemoving(null)}
          onConfirm={() => void unregisterSeat({ agent: removing.seat.agent, seat: removing.seat.id }).then(reload, (e) => toast(errorText(e), true))}
        >
          只从列表里去掉。<span className="selectable font-mono text-xs">{removing.dir}</span> 目录、登录状态和用量记录都会保留，以后可以用「导入已有目录」加回来。
        </Confirm>
      )}
    </Page>
  );
}
