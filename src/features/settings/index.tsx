import { Activity, CircleCheck, Gauge, History, Plus, RotateCcw, SlidersHorizontal } from 'lucide-react';
import { useEffect, useState } from 'react';

import { Button, Card, CardTitle, Chip, Dialog, Disclosure, Empty, Field, IconButton, Input, Notice, Page, Segmented, Switch, Tip } from '@/components/ui';
import { loadStatusline, previewStatusline } from '@/features/dashboard/api';
import { useShared } from '@/lib/context';
import { clock } from '@/lib/format';
import { errorText, useQuery } from '@/lib/ipc';
import { useViewState } from '@/lib/navigation';

import {
  loadAutostart,
  loadBackups,
  loadHealth,
  loadPrices,
  loadSettings,
  previewFix,
  previewRestore,
  removePrice,
  savePrice,
  saveSettings,
  setAutostart,
  type BackupCategory,
  type Price,
  type Settings,
  type SettingsView,
  type TrayDisplay,
} from './api';

function Row({ label, hint, title, children }: { label: React.ReactNode; hint?: string; title?: string; children?: React.ReactNode }) {
  return (
    <div className="flex min-h-11 items-center gap-4 border-t border-outline/40 py-2 first:border-t-0">
      <div className="min-w-0 flex-1" title={title}>
        <div className="flex items-center gap-1">{label}</div>
        {hint && <div className="selectable text-[11px] text-muted">{hint}</div>}
      </div>
      {children}
    </div>
  );
}

const trayKey = (t: TrayDisplay) => (t.kind === 'quota' ? `${t.agent}/${t.window}` : t.kind);

type Save = (patch: Partial<Settings>) => Promise<void>;

function AutostartRow() {
  const { toast } = useShared();
  const { data, reload } = useQuery('autostart', loadAutostart);
  if (!data) return null;
  const set = (enabled: boolean) => void setAutostart(enabled).catch((e) => toast(errorText(e), true)).then(reload);
  const hint = !data.supported ? '开发模式下不能设置' : data.stale ? '指向的是另一个位置的 ai-deck，请更新' : '登录后静默常驻菜单栏，不弹出主窗口';
  return (
    <Row label="开机自动启动" hint={hint} title={data.file}>
      {data.stale && data.supported && <Button onClick={() => set(true)}>更新</Button>}
      <Switch label="开机自动启动" checked={data.enabled} disabled={!data.supported && !data.enabled} onChange={set} />
    </Row>
  );
}

function General({ data, save }: { data: SettingsView; save: Save }) {
  const [dir, setDir] = useState('');
  useEffect(() => setDir(data.settings.working_dir), [data]);
  return (
    <Card>
      <CardTitle icon={<SlidersHorizontal size={16} />}>通用</CardTitle>
      <Row label="终端">
        <Segmented label="终端" value={data.settings.terminal} onChange={(terminal) => void save({ terminal })} options={data.terminals.map((t) => ({ value: t, label: t }))} />
      </Row>
      <Row label="新会话的启动目录">
        <Input
          aria-label="新会话的启动目录"
          className="max-w-64"
          value={dir}
          onChange={(e) => setDir(e.target.value)}
          onBlur={() => dir !== data.settings.working_dir && void save({ working_dir: dir })}
          onKeyDown={(e) => e.key === 'Enter' && e.currentTarget.blur()}
        />
      </Row>
      <Row label="后台刷新间隔">
        <Segmented
          label="后台刷新间隔"
          value={String(data.settings.refresh_minutes)}
          onChange={(v) => void save({ refresh_minutes: Number(v) })}
          options={['1', '5', '15', '30'].map((v) => ({ value: v, label: `${v} 分钟` }))}
        />
      </Row>
      <AutostartRow />
      <Row label="菜单栏图标旁显示" hint="控制顶部菜单栏图标右侧的实时数字，默认仅显示图标">
        <select
          aria-label="菜单栏图标旁显示"
          value={trayKey(data.settings.tray_display)}
          onChange={(e) => {
            const picked = data.tray_options.find((o) => trayKey(o.value) === e.target.value);
            if (picked) void save({ tray_display: picked.value });
          }}
          className="h-8 min-w-44 rounded-xl border border-outline/80 bg-surface px-3 text-xs font-medium outline-none transition focus:border-primary"
        >
          {data.tray_options.map((o) => (
            <option key={trayKey(o.value)} value={trayKey(o.value)}>
              {o.label}
            </option>
          ))}
        </select>
      </Row>
      <Row
        label={
          <>
            数据保存在 <Tip align="left">只保存用量统计、MCP 配置和操作备份，不保存对话内容和登录凭证，也不会上传。备份里有改动前的原文，包括记忆和 MCP 里写的密钥。</Tip>
          </>
        }
      >
        <span className="selectable truncate text-[11px] text-muted">{data.data_dir}</span>
      </Row>
    </Card>
  );
}

