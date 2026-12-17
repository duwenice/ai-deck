import { Eye, Plus, Trash2, Wrench } from 'lucide-react';
import { useEffect, useState } from 'react';

import { AgentDot } from '@/components/AgentBadge';
import { AgentTabs } from '@/components/AgentTabs';
import { SearchBox } from '@/components/SearchBox';
import { Button, Card, Chip, Empty, IconButton, Notice, Page, Segmented, Switch } from '@/components/ui';
import { useShared } from '@/lib/context';
import { useQuery } from '@/lib/ipc';
import { ALL, useViewState } from '@/lib/navigation';
import { useStickyFilter } from '@/lib/sticky';
import { seatKey } from '@/lib/types';

import { loadSkills, previewDeleteSkill, previewFix, previewMode, type LinkKind, type SkillRow, type SkillState, type SkillTarget } from './api';
import { NewSkillDialog } from './NewSkillDialog';
import { SkillDialog } from './SkillDialog';

/** 只标异常。直连是正常状态，不占地方 */
const LINKS: Partial<Record<LinkKind, { label: string; tone: 'warn' | 'error'; hint: string }>> = {
  magpie: { label: '经 Magpie', tone: 'warn', hint: '卸载 Magpie 后会失效，可在上方一键修复' },
  broken: { label: '软链失效', tone: 'error', hint: '指向的技能已经不存在' },
};

function TargetRow({ skill, target, state }: { skill: SkillRow; target: SkillTarget; state: SkillState }) {
  const { agent, applyPlan } = useShared();
  // 先切过去，真实状态读回来后再以它为准
  const [pending, setPending] = useState<string | null>(null);
  useEffect(() => setPending(null), [state]);
  const link = LINKS[state.link];
  const mode = pending ?? state.mode;
  const set = async (next: string) => {
    setPending(next);
    if (!(await applyPlan(() => previewMode(target, skill.name, next)))) setPending(null);
  };
  const title = target.seat === 'default' ? agent(target.agent).name : `${agent(target.agent).name} · ${target.seat_name}`;
  return (
    <div className="space-y-1">
      <div className="flex min-h-8 flex-wrap items-center gap-x-2 gap-y-1">
        <AgentDot id={target.agent} />
        <span className="truncate text-xs font-medium">{title}</span>
        {link && (
          <Chip tone={link.tone} title={link.hint}>
            {link.label}
          </Chip>
        )}
        <span className="ml-auto" />
        {target.modes.length === 2 ? (
          <Switch label={`${title}：${mode === 'on' ? '关闭' : '开启'} ${skill.name}`} checked={mode === 'on'} disabled={pending !== null} onChange={(v) => void set(v ? 'on' : 'off')} />
        ) : (
          <Segmented label={`${title} 使用方式`} value={mode} options={target.modes} disabled={pending !== null} onChange={(v) => void set(v)} />
        )}
      </div>
      {state.note && <p className="pl-4 text-[11px] text-muted">{state.note}</p>}
    </div>
  );
}

type Show = 'all' | 'on' | 'off';

const isOn = (s: SkillRow, targets: SkillTarget[]) => targets.some((t) => (s.states[seatKey(t)]?.mode ?? 'off') !== 'off');

export function SkillsPage() {
  const { agent, revision, confirmPlan } = useShared();
  const { data, error } = useQuery(`skills:${revision}`, loadSkills);
  const [keyword, setKeyword] = useViewState('skills.keyword', '');
  const [show, setShow] = useViewState<Show>('skills.show', 'all');
  const [only, setOnly] = useViewState('skills.agent', ALL);
  const [viewing, setViewing] = useState<string | null>(null);
  const [creating, setCreating] = useState(false);
  const targets = (data?.targets ?? []).filter((t) => only === ALL || t.agent === only);
  const word = keyword.trim().toLowerCase();
  const rows = useStickyFilter(
    data?.skills ?? [],
    (s) => s.name,
    (s) =>
      targets.some((t) => s.states[seatKey(t)]) &&
      (show === 'all' || isOn(s, targets) === (show === 'on')) &&
      (!word || `${s.name} ${s.description}`.toLowerCase().includes(word)),
    `${only}|${show}|${word}`,
  );
  const magpie = data?.magpie_links.length ?? 0;
  const fixable = data?.magpie_links.some((l) => l.repairable);
  return (
    <Page
      title="Skills"
      subtitle={data ? rows.length === data.skills.length ? `共 ${rows.length} 个技能` : `${rows.length} / ${data.skills.length} 个技能` : ' '}
      actions={
        <>
          <AgentTabs value={only} onChange={setOnly} />
          <Segmented
            label="使用状态"
            value={show}
            onChange={setShow}
            options={[
              { value: 'all', label: '不限' },
              { value: 'on', label: '使用中' },
              { value: 'off', label: '已关闭' },
            ]}
          />
          <SearchBox label="搜索技能" value={keyword} onChange={setKeyword} />
          <Button variant="filled" onClick={() => setCreating(true)}>
            <Plus size={14} />
            新增技能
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
              {agent(t.agent).name} 的技能读取失败：{t.error}
            </Notice>
          ))}
        {magpie > 0 && (
          <Notice
            tone="warn"
            action={
              fixable && (
                <Button onClick={() => void confirmPlan(() => previewFix('magpie-links'))}>
                  <Wrench size={13} />
                  一键修复
                </Button>
              )
            }
          >
            发现 {magpie} 个技能软链经由 Magpie 中转，卸载 Magpie 前建议改为直连
          </Notice>
        )}
        {data && rows.length === 0 && <Empty>没有符合条件的技能</Empty>}
        <div className="grid grid-cols-[repeat(auto-fill,minmax(min(100%,400px),1fr))] gap-3">
          {rows.map((s) => (
            <Card key={s.name} className="flex flex-col gap-2">
              <div className="flex items-center gap-2">
                <h2 className="min-w-0 font-semibold" title={s.source}>
                  <button type="button" onClick={() => setViewing(s.name)} className="block max-w-full truncate text-left transition hover:text-primary">
                    {s.name}
                  </button>
                </h2>
                {!s.in_truth && <Chip title="只存在于某个 Agent 自己的目录里，没有共用">仅本地</Chip>}
                <div className="-my-1 ml-auto flex shrink-0 items-center gap-0.5">
                  <IconButton label={`查看与编辑 ${s.name}`} className="!size-7" onClick={() => setViewing(s.name)}>
                    <Eye size={14} />
                  </IconButton>
                  <IconButton label={`删除 ${s.name}`} className="!size-7 hover:!text-error" onClick={() => void confirmPlan(() => previewDeleteSkill(s.name))}>
                    <Trash2 size={14} />
                  </IconButton>
                </div>
              </div>
              <p title={s.description} className="line-clamp-2 min-h-8 text-xs text-muted">
                {s.description || '没有描述'}
              </p>
              <div className="mt-1 space-y-1 border-t border-outline/40 pt-2">
                {targets.map((t) => {
                  const state = s.states[seatKey(t)];
                  return state && <TargetRow key={seatKey(t)} skill={s} target={t} state={state} />;
                })}
              </div>
            </Card>
          ))}
        </div>
      </div>
      {viewing && <SkillDialog name={viewing} onClose={() => setViewing(null)} />}
      {creating && <NewSkillDialog targets={data?.targets ?? []} onClose={() => setCreating(false)} />}
    </Page>
  );
}
