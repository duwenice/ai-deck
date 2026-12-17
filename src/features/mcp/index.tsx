import { Eye, EyeOff, Pencil, Plus, Trash2 } from 'lucide-react';
import { useEffect, useState } from 'react';

import { AgentDot } from '@/components/AgentBadge';
import { AgentTabs } from '@/components/AgentTabs';
import { SearchBox } from '@/components/SearchBox';
import { Button, Card, CARD_GRID, Chip, Confirm, Disclosure, Empty, IconButton, Notice, Page, Segmented, Switch } from '@/components/ui';
import { useShared } from '@/lib/context';
import { errorText, useQuery } from '@/lib/ipc';
import { ALL, useViewState } from '@/lib/navigation';
import { useStickyFilter } from '@/lib/sticky';
import { seatKey } from '@/lib/types';

import { forgetMcp, loadMcp, previewRemove, previewToggle, revealMcp, type McpDefinition, type McpRow, type McpTarget } from './api';
import { EMPTY, McpForm, type Draft } from './McpForm';

function Definition({ def }: { def: McpDefinition }) {
  const stdio = def.transport === 'stdio';
  // 长路径只留文件名，一行就能认出是什么；完整命令展开再看
  const short = stdio ? [def.command, ...def.args].map((s) => (s.startsWith('/') ? s.split('/').pop() : s)).join(' ') : def.url;
  const full = stdio ? [def.command, ...def.args].join(' ') : def.url;
  const extra = stdio ? def.env : def.headers;
  return (
    <div className="rounded-xl bg-surface-mid px-2.5 py-1">
      <Disclosure summary={<span className="truncate font-mono text-[11px] text-muted">{short}</span>}>
        <div className="selectable space-y-0.5 pb-1.5 pl-5.5 font-mono text-[11px] leading-relaxed">
          <div className="break-all">{full}</div>
          {extra.map(([k, v]) => (
            <div key={k} className="break-all text-muted">
              {k}={v}
            </div>
          ))}
        </div>
      </Disclosure>
    </div>
  );
}

function TargetSwitch({ row, target }: { row: McpRow; target: McpTarget }) {
  const { agent, applyPlan } = useShared();
  const on = row.states[seatKey(target)] === 'on';
  // 先把开关拨过去，真实状态读回来后再以它为准
  const [pending, setPending] = useState<boolean | null>(null);
  useEffect(() => setPending(null), [row]);
  const title = target.seat === 'default' ? agent(target.agent).name : `${agent(target.agent).name} · ${target.seat_name}`;
  const toggle = async (v: boolean) => {
    setPending(v);
    if (!(await applyPlan(() => previewToggle(target, row.name, v)))) setPending(null);
  };
  return (
    <div className="flex min-h-8 items-center gap-2">
      <AgentDot id={target.agent} />
      <span className="mr-auto truncate text-xs font-medium">{title}</span>
      <Switch label={`${title}：${on ? '停用' : '启用'} ${row.name}`} checked={pending ?? on} disabled={target.error !== null || pending !== null} onChange={(v) => void toggle(v)} />
    </div>
  );
}

const isOn = (row: McpRow, targets: McpTarget[]) => targets.some((t) => row.states[seatKey(t)] === 'on');

/** 只看一家时，顺带说明还有谁在用，避免以为删了只影响这一家 */
function AlsoUsedBy({ targets }: { targets: McpTarget[] }) {
  const { agent } = useShared();
  if (targets.length === 0) return null;
  return (
    <div className="flex flex-wrap items-center gap-x-2.5 gap-y-1 text-[11px] text-muted">
      也在用：
      {targets.map((t) => (
        <span key={seatKey(t)} className="inline-flex items-center gap-1.5">
          <AgentDot id={t.agent} />
          {t.seat === 'default' ? agent(t.agent).name : `${agent(t.agent).name} · ${t.seat_name}`}
        </span>
      ))}
    </div>
  );
}

