import { useMemo, type ReactNode } from 'react';

import { Disclosure } from '@/components/ui';
import { useShared } from '@/lib/context';
import { call, errorText } from '@/lib/ipc';

import { parseBlocks, splitFrontmatter, type Block, type Inline } from './parse';

export interface LinkResolver {
  /** 站内目标存在时返回跳转动作 */
  wiki?: (name: string) => (() => void) | undefined;
  file?: (href: string) => (() => void) | undefined;
}

const HEADINGS = ['text-lg', 'text-base', 'text-sm', 'text-[13px]', 'text-[13px]', 'text-[13px]'];

const LINK = 'cursor-pointer text-primary underline decoration-primary/40 underline-offset-2 hover:decoration-primary';

/** 安全预览：只渲染认得的写法，原始 HTML 当普通文字显示；链接一律拦下来，不让页面被带走 */
export function Markdown({ source, resolver }: { source: string; resolver?: LinkResolver }) {
  const { toast } = useShared();
  const { header, body } = useMemo(() => splitFrontmatter(source), [source]);
  const blocks = useMemo(() => parseBlocks(body), [body]);

  const link = (href: string, children: ReactNode, key: number) => {
    const external = /^https?:\/\//i.test(href);
    const action = external ? () => void call('open_external', { url: href }).catch((e) => toast(errorText(e), true)) : resolver?.file?.(href);
    if (!action) {
      return (
        <span key={key} title={`${href}（不能从这里打开）`} className="underline decoration-dotted underline-offset-2">
          {children}
        </span>
      );
    }
    return (
      <button key={key} type="button" title={external ? `用浏览器打开 ${href}` : href} onClick={action} className={`inline break-all text-left ${LINK}`}>
        {children}
      </button>
    );
  };

  const wiki = (name: string, label: string, key: number) => {
    const action = resolver?.wiki?.(name);
    return action ? (
      <button
        key={key}
        type="button"
        title={`打开 ${name}`}
        onClick={action}
        className="inline rounded-md bg-primary-container px-1.5 py-px text-left text-[0.92em] text-on-primary-container transition hover:brightness-95 dark:hover:brightness-110"
      >
        {label}
      </button>
    ) : (
      <span key={key} title="目标文件不存在" className="rounded-md border border-dashed border-outline px-1.5 text-[0.92em] text-muted">
        {label}
      </span>
    );
  };

  const inline = (nodes: Inline[]): ReactNode[] =>
    nodes.map((n, i) => {
      switch (n.type) {
        case 'text':
          return n.text;
        case 'code':
          return (
            <code key={i} className="break-words rounded-md bg-on-surface/8 px-1 py-px font-mono text-[0.9em]">
              {n.text}
            </code>
          );
        case 'strong':
          return <strong key={i}>{inline(n.children)}</strong>;
        case 'em':
          return <em key={i}>{inline(n.children)}</em>;
        case 'del':
          return <del key={i}>{inline(n.children)}</del>;
        case 'link':
          return link(n.href, inline(n.children), i);
        case 'wiki':
          return wiki(n.name, n.label, i);
      }
    });

  const block = (b: Block, i: number): ReactNode => {
    switch (b.type) {
      case 'heading': {
        const Tag = `h${Math.min(6, b.level + 1)}` as 'h2';
        return (
          <Tag key={i} className={`mt-5 font-semibold first:mt-0 ${HEADINGS[b.level - 1]}`}>
            {inline(b.children)}
          </Tag>
        );
      }
      case 'paragraph':
        return (
          <p key={i} className="whitespace-pre-line">
            {inline(b.children)}
          </p>
        );
      case 'code':
        return (
          <pre key={i} className="overflow-x-auto rounded-xl bg-on-surface/6 px-3.5 py-2.5 font-mono text-[11.5px] leading-relaxed">
            {b.text}
          </pre>
        );
      case 'quote':
        return (
          <blockquote key={i} className="space-y-2 border-l-[3px] border-outline pl-3 text-muted">
            {b.blocks.map(block)}
          </blockquote>
        );
      case 'list': {
        const Tag = b.ordered ? 'ol' : 'ul';
        return (
          <Tag key={i} start={b.ordered ? b.start : undefined} className={`space-y-1 pl-5 ${b.ordered ? 'list-decimal' : 'list-disc'}`}>
            {b.items.map((item, n) => (
              <li key={n} className={`space-y-1 marker:text-muted ${item.checked === null ? '' : 'list-none'}`}>
                {item.checked !== null && (
                  <input type="checkbox" checked={item.checked} readOnly disabled aria-label={item.checked ? '已完成' : '未完成'} className="float-left -ml-5 mt-1 accent-[var(--m-primary)]" />
                )}
                {item.blocks.map(block)}
              </li>
            ))}
          </Tag>
        );
      }
      case 'table':
        return (
          <div key={i} className="overflow-x-auto">
            <table className="w-full border-collapse text-left text-xs">
              <thead>
                <tr>
                  {b.head.map((c, n) => (
                    <th key={n} scope="col" className="border border-outline/60 bg-surface-mid px-2.5 py-1.5 font-semibold">
                      {inline(c)}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {b.rows.map((row, r) => (
                  <tr key={r}>
                    {row.map((c, n) => (
                      <td key={n} className="min-w-16 border border-outline/60 px-2.5 py-1.5 align-top">
                        {inline(c)}
                      </td>
                    ))}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        );
      case 'rule':
        return <hr key={i} className="border-outline/60" />;
    }
  };

  return (
    <div className="selectable space-y-2.5 break-words text-[13px] leading-relaxed">
      {header && (
        <Disclosure summary={<span className="text-[11px] text-muted">头部信息</span>}>
          <pre className="overflow-x-auto rounded-xl bg-on-surface/6 px-3.5 py-2.5 font-mono text-[11px] leading-relaxed text-muted">{header}</pre>
        </Disclosure>
      )}
      {blocks.map(block)}
    </div>
  );
}
