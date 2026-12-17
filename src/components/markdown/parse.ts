/** 常见 Markdown 的解析结果。只产出数据，由组件渲染成 React 节点，全程不拼 HTML。 */
export type Inline =
  | { type: 'text'; text: string }
  | { type: 'code'; text: string }
  | { type: 'strong' | 'em' | 'del'; children: Inline[] }
  | { type: 'link'; href: string; children: Inline[] }
  /** `[[name]]`：指向另一篇记忆 */
  | { type: 'wiki'; name: string; label: string };

export interface ListItem {
  /** 任务列表才有 */
  checked: boolean | null;
  blocks: Block[];
}

export type Block =
  | { type: 'heading'; level: number; children: Inline[] }
  | { type: 'paragraph'; children: Inline[] }
  | { type: 'code'; lang: string; text: string }
  | { type: 'quote'; blocks: Block[] }
  | { type: 'list'; ordered: boolean; start: number; items: ListItem[] }
  | { type: 'table'; head: Inline[][]; rows: Inline[][][] }
  | { type: 'rule' };

const MAX_DEPTH = 12;

/** 头部和正文分开：头部原样展示，不当正文渲染 */
export function splitFrontmatter(source: string): { header: string; body: string } {
  const m = /^---[ \t]*\r?\n([\s\S]*?)\r?\n---[ \t]*(?:\r?\n|$)/.exec(source);
  return m ? { header: m[1]!, body: source.slice(m[0].length) } : { header: '', body: source };
}

// 顺序就是优先级：代码最先，里面的符号不再解析。
// 不用后行断言：旧版 macOS 的 WebView 不认，整个应用会打不开
const INLINE =
  /(`+)([\s\S]*?[^`])\1(?!`)|\[\[([^\[\]|\n]+)(?:\|([^\[\]\n]+))?\]\]|!?\[((?:[^\[\]]|\[[^\[\]]*\])*)\]\(<?([^()\s<>]*(?:\([^()\s]*\)[^()\s<>]*)*)>?(?:\s+"[^"]*")?\)|\*\*(?=\S)([\s\S]*?\S)\*\*|__(?=\S)([\s\S]*?\S)__(?![A-Za-z0-9])|~~(?=\S)([\s\S]*?\S)~~|\*(?=[^\s*])([^*\n]*?[^\s*])\*|_(?=[^\s_])([^_\n]*?[^\s_])_(?![A-Za-z0-9_])|(https?:\/\/[^\s<>"'`，。；、！？（）「」【】]+)/g;

export function parseInline(source: string, depth = 0): Inline[] {
  if (depth > MAX_DEPTH) return [{ type: 'text', text: source }];
  const out: Inline[] = [];
  const nested = (text: string) => parseInline(text, depth + 1);
  let last = 0;
  for (const m of source.matchAll(INLINE)) {
    if (m.index > last) out.push({ type: 'text', text: unescapeText(source.slice(last, m.index)) });
    last = m.index + m[0].length;
    const [, ticks, code, wiki, alias, label, href, strong, strong2, del, em, em2, url] = m;
    if (em2 !== undefined && /\w/.test(source[m.index - 1] ?? '')) out.push({ type: 'text', text: m[0] });
    else if (ticks !== undefined) out.push({ type: 'code', text: code!.trim() });
    else if (wiki !== undefined) out.push({ type: 'wiki', name: wiki.trim(), label: (alias ?? wiki).trim() });
    else if (href !== undefined) out.push({ type: 'link', href, children: nested(label || href) });
    else if (strong !== undefined || strong2 !== undefined) out.push({ type: 'strong', children: nested((strong ?? strong2)!) });
    else if (del !== undefined) out.push({ type: 'del', children: nested(del) });
    else if (em !== undefined || em2 !== undefined) out.push({ type: 'em', children: nested((em ?? em2)!) });
    else if (url !== undefined) {
      // 句末标点和没配对的右括号不算网址的一部分
      const clean = url.replace(/[.,;:!?]+$/, '').replace(/\)+$/, (tail) => (url.includes('(') ? tail : ''));
      last -= url.length - clean.length;
      out.push({ type: 'link', href: clean, children: [{ type: 'text', text: clean }] });
    }
  }
  if (last < source.length) out.push({ type: 'text', text: unescapeText(source.slice(last)) });
  return out;
}

