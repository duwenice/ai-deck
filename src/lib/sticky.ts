import { useRef } from 'react';

/**
 * 按状态筛选时拨动开关，这一条就不再符合条件了，但立刻消失会让人以为点错了。
 * 所以筛选条件不变时，已经显示的先留着，换了条件再重新筛。
 */
export function useStickyFilter<T>(rows: T[], id: (row: T) => string, match: (row: T) => boolean, criteria: string): T[] {
  const shown = useRef<{ criteria: string; ids: Set<string> }>({ criteria: '', ids: new Set() });
  if (shown.current.criteria !== criteria) shown.current = { criteria, ids: new Set() };
  const { ids } = shown.current;
  const visible = rows.filter((row) => ids.has(id(row)) || match(row));
  for (const row of visible) ids.add(id(row));
  return visible;
}