function QuotaSource({ data: settings, save }: { data: SettingsView; save: Save }) {
  const { revision, confirmPlan } = useShared();
  const { data } = useQuery(`statusline:${revision}`, loadStatusline);
  if (!data) return null;
  const blocked = !data.exists ? '需要先在 Claude 里设置终端状态栏' : !data.supported ? '暂时无法识别你的状态栏脚本，不能自动开启' : undefined;
  return (
    <Card>
      <CardTitle icon={<Gauge size={16} />}>实时额度同步</CardTitle>
      <Row
        label={
          <>
            Claude Code {data.enabled && <Chip tone={data.outdated ? 'warn' : 'ok'}>{data.outdated ? '有新版' : '已开启'}</Chip>}
          </>
        }
        hint={(!data.enabled && blocked) || '开启后，每次 Claude 回复都会把当前额度实时同步给 ai-deck（纯本地、不联网）；不开启则每 1–2 小时才更新一次'} title={data.script}
      >
        {data.outdated && (
          <Button variant="filled" disabled={blocked !== undefined} onClick={() => void confirmPlan(() => previewStatusline(true))}>
            更新
          </Button>
        )}
        <Button variant={data.enabled ? 'tonal' : 'filled'} disabled={!data.enabled && blocked !== undefined} onClick={() => void confirmPlan(() => previewStatusline(!data.enabled))}>
          {data.enabled ? '关闭' : '开启'}
        </Button>
      </Row>
      <Row label="Codex" hint="从本机会话记录里读取，不用设置" />
      <Row label="Antigravity" hint="仅通过官方命令 agy usage 查询额度，其余功能全部纯本地。每次查询会在 ~/.gemini/antigravity-cli/log 留一个小日志。本机半小时没用过时，自动查询会放慢到 30 分钟一次。选「仅手动」后，只在点额度卡片上的刷新按钮时查询">
        <Segmented
          label="Antigravity 额度查询方式"
          value={settings.settings.agy_quota_mode}
          onChange={(agy_quota_mode) => void save({ agy_quota_mode })}
          options={[
            { value: 'auto', label: '每 10 分钟自动' },
            { value: 'manual', label: '仅手动' },
          ]}
        />
      </Row>
    </Card>
  );
}

function Health() {
  const { revision, confirmPlan } = useShared();
  const { data } = useQuery(`health:${revision}`, loadHealth);
  return (
    <Card>
      <CardTitle icon={<Activity size={16} />}>环境检查</CardTitle>
      {data?.issues.length === 0 && (
        <div className="flex items-center gap-2 text-xs text-ok">
          <CircleCheck size={15} />
          一切正常
        </div>
      )}
      <div className="space-y-2">
        {data?.issues.map((i) => (
          <Notice key={i.title} tone={i.level} action={i.fix && <Button onClick={() => void confirmPlan(() => previewFix(i.fix!))}>修复</Button>}>
            <div className="font-semibold">{i.title}</div>
            <div className="line-clamp-2" title={i.detail}>
              {i.detail}
            </div>
          </Notice>
        ))}
      </div>
    </Card>
  );
}

const CATEGORIES: { value: BackupCategory | 'all'; label: string }[] = [
  { value: 'all', label: '全部' },
  { value: 'memory', label: '记忆' },
  { value: 'mcp', label: 'MCP' },
  { value: 'skill', label: 'Skills' },
  { value: 'workflow', label: '工作流' },
  { value: 'other', label: '其它' },
];

