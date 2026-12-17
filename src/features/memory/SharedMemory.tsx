import { Archive, Pin, Plus, Trash2 } from 'lucide-react';
import { useEffect, useMemo, useState } from 'react';

import { SearchBox } from '@/components/SearchBox';
import { Button, Chip, Empty, IconButton, Notice, Segmented } from '@/components/ui';
import { useShared } from '@/lib/context';
import { ago, clock } from '@/lib/format';
import { useQuery } from '@/lib/ipc';
import { useNavigation, useViewState } from '@/lib/navigation';

import {
  loadMemory,
  previewDeleteMemory,
  previewSaveMemory,
  previewSetMemoryIndex,
  readMemory,
  revealMemory,
  searchMemory,
  type MemoryEntry,
  type MemoryKind,
} from './api';
import { DocumentPane } from './DocumentPane';
import { kindOf, KINDS, STATES } from './labels';
import { NewMemoryDialog } from './NewMemoryDialog';

type Category = 'all' | MemoryKind | 'index' | 'unindexed';
type Sort = 'recent' | 'title';

const CATEGORIES: { value: Category; label: string }[] = [
  { value: 'all', label: '全部' },
  ...KINDS.map(({ value, label }) => ({ value, label })),
  { value: 'index', label: '索引' },
  { value: 'unindexed', label: '未入索引' },
];

const belongs = (e: MemoryEntry, c: Category) => c === 'all' || e.kind === c || e.state === c;

function useDelayed(value: string, ms: number) {
  const [delayed, setDelayed] = useState(value);
  useEffect(() => {
    const t = setTimeout(() => setDelayed(value), ms);
    return () => clearTimeout(t);
  }, [value, ms]);
  return delayed;
}

function Entry({ entry, snippet, active, onSelect }: { entry: MemoryEntry; snippet: string | undefined; active: boolean; onSelect: () => void }) {
  const kind = kindOf(entry.kind);
  const state = STATES[entry.state];
  const summary = snippet || entry.description;
  return (
    <button
      type="button"
      aria-current={active ? 'true' : undefined}
      onClick={onSelect}
      className={`block w-full rounded-xl px-3 py-2 text-left transition ${active ? 'bg-secondary-container text-on-secondary-container' : 'hover:bg-surface-high'}`}
    >
      <div className="flex items-center gap-1.5">
        <span className="min-w-0 flex-1 truncate text-xs font-semibold" title={entry.file}>
          {entry.title}
        </span>
        {entry.modified !== null && (
          <span className="shrink-0 text-[11px] text-muted" title={clock(entry.modified)}>
            {ago(entry.modified)}
          </span>
        )}
      </div>
      <div className="mt-0.5 flex items-center gap-1.5 text-[11px] text-muted">
        {kind && (
          <span className="inline-flex shrink-0 items-center gap-1">
            <span aria-hidden className="size-1.5 rounded-full" style={{ background: kind.color }} />
            {kind.label}
          </span>
        )}
        <span className={`shrink-0 ${entry.state === 'unindexed' ? 'text-warn' : ''}`} title={state.hint}>
          {state.label}
        </span>
      </div>
      {summary && <div className="mt-0.5 line-clamp-2 break-words text-[11px] text-muted">{summary}</div>}
    </button>
  );
}