function ServerCard({ row, targets, others, onEdit, onForget }: { row: McpRow; targets: McpTarget[]; others: McpTarget[]; onEdit: () => void; onForget: () => void }) {
  const { confirmPlan, toast, revision } = useShared();
  const [plain, setPlain] = useState<McpDefinition | null>(null);
  useEffect(() => setPlain(null), [revision]);
  const used = Object.keys(row.states).length > 0;
  const reveal = () => (plain ? setPlain(null) : revealMcp(row.name).then(setPlain, (e) => toast(errorText(e), true)));
  return (
    <Card className="flex flex-col gap-3">
      <div className="flex items-center gap-2">
        <h2 className="selectable min-w-0 truncate font-semibold" title={row.name}>{row.name}</h2>
        <Chip title={row.def.transport}>{row.def.transport === 'stdio' ? '本地' : '远程'}</Chip>
        {row.uses_magpie && (
          <Chip tone="warn" title="它用的是 Magpie 自带的程序，卸载 Magpie 前请先换成自己的程序路径">
            依赖 Magpie
          </Chip>
        )}
        <span className="ml-auto" />
        {row.has_secret && (
          <IconButton label={plain ? '隐藏密钥' : '显示密钥'} onClick={() => void reveal()}>
            {plain ? <EyeOff size={14} /> : <Eye size={14} />}
          </IconButton>
        )}
        <IconButton label={`编辑 ${row.name}`} onClick={onEdit}>
          <Pencil size={14} />
        </IconButton>
        <IconButton label={`删除 ${row.name}`} onClick={() => (used ? void confirmPlan(() => previewRemove(row.name)) : onForget())}>
          <Trash2 size={14} />
        </IconButton>
      </div>
      <Definition def={plain ?? row.def} />
      <div className="space-y-1">
        {targets.map((t) => (
          <TargetSwitch key={seatKey(t)} row={row} target={t} />
        ))}
      </div>
      <AlsoUsedBy targets={others.filter((t) => isOn(row, [t]))} />
    </Card>
  );
}

type Show = 'all' | 'on' | 'off';

export function McpPage() {
  const { agent, revision, toast } = useShared();
  const { data, error, reload } = useQuery(`mcp:${revision}`, loadMcp);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [forgetting, setForgetting] = useState<string | null>(null);
  const [only, setOnly] = useViewState('mcp.agent', ALL);
  const [show, setShow] = useViewState<Show>('mcp.show', 'all');
  const [keyword, setKeyword] = useViewState('mcp.keyword', '');
  const inScope = (t: McpTarget) => only === ALL || t.agent === only;
  const targets = data?.targets.filter(inScope) ?? [];
  const word = keyword.trim().toLowerCase();
  const rows = useStickyFilter(
    data?.servers ?? [],
    (s) => s.name,
    (s) =>
      (show === 'all' || isOn(s, targets) === (show === 'on')) &&
      (!word || [s.name, s.def.command, s.def.url, ...s.def.args].join(' ').toLowerCase().includes(word)),
    `${only}|${show}|${word}`,
  );

  const edit = async (row: McpRow) => {
    try {
      setDraft({ name: row.name, def: await revealMcp(row.name), selected: Object.keys(row.states), editing: true });
    } catch (e) {
      toast(errorText(e), true);
    }
  };

  return (
    <Page
      title="MCP"
      subtitle={data ? (rows.length === data.servers.length ? `共 ${rows.length} 个 MCP 服务` : `${rows.length} / ${data.servers.length} 个 MCP 服务`) : ' '}
      actions={
        <>
          <AgentTabs value={only} onChange={setOnly} />
          <Segmented
            label="启用状态"
            value={show}
            onChange={setShow}
            options={[
              { value: 'all', label: '不限' },
              { value: 'on', label: '已启用' },
              { value: 'off', label: '未启用' },
            ]}
          />
          <SearchBox label="搜索 MCP" value={keyword} onChange={setKeyword} />
          <Button variant="filled" onClick={() => setDraft({ name: '', def: EMPTY, selected: [], editing: false })}>
            <Plus size={14} />
            新增 MCP
          </Button>
        </>
      }
    >
      <div className="space-y-3">
        {error && <Notice tone="error">{error}</Notice>}
        {data?.targets
          .filter((t) => t.error)
          .map((t) => (
            <Notice key={seatKey(t)} tone="error">
              {agent(t.agent).name} 的配置读取失败：{t.error}
            </Notice>
          ))}
        {data?.servers.length === 0 && <Empty>还没有 MCP，点右上角新增</Empty>}
        {data && data.servers.length > 0 && rows.length === 0 && <Empty>没有符合条件的 MCP</Empty>}
        <div className={CARD_GRID}>
          {rows.map((row) => (
            <ServerCard
              key={row.name}
              row={row}
              targets={targets}
              others={data?.targets.filter((t) => !inScope(t)) ?? []}
              onEdit={() => void edit(row)}
              onForget={() => setForgetting(row.name)}
            />
          ))}
        </div>
      </div>
      {forgetting && (
        <Confirm
          title={`彻底删除 ${forgetting}？`}
          action="删除"
          onClose={() => setForgetting(null)}
          onConfirm={() => void forgetMcp(forgetting).then(reload, (e) => toast(errorText(e), true))}
        >
          目前没有 Agent 在用它。删除后连接信息不会保留，以后要用需要重新填写。
        </Confirm>
      )}
      {draft && data && <McpForm draft={draft} targets={data.targets} onClose={() => setDraft(null)} onDone={reload} />}
    </Page>
  );
}