function Backups() {
  const { revision, confirmPlan } = useShared();
  const { data } = useQuery(`backups:${revision}`, loadBackups);
  const [category, setCategory] = useViewState<BackupCategory | 'all'>('settings.category', 'all');
  const rows = data?.filter((b) => category === 'all' || b.category === category);
  return (
    <Card>
      <CardTitle icon={<History size={16} />} extra={<Segmented label="操作类型" value={category} onChange={setCategory} options={CATEGORIES} />}>
        操作历史 <Tip align="left">保留最近 200 次，更早的会自动清理。</Tip>
      </CardTitle>
      {rows?.length === 0 && <Empty>还没有操作记录</Empty>}
      <div className="max-h-72 overflow-y-auto">
        {rows?.map((b) => (
          <Row key={b.id} label={b.title} hint={clock(b.created_at)} title={b.targets.join('\n')}>
            <Button onClick={() => void confirmPlan(() => previewRestore(b.id))}>撤销</Button>
          </Row>
        ))}
      </div>
    </Card>
  );
}

function PriceDialog({ initial, onClose, onSaved }: { initial?: Price; onClose: () => void; onSaved: () => void }) {
  const { toast } = useShared();
  const [id, setId] = useState(initial?.id ?? '');
  const [vendor, setVendor] = useState(initial?.vendor ?? 'OpenAI');
  const [input, setInput] = useState(String(initial?.input ?? 0));
  const [output, setOutput] = useState(String(initial?.output ?? 0));
  const [cacheRead, setCacheRead] = useState(String(initial?.cache_read ?? 0));
  const [cacheShort, setCacheShort] = useState(String(initial?.cache_write_short ?? 0));
  const [cacheLong, setCacheLong] = useState(String(initial?.cache_write_long ?? 0));
  const [busy, setBusy] = useState(false);

  const inN = Number(input);
  const outN = Number(output);
  const crN = Number(cacheRead);
  const csN = Number(cacheShort);
  const clN = Number(cacheLong);
  const valid =
    id.trim().length > 0 &&
    !/\s/.test(id.trim()) &&
    vendor.trim().length > 0 &&
    [inN, outN, crN, csN, clN].every((n) => Number.isFinite(n) && n >= 0);

  const submit = async () => {
    setBusy(true);
    try {
      await savePrice({
        id: id.trim(),
        vendor: vendor.trim(),
        input: inN,
        output: outN,
        cache_read: crN,
        cache_write_short: csN,
        cache_write_long: clN,
      });
      toast(`已保存 ${id.trim()} 单价`);
      onSaved();
      onClose();
    } catch (e) {
      toast(errorText(e), true);
    }
    setBusy(false);
  };

  return (
    <Dialog
      title={initial ? `覆盖 ${initial.id} 单价` : '添加自定义模型单价'}
      onClose={onClose}
      footer={
        <>
          <Button variant="text" onClick={onClose}>
            取消
          </Button>
          <Button variant="filled" disabled={!valid || busy} onClick={() => void submit()}>
            保存
          </Button>
        </>
      }
    >
      <div className="space-y-3">
        <div className="grid grid-cols-2 gap-3">
          <Field label="模型 ID" hint="例如 gpt-6.3-astra 或私有模型名">
            <Input value={id} disabled={Boolean(initial)} placeholder="model-id" onChange={(e) => setId(e.target.value)} />
          </Field>
          <Field label="厂商">
            <Input value={vendor} placeholder="OpenAI / Anthropic / Google" onChange={(e) => setVendor(e.target.value)} />
          </Field>
        </div>
        <div className="grid grid-cols-2 gap-3">
          <Field label="输入（$/1M）">
            <Input type="number" min="0" step="0.01" value={input} onChange={(e) => setInput(e.target.value)} />
          </Field>
          <Field label="输出（$/1M）">
            <Input type="number" min="0" step="0.01" value={output} onChange={(e) => setOutput(e.target.value)} />
          </Field>
          <Field label="缓存读（$/1M）">
            <Input type="number" min="0" step="0.01" value={cacheRead} onChange={(e) => setCacheRead(e.target.value)} />
          </Field>
          <Field label="缓存写·短（$/1M）">
            <Input type="number" min="0" step="0.01" value={cacheShort} onChange={(e) => setCacheShort(e.target.value)} />
          </Field>
          <Field label="缓存写·长（$/1M）">
            <Input type="number" min="0" step="0.01" value={cacheLong} onChange={(e) => setCacheLong(e.target.value)} />
          </Field>
        </div>
      </div>
    </Dialog>
  );
}