const unescapeText = (s: string) => s.replace(/\\([\\`*_{}[\]()#+\-.!|<>~])/g, '$1');

const FENCE = /^ {0,3}(`{3,}|~{3,})\s*([^\s`]*)[^`]*$/;
const HEADING = /^ {0,3}(#{1,6})\s+(.*?)\s*#*\s*$/;
const RULE = /^ {0,3}(?:(?:-\s*){3,}|(?:\*\s*){3,}|(?:_\s*){3,})$/;
const QUOTE = /^ {0,3}>\s?/;
const ITEM = /^(\s*)([-*+]|\d{1,9}[.)])(\s+)(.*)$/;
const TABLE_RULE = /^\s*\|?\s*:?-+:?\s*(?:\|\s*:?-+:?\s*)*\|?\s*$/;

const indentOf = (line: string) => /^\s*/.exec(line)![0].replace(/\t/g, '    ').length;

/** 竖线分列；代码里的和转义过的竖线不算 */
function cells(line: string): string[] {
  const out: string[] = [];
  let cell = '';
  let code = false;
  const trimmed = line.trim().replace(/^\|/, '');
  const text = trimmed.endsWith('|') && !trimmed.endsWith('\\|') ? trimmed.slice(0, -1) : trimmed;
  for (let i = 0; i < text.length; i++) {
    const c = text[i]!;
    if (c === '\\' && text[i + 1] === '|') {
      cell += '|';
      i++;
    } else if (c === '|' && !code) {
      out.push(cell.trim());
      cell = '';
    } else {
      if (c === '`') code = !code;
      cell += c;
    }
  }
  return [...out, cell.trim()];
}

const isTable = (lines: string[], i: number) => lines[i]!.includes('|') && i + 1 < lines.length && lines[i + 1]!.includes('-') && lines[i + 1]!.includes('|') && TABLE_RULE.test(lines[i + 1]!);

export function parseBlocks(source: string, depth = 0): Block[] {
  const lines = source.replace(/\r\n?/g, '\n').split('\n');
  if (depth > MAX_DEPTH) return [{ type: 'paragraph', children: [{ type: 'text', text: source }] }];
  const out: Block[] = [];
  const startsBlock = (i: number) => {
    const line = lines[i]!;
    return FENCE.test(line) || HEADING.test(line) || RULE.test(line) || QUOTE.test(line) || ITEM.test(line) || isTable(lines, i);
  };
  let i = 0;
  while (i < lines.length) {
    const line = lines[i]!;
    if (!line.trim()) {
      i++;
      continue;
    }
    const fence = FENCE.exec(line);
    if (fence) {
      const close = new RegExp(`^ {0,3}${fence[1]![0]}{${fence[1]!.length},}\\s*$`);
      const body: string[] = [];
      for (i++; i < lines.length && !close.test(lines[i]!); i++) body.push(lines[i]!);
      i++;
      out.push({ type: 'code', lang: fence[2]!, text: body.join('\n') });
      continue;
    }
    const heading = HEADING.exec(line);
    if (heading) {
      out.push({ type: 'heading', level: heading[1]!.length, children: parseInline(heading[2]!) });
      i++;
      continue;
    }
    if (RULE.test(line)) {
      out.push({ type: 'rule' });
      i++;
      continue;
    }
    if (QUOTE.test(line)) {
      const body: string[] = [];
      for (; i < lines.length && QUOTE.test(lines[i]!); i++) body.push(lines[i]!.replace(QUOTE, ''));
      out.push({ type: 'quote', blocks: parseBlocks(body.join('\n'), depth + 1) });
      continue;
    }
    if (isTable(lines, i)) {
      const head = cells(line);
      const rows: string[][] = [];
      for (i += 2; i < lines.length && lines[i]!.trim() && lines[i]!.includes('|'); i++) rows.push(cells(lines[i]!));
      out.push({ type: 'table', head: head.map((c) => parseInline(c)), rows: rows.map((r) => head.map((_, n) => parseInline(r[n] ?? ''))) });
      continue;
    }
    const first = ITEM.exec(line);
    if (first) {
      const base = indentOf(line);
      const ordered = /\d/.test(first[2]!);
      const items: ListItem[] = [];
      while (i < lines.length) {
        const m = ITEM.exec(lines[i]!);
        if (!m || indentOf(lines[i]!) > base + 1 || indentOf(lines[i]!) < base || /\d/.test(m[2]!) !== ordered || RULE.test(lines[i]!)) break;
        // 缩进更深的、以及空行后仍然缩进的，都算这一条的内容
        const body = [m[4]!];
        const inner = base + m[2]!.length + 1;
        for (i++; i < lines.length; i++) {
          const next = lines[i]!;
          if (!next.trim()) {
            const after = lines.slice(i + 1).find((l) => l.trim());
            if (after === undefined || indentOf(after) <= base) break;
            body.push('');
          } else if (indentOf(next) > base) {
            body.push(next.slice(Math.min(inner, /^\s*/.exec(next)![0].length)));
          } else if (startsBlock(i)) {
            break;
          } else {
            body.push(next);
          }
        }
        while (i < lines.length && !lines[i]!.trim() && ITEM.test(lines[i + 1] ?? '') && indentOf(lines[i + 1]!) === base) i++;
        const task = /^\[([ xX])\]\s+/.exec(body[0]!);
        if (task) body[0] = body[0]!.slice(task[0].length);
        items.push({ checked: task ? task[1] !== ' ' : null, blocks: parseBlocks(body.join('\n'), depth + 1) });
      }
      out.push({ type: 'list', ordered, start: ordered ? parseInt(first[2]!, 10) : 1, items });
      continue;
    }
    const body = [line.trim()];
    for (i++; i < lines.length && lines[i]!.trim() && !startsBlock(i); i++) body.push(lines[i]!.trim());
    out.push({ type: 'paragraph', children: parseInline(body.join('\n')) });
  }
  return out;
}
