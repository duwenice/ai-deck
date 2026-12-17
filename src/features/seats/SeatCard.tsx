import { Copy, FolderOpen, KeyRound, Pencil, SlidersHorizontal, SquareTerminal, Trash2, UserRound } from 'lucide-react';

import { Button, Card, Chip, Menu, Notice, type MenuItem } from '@/components/ui';
import type { Sum } from '@/features/dashboard/api';
import type { QuotaCard } from '@/features/quota/api';
import { QuotaStatus } from '@/features/quota/QuotaStatus';
import { WindowBars } from '@/features/quota/WindowBar';
import { useShared } from '@/lib/context';
import { count, tokens } from '@/lib/format';
import { errorText } from '@/lib/ipc';

import { acknowledgeAccount, launchSeat, revealSeat, type SeatView } from './api';

/** Codex 配置里的英文取值说成人话，原值留在悬停提示里 */
const FACT_LABELS: Record<string, string> = {
  never: '自动执行',
  'on-request': '按需确认',
  'on-failure': '失败时确认',
  untrusted: '仅放行可信命令',
  'read-only': '只读',
  'workspace-write': '工作区可写',
  'danger-full-access': '完全访问',
};

function Quota({ card, now }: { card: QuotaCard; now: number }) {
  const { agent } = useShared();
  return (
    <div className="space-y-2.5">
      <WindowBars windows={card.report.windows} now={now} accent={agent(card.agent).color} />
      {card.report.note && <p className="text-xs text-muted">{card.report.note}</p>}
      <QuotaStatus card={card} now={now} />
    </div>
  );
}

export function SeatCard({
  view,
  quota,
  today,
  now,
  onChanged,
  onConfigure,
  onRename,
  onRemove,
}: {
  view: SeatView;
  quota: QuotaCard | undefined;
  /** 今天没用过时没有这一项 */
  today: Sum | undefined;
  now: number;
  onChanged: () => void;
  onConfigure: () => void;
  onRename: () => void;
  onRemove: () => void;
}) {
  const { toast } = useShared();
  const { seat, profile } = view;
  const target = { agent: seat.agent, seat: seat.id };
  const run = (work: Promise<void>, done: string) => work.then(() => (toast(done), onChanged()), (e) => toast(errorText(e), true));
  const copy = (text: string, what: string) => void run(navigator.clipboard.writeText(text), `已复制${what}`);
  const login = () => void run(launchSeat(target, 'login'), '请在终端里完成登录');
  const owner = [profile.organization, profile.plan].filter(Boolean).join(' · ');
  const ready = profile.installed && view.cli !== null;
  const facts = [['目录', view.dir], ...(profile.model ? [['默认模型', profile.model]] : []), ...profile.facts] as [string, string][];
  const more: MenuItem[] = [
    { label: seat.agent === 'claude' ? '配置模型与代理' : '配置默认模型', icon: <SlidersHorizontal size={13} />, onSelect: onConfigure },
    { label: '在 Finder 中显示', icon: <FolderOpen size={13} />, onSelect: () => void revealSeat(target).catch((e) => toast(errorText(e), true)) },
    ...(seat.builtin ? [] : [{ label: '重命名', icon: <Pencil size={13} />, onSelect: onRename }]),
    ...(profile.logged_in ? [{ label: '重新登录', icon: <KeyRound size={13} />, onSelect: login, disabled: !ready }] : []),
    { label: '复制启动命令', icon: <Copy size={13} />, onSelect: () => copy(view.command, '启动命令') },
    ...(view.alias ? [{ label: '复制别名', icon: <Copy size={13} />, onSelect: () => copy(view.alias!, '别名，粘贴到 ~/.zshrc 后就能直接用短命令启动') }] : []),
    ...(seat.builtin ? [] : [{ label: '从列表移除', icon: <Trash2 size={13} />, onSelect: onRemove, danger: true }]),
  ];
  return (
    <Card className="flex flex-col gap-3">
      <div className="flex items-center gap-3">
        <span className="grid size-8 shrink-0 place-items-center rounded-full bg-secondary-container text-on-secondary-container">
          <UserRound size={16} />
        </span>
        <div className="min-w-0 flex-1">
          <div className="selectable truncate text-[13px] font-semibold" title={profile.email ?? undefined}>
            {profile.email ?? seat.name}
          </div>
          <div className="selectable truncate text-[11px] text-muted">{[profile.email && seat.name, owner].filter(Boolean).join(' · ') || '本机账号'}</div>
        </div>
        {!profile.installed ? <Chip>未安装</Chip> : <Chip tone={profile.logged_in ? 'ok' : 'warn'}>{profile.logged_in ? '已登录' : '未登录'}</Chip>}
      </div>
      {quota && <Quota card={quota} now={now} />}
      <div className="flex items-baseline gap-2 rounded-xl bg-surface-mid px-3 py-2 text-xs">
        <span className="text-muted">今日</span>
        <span className="tabular ml-auto font-semibold">{tokens(today?.total ?? 0)} Token</span>
        <span className="tabular text-[11px] text-muted">{count(today?.requests ?? 0)} 次请求</span>
      </div>
      <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-4 gap-y-1 text-xs">
        {facts.map(([k, v]) => (
          <div key={k} className="contents">
            <dt className="text-muted">{k}</dt>
            <dd className="selectable truncate text-right" title={v}>
              {FACT_LABELS[v] ?? v}
            </dd>
          </div>
        ))}
      </dl>
      {view.account_changed && (
        <Notice tone="warn" action={<Button onClick={() => void run(acknowledgeAccount(target), '已确认当前账号')}>知道了</Button>}>
          这里换过登录账号，之前的用量会和现在的算在一起。想分开统计，可以为新账号单独添加一个。
        </Notice>
      )}
      {profile.warnings.map((w) => (
        <Notice key={w} tone="warn">
          {w}
        </Notice>
      ))}
      <div className="mt-auto flex items-center gap-2">
        {profile.logged_in ? (
          <Button variant="filled" className="flex-1" disabled={!ready} onClick={() => void run(launchSeat(target, 'session'), '已在终端打开新会话，已经开着的会话不受影响')}>
            <SquareTerminal size={14} />
            打开会话
          </Button>
        ) : (
          <Button variant="filled" className="flex-1" disabled={!ready} onClick={login}>
            <KeyRound size={14} />
            登录
          </Button>
        )}
        <Menu label="更多操作" items={more} />
      </div>
    </Card>
  );
}
