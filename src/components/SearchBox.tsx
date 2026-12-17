import { Search } from 'lucide-react';

import { Input } from './ui';

/** `⌘F` 会聚焦当前页的这个输入框 */
export function SearchBox({ value, onChange, label, className = 'w-40' }: { value: string; onChange: (v: string) => void; label: string; className?: string }) {
  return (
    <div className={`relative ${className}`}>
      <Search size={14} className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-muted" />
      <Input
        data-page-search
        aria-label={label}
        placeholder="搜索"
        className="pl-8"
        value={value}
        onChange={(e) => onChange(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === 'Escape' && value) onChange('');
        }}
      />
    </div>
  );
}
