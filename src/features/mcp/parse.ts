import type { McpDefinition, Transport } from './api';

export const toLines = (pairs: [string, string][], sep: string) => pairs.map(([k, v]) => `${k}${sep}${v}`).join('\n');

export function fromLines(text: string, sep: string): [string, string][] {
  return text
    .split('\n')
    .map((l) => l.trim())
    .filter(Boolean)
    .map((l) => {
      const i = l.indexOf(sep);
      return i < 0 ? [l, ''] : [l.slice(0, i).trim(), l.slice(i + sep.length).trim()];
    });
}

const strings = (v: unknown): [string, string][] => (v && typeof v === 'object' ? Object.entries(v).map(([k, x]) => [k, String(x)]) : []);

/** 认官方文档里常见的 JSON 片段：带或不带 mcpServers 外壳，带或不带名字 */
export function parseSnippet(text: string): { name?: string; def: McpDefinition } {
  let node = JSON.parse(text) as Record<string, unknown>;
  let name: string | undefined;
  if (node.mcpServers && typeof node.mcpServers === 'object') node = node.mcpServers as Record<string, unknown>;
  if (!('command' in node) && !('url' in node)) {
    const first = Object.entries(node)[0];
    if (!first || typeof first[1] !== 'object' || first[1] === null) throw new Error('没有找到 command 或 url');
    name = first[0];
    node = first[1] as Record<string, unknown>;
  }
  const url = String(node.url ?? '');
  const type = String(node.type ?? (url ? 'http' : 'stdio'));
  if (!['stdio', 'http', 'sse'].includes(type)) throw new Error(`不支持的类型：${type}`);
  return {
    name,
    def: {
      transport: type as Transport,
      command: String(node.command ?? ''),
      args: Array.isArray(node.args) ? node.args.map(String) : [],
      env: strings(node.env),
      url,
      headers: strings(node.headers),
    },
  };
}