function Prices() {
  const { toast } = useShared();
  const { data, reload } = useQuery('prices', loadPrices);
  const [editing, setEditing] = useState<{ open: true; model?: Price } | null>(null);
  if (!data) return null;
  const reset = (id: string) =>
    void removePrice(id).then(
      () => {
        toast(`已恢复 ${id} 默认单价`);
        reload();
      },
      (e) => toast(errorText(e), true),
    );
  return (
    <Card>
      <Disclosure
        summary={
          <>
            <h2 className="text-[13px] font-semibold">参考单价</h2>
            <Tip align="left">取自各家公开价目页，用来估算费用。点击下方「添加自定义单价」或点任意模型行即可按模型覆盖，保存在数据目录的 pricing.json。</Tip>
          </>
        }
        extra={`${data.models.length} 个模型 · 核对于 ${data.checked_at}`}
      >
        <div className="mt-2 flex items-center justify-between gap-2">
          <p className="text-[11px] text-muted">美元 / 百万 Token（点击模型名可修改覆盖）</p>
          <Button onClick={() => setEditing({ open: true })}>
            <Plus size={13} />
            添加自定义单价
          </Button>
        </div>
        <div className="mt-1 max-h-80 overflow-auto">
          <table className="tabular w-full text-right text-xs">
            <thead className="sticky top-0 bg-surface-low text-[11px] text-muted">
              <tr>
                {['模型', '输入', '输出', '缓存读', '缓存写（短）', '缓存写（长）', ''].map((h, i) => (
                  <th key={h || 'op'} scope="col" className={`pb-2 font-medium ${i === 0 ? 'text-left' : 'pl-3'}`}>
                    {h}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {data.models.map((m) => (
                <tr key={m.id} className="border-t border-outline/40">
                  <td className="py-1.5 text-left">
                    <button type="button" className="selectable text-left hover:text-primary" onClick={() => setEditing({ open: true, model: m })}>
                      {m.id}
                    </button>
                    {m.custom && (
                      <span className="ml-1.5 inline-block">
                        <Chip tone="primary">自定义</Chip>
                      </span>
                    )}
                    {m.long && <span className="ml-2 text-[11px] text-muted">超 {m.long.over / 1000}K 输入：{m.long.input} / {m.long.output}</span>}
                    {m.note && !m.custom && <span className="ml-2 text-[11px] text-muted">{m.note}</span>}
                  </td>
                  {[m.input, m.output, m.cache_read, m.cache_write_short, m.cache_write_long].map((v, i) => (
                    <td key={i} className="pl-3">
                      {v}
                    </td>
                  ))}
                  <td className="pl-2">
                    {m.custom && (
                      <IconButton label={`恢复 ${m.id} 默认单价`} className="!size-6" onClick={() => reset(m.id)}>
                        <RotateCcw size={12} />
                      </IconButton>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </Disclosure>
      {editing && <PriceDialog initial={editing.model} onClose={() => setEditing(null)} onSaved={reload} />}
    </Card>
  );
}

export function SettingsPage() {
  const { toast } = useShared();
  const { data, reload } = useQuery('settings', loadSettings);
  const save: Save = (patch) => saveSettings({ ...data!.settings, ...patch }).catch((e) => toast(errorText(e), true)).then(reload);
  return (
    <Page title="设置">
      <div className="grid grid-cols-1 items-start gap-3 xl:grid-cols-2">
        <div className="space-y-3">
          {data && <General data={data} save={save} />}
          {data && <QuotaSource data={data} save={save} />}
          <Backups />
        </div>
        <div className="space-y-3">
          <Health />
          <Prices />
        </div>
      </div>
    </Page>
  );
}