export function SharedMemory() {
  const { revision, confirmPlan } = useShared();
  const { leave } = useNavigation();
  const { data, error } = useQuery(`memory:${revision}`, loadMemory);
  const [keyword, setKeyword] = useViewState('memory.keyword', '');
  const [category, setCategory] = useViewState<Category>('memory.category', 'all');
  const [sort, setSort] = useViewState<Sort>('memory.sort', 'recent');
  const [selected, setSelected] = useViewState<string | null>('memory.file', null);
  const [creating, setCreating] = useState(false);
  const query = useDelayed(keyword.trim(), 200);
  const search = useQuery(`memory-search:${revision}:${query}`, async () => ({ query, hits: query ? await searchMemory(query) : [] }));
  // 新一轮结果回来之前，先用上一轮的，列表不会闪空
  const hits = useMemo(() => (query && search.data?.query ? new Map(search.data.hits.map((h) => [h.file, h.snippet])) : null), [query, search.data]);

  const entries = data?.entries ?? [];
  const rows = entries
    .filter((e) => belongs(e, category) && (!hits || hits.has(e.file)))
    .sort((a, b) => (sort === 'title' ? a.title.localeCompare(b.title, 'zh-CN') : (b.modified ?? 0) - (a.modified ?? 0)));
  const current = entries.find((e) => e.file === selected);

  const open = (file: string) => leave(() => setSelected(file));
  const jump = (target: MemoryEntry | undefined) => target && (() => open(target.file));
  const resolver = {
    wiki: (name: string) => jump(entries.find((e) => e.name === name) ?? entries.find((e) => e.file === `${name}.md`)),
    file: (href: string) => jump(entries.find((e) => e.file === href.replace(/^\.\//, '').replace(/#.*$/, '').replace(/%20/g, ' '))),
  };
  const setIndex = (file: string, state: 'pinned' | 'archived' | 'unindexed') =>
    leave(() => {
      void confirmPlan(() => previewSetMemoryIndex(file, state));
    });
  // 有没保存的修改时也先问，免得确认删除后草稿悄悄没了
  const remove = (file: string) =>
    leave(() => {
      void confirmPlan(() => previewDeleteMemory(file)).then((done) => {
        if (done) setSelected(null);
      });
    });

  if (data && !data.exists) return <Empty>还没有共享记忆目录：{data.dir}</Empty>;
  return (
    <div className="grid h-full min-h-0 grid-cols-[minmax(240px,320px)_minmax(0,1fr)] gap-3">
      <div className="flex min-h-0 min-w-0 flex-col gap-2">
        <div className="flex items-center gap-2">
          <SearchBox label="搜索记忆" className="min-w-0 flex-1" value={keyword} onChange={setKeyword} />
          <IconButton label="新建记忆" onClick={() => leave(() => setCreating(true))}>
            <Plus size={16} />
          </IconButton>
        </div>
        <div role="radiogroup" aria-label="分类" className="flex flex-wrap gap-1">
          {CATEGORIES.map((c) => {
            const active = c.value === category;
            return (
              <button
                key={c.value}
                type="button"
                role="radio"
                aria-checked={active}
                onClick={() => setCategory(c.value)}
                className={`tabular inline-flex h-6 items-center gap-1 rounded-full px-2.5 text-[11px] transition ${
                  active ? 'bg-primary-container font-medium text-on-primary-container' : 'bg-surface-mid text-muted hover:text-on-surface'
                }`}
              >
                {c.label}
                <span className="opacity-70">{entries.filter((e) => belongs(e, c.value)).length}</span>
              </button>
            );
          })}
        </div>
        <div className="flex items-center justify-between gap-2">
          <span className="text-[11px] text-muted">{rows.length} 篇</span>
          <Segmented
            label="排序"
            value={sort}
            onChange={setSort}
            options={[
              { value: 'recent', label: '最近修改' },
              { value: 'title', label: '名称' },
            ]}
          />
        </div>
        {(error ?? search.error) && <Notice tone="error">{error ?? search.error}</Notice>}
        <div className="-mr-2 min-h-0 flex-1 space-y-0.5 overflow-y-auto pr-2">
          {data && rows.length === 0 && <Empty>没有符合条件的记忆</Empty>}
          {rows.map((e) => (
            <Entry key={e.file} entry={e} snippet={hits?.get(e.file)} active={e.file === selected} onSelect={() => e.file !== selected && open(e.file)} />
          ))}
        </div>
      </div>
      {current ? (
        <DocumentPane
          key={current.file}
          title={current.title}
          source={{
            read: () => readMemory(current.file),
            save: (text, hash) => previewSaveMemory(current.file, text, hash),
            reveal: () => revealMemory(current.file),
          }}
          resolver={resolver}
          meta={
            <>
              {kindOf(current.kind) && <Chip>{kindOf(current.kind)!.label}</Chip>}
              <Chip tone={current.state === 'unindexed' ? 'warn' : 'neutral'} title={STATES[current.state].hint}>
                {STATES[current.state].label}
              </Chip>
            </>
          }
          actions={
            current.state !== 'index' && (
              <>
                {current.state === 'pinned' ? (
                  <IconButton label="移入归档索引" onClick={() => setIndex(current.file, 'archived')}>
                    <Archive size={15} />
                  </IconButton>
                ) : (
                  <IconButton label="加入常驻索引" onClick={() => setIndex(current.file, 'pinned')}>
                    <Pin size={15} />
                  </IconButton>
                )}
                <IconButton label="删除这篇记忆" className="hover:!text-error" onClick={() => remove(current.file)}>
                  <Trash2 size={15} />
                </IconButton>
              </>
            )
          }
        />
      ) : (
        <div className="grid min-w-0 place-items-center rounded-2xl bg-surface-low p-6 text-center text-xs text-muted">
          <div className="space-y-3">
            <p>从左边选一篇查看或编辑</p>
            <Button onClick={() => setCreating(true)}>
              <Plus size={14} />
              新建记忆
            </Button>
            {data && <p className="selectable font-mono text-[11px]">{data.dir}</p>}
          </div>
        </div>
      )}
      {creating && (
        <NewMemoryDialog
          onClose={() => setCreating(false)}
          onCreated={(file) => {
            setCreating(false);
            setSelected(file);
          }}
        />
      )}
    </div>
  );
}
