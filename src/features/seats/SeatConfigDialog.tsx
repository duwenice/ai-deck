import { useEffect, useState } from 'react';

import { Button, Dialog, Field, Input, Notice } from '@/components/ui';
import { useShared } from '@/lib/context';
import { errorText, useQuery } from '@/lib/ipc';

import { loadSeatConfig, previewUpdateSeatConfig, renameSeat, type SeatView } from './api';

export function SeatConfigDialog({ view, onClose, onDone }: { view: SeatView; onClose: () => void; onDone: () => void }) {
  const { agent, confirmPlan } = useShared();
  const target = { agent: view.seat.agent, seat: view.seat.id };
  const { data, error } = useQuery(`seat-config:${view.seat.agent}:${view.seat.id}`, () => loadSeatConfig(target));
  const [model, setModel] = useState('');
  const [proxy, setProxy] = useState('');
  const [initialized, setInitialized] = useState(false);

  useEffect(() => {
    if (!data || initialized) return;
    setModel(data.model ?? '');
    setProxy(data.proxy ?? '');
    setInitialized(true);
  }, [data, initialized]);

  const submit = async () => {
    const nextModel = model.trim() || null;
    const nextProxy = data?.supports_proxy ? proxy.trim() || null : null;
    if (await confirmPlan(() => previewUpdateSeatConfig(target, nextModel, nextProxy))) {
      onDone();
      onClose();
    }
  };

  const title = view.seat.builtin ? `${agent(view.seat.agent).name} 默认配置` : `${agent(view.seat.agent).name} · ${view.seat.name}`;

  return (
    <Dialog
      title={title}
      onClose={onClose}
      footer={
        <>
          <Button variant="text" onClick={onClose}>
            取消
          </Button>
          <Button variant="filled" disabled={!data} onClick={() => void submit()}>
            预览并保存
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        {error && <Notice tone="error">{error}</Notice>}
        {data && (
          <>
            <Field label="默认模型" hint="留空表示跟随官方默认模型；也可以直接点下方常用预设">
              <Input value={model} placeholder="例如 gpt-6.3-astra" onChange={(e) => setModel(e.target.value)} />
            </Field>
            {data.model_presets.length > 0 && (
              <div className="flex flex-wrap gap-1.5">
                {data.model_presets.map((preset) => (
                  <button
                    key={preset}
                    type="button"
                    onClick={() => setModel(preset)}
                    className={`rounded-full px-2.5 py-1 font-mono text-[11px] transition ${
                      model.trim() === preset ? 'bg-primary-container font-medium text-on-primary-container' : 'bg-surface-low text-muted hover:text-on-surface'
                    }`}
                  >
                    {preset}
                  </button>
                ))}
                {model.trim() && (
                  <button type="button" onClick={() => setModel('')} className="rounded-full bg-surface-low px-2.5 py-1 text-[11px] text-muted hover:text-on-surface">
                    清空（跟随默认）
                  </button>
                )}
              </div>
            )}
            {data.supports_proxy && (
              <Field label="HTTP / HTTPS 代理" hint="会同步写入 settings.json 的 HTTPS_PROXY 与 HTTP_PROXY；留空表示直连（不走代理）">
                <Input value={proxy} placeholder="http://127.0.0.1:7890" onChange={(e) => setProxy(e.target.value)} />
              </Field>
            )}
          </>
        )}
      </div>
    </Dialog>
  );
}

export function RenameSeatDialog({ view, onClose, onDone }: { view: SeatView; onClose: () => void; onDone: () => void }) {
  const { toast } = useShared();
  const [name, setName] = useState(view.seat.name);
  const [busy, setBusy] = useState(false);

  const submit = async () => {
    setBusy(true);
    try {
      await renameSeat({ agent: view.seat.agent, seat: view.seat.id }, name.trim());
      toast('已重命名');
      onDone();
      onClose();
    } catch (e) {
      toast(errorText(e), true);
    }
    setBusy(false);
  };

  return (
    <Dialog
      title="重命名账号"
      onClose={onClose}
      footer={
        <>
          <Button variant="text" onClick={onClose}>
            取消
          </Button>
          <Button variant="filled" disabled={!name.trim() || name.trim() === view.seat.name || busy} onClick={() => void submit()}>
            保存
          </Button>
        </>
      }
    >
      <Field label="显示名称" hint={`仅修改 ai-deck 里的展示名称，目录 ${view.dir} 不变`}>
        <Input value={name} placeholder="工作号 / 备用号" onChange={(e) => setName(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && name.trim() && void submit()} />
      </Field>
    </Dialog>
  );
}
