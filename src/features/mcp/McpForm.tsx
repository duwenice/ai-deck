import { ClipboardPaste, FileCode2 } from 'lucide-react';
import { useState } from 'react';

import { AgentBadge } from '@/components/AgentBadge';
import { Button, Dialog, Field, Input, Segmented, TextArea } from '@/components/ui';
import { useShared } from '@/lib/context';
import { errorText } from '@/lib/ipc';
import { seatKey } from '@/lib/types';

import { previewSave, saveTemplate, type McpDefinition, type McpTarget, type Transport } from './api';
import { fromLines, parseSnippet, toLines } from './parse';

export interface Draft {
  name: string;
  def: McpDefinition;
  selected: string[];
  editing: boolean;
}

export const EMPTY: McpDefinition = { transport: 'stdio', command: '', args: [], env: [], url: '', headers: [] };

export function McpForm({ draft, targets, onClose, onDone }: { draft: Draft; targets: McpTarget[]; onClose: () => void; onDone: () => void }) {
  const { applyPlan, toast } = useShared();
  const [name, setName] = useState(draft.name);
  const [transport, setTransport] = useState<Transport>(draft.def.transport);
  const [command, setCommand] = useState(draft.def.command);
  const [args, setArgs] = useState(draft.def.args.join('\n'));
  const [env, setEnv] = useState(toLines(draft.def.env, '='));
  const [url, setUrl] = useState(draft.def.url);
  const [headers, setHeaders] = useState(toLines(draft.def.headers, ': '));
  const [selected, setSelected] = useState(draft.selected);
  const [importOpen, setImportOpen] = useState(false);
  const [snippet, setSnippet] = useState('');
  const stdio = transport === 'stdio';

  const applySnippet = (raw: string) => {
    const { name: found, def } = parseSnippet(raw);
    if (found && !draft.editing) setName(found);
    setTransport(def.transport);
    setCommand(def.command);
    setArgs(def.args.join('\n'));
    setEnv(toLines(def.env, '='));
    setUrl(def.url);
    setHeaders(toLines(def.headers, ': '));
  };

  const paste = async () => {
    try {
      applySnippet(await navigator.clipboard.readText());
      toast('已从剪贴板解析并填入');
    } catch (e) {
      setImportOpen(true);
      toast(`无法直接读取剪贴板，请直接粘贴到上方 JSON 导入框（${errorText(e)}）`, true);
    }
  };

  const importSnippet = () => {
    try {
      applySnippet(snippet);
      setImportOpen(false);
      setSnippet('');
      toast('已解析并填入配置');
    } catch (e) {
      toast(`无法识别这段配置：${errorText(e)}`, true);
    }
  };

  const submit = async () => {
    const def: McpDefinition = {
      transport,
      command: stdio ? command.trim() : '',
      args: stdio ? args.split('\n').filter((l) => l.trim() !== '') : [],
      env: stdio ? fromLines(env, '=') : [],
      url: stdio ? '' : url.trim(),
      headers: stdio ? [] : fromLines(headers, ':'),
    };
    const chosen = targets.filter((t) => selected.includes(seatKey(t)));
    onClose();
    try {
      if (chosen.length > 0) {
        if (!(await applyPlan(() => previewSave(name, def, chosen)))) return;
      }
      await saveTemplate(name, def);
      if (chosen.length === 0) toast('已保存，打开对应 Agent 的开关即可使用');
      onDone();
    } catch (e) {
      toast(errorText(e), true);
    }
  };

  return (
    <Dialog
      title={draft.editing ? `编辑 ${draft.name}` : '新增 MCP'}
      onClose={onClose}
      footer={
        <>
          {!draft.editing && (
            <div className="mr-auto flex items-center gap-1">
              <Button variant="text" onClick={() => setImportOpen((v) => !v)}>
                <FileCode2 size={14} />
                {importOpen ? '收起 JSON' : '粘贴 JSON'}
              </Button>
              <Button variant="text" onClick={() => void paste()}>
                <ClipboardPaste size={14} />
                读剪贴板
              </Button>
            </div>
          )}
          <Button variant="text" onClick={onClose}>
            取消
          </Button>
          <Button variant="filled" disabled={!name || !(stdio ? command : url)} onClick={() => void submit()}>
            保存
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        {importOpen && !draft.editing && (
          <div className="space-y-2 rounded-2xl bg-surface-low p-3">
            <Field label="粘贴 MCP JSON 配置" hint='支持直接粘贴 Claude / Cursor / Codex 文档里的 {"mcpServers": {...}} 片段'>
              <TextArea
                value={snippet}
                onChange={setSnippet}
                rows={4}
                placeholder={'{\n  "mcpServers": {\n    "demo": { "command": "npx", "args": ["-y", "@scope/server"] }\n  }\n}'}
              />
            </Field>
            <div className="flex justify-end gap-2">
              <Button variant="text" onClick={() => setImportOpen(false)}>
                取消
              </Button>
              <Button variant="filled" disabled={!snippet.trim()} onClick={importSnippet}>
                解析并填入
              </Button>
            </div>
          </div>
        )}
        <div className="flex items-end gap-3">
          <div className="flex-1">
            <Field label="名称">
              <Input value={name} disabled={draft.editing} placeholder="my-server" onChange={(e) => setName(e.target.value.trim())} />
            </Field>
          </div>
          <Segmented
            label="连接方式"
            value={transport}
            onChange={setTransport}
            options={[
              { value: 'stdio', label: '本地命令', hint: 'stdio' },
              { value: 'http', label: 'HTTP' },
              { value: 'sse', label: 'SSE' },
            ]}
          />
        </div>
        {stdio ? (
          <>
            <Field label="命令">
              <Input value={command} placeholder="npx" onChange={(e) => setCommand(e.target.value)} />
            </Field>
            <Field label="参数" hint="一行一个">
              <TextArea value={args} onChange={setArgs} placeholder={'-y\n@scope/server'} />
            </Field>
            <Field label="环境变量" hint="一行一个，KEY=VALUE">
              <TextArea value={env} onChange={setEnv} placeholder="API_TOKEN=…" />
            </Field>
          </>
        ) : (
          <>
            <Field label="地址">
              <Input value={url} placeholder="https://example.com/mcp" onChange={(e) => setUrl(e.target.value)} />
            </Field>
            <Field label="请求头" hint="一行一个，Name: Value">
              <TextArea value={headers} onChange={setHeaders} placeholder="Authorization: Bearer …" />
            </Field>
          </>
        )}
        <fieldset>
          <legend className="mb-1.5 text-xs font-medium text-muted">启用到</legend>
          <div className="space-y-1">
            {targets.map((t) => {
              const key = seatKey(t);
              return (
                <label key={key} className="flex items-center gap-2.5 rounded-xl bg-surface-low px-3 py-2">
                  <input
                    type="checkbox"
                    className="size-4 accent-[var(--m-primary)]"
                    checked={selected.includes(key)}
                    onChange={(e) => setSelected((s) => (e.target.checked ? [...s, key] : s.filter((k) => k !== key)))}
                  />
                  <AgentBadge id={t.agent} />
                  {t.seat !== 'default' && <span className="text-xs text-muted">{t.seat_name}</span>}
                  {!t.transports.includes(transport) && <span className="ml-auto text-[11px] text-muted">会自动转换成它支持的方式</span>}
                </label>
              );
            })}
          </div>
        </fieldset>
      </div>
    </Dialog>
  );
}
