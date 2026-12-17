import { listen } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';

import { Confirm } from '@/components/ui';

export type PageId = 'dashboard' | 'quota' | 'seats' | 'mcp' | 'skills' | 'workflows' | 'memory' | 'settings';

export const PAGE_IDS: PageId[] = ['dashboard', 'quota', 'seats', 'mcp', 'skills', 'workflows', 'memory', 'settings'];

/** 各页「选中哪个 Agent」的「全部」 */
export const ALL = '*';

interface Navigation {
  page: PageId;
  go: (page: PageId) => void;
  /** 有没保存的内容时先问一句，确认放弃后才执行 */
  leave: (action: () => void) => void;
  setDirty: (dirty: boolean) => void;
  /** 用户每确认放弃一次就 +1，编辑器据此丢掉草稿 */
  discards: number;
  views: Record<string, unknown>;
  setView: (key: string, value: unknown) => void;
}

const Context = createContext<Navigation | null>(null);

export const useNavigation = () => {
  const v = useContext(Context);
  if (!v) throw new Error('缺少 NavigationProvider');
  return v;
};

/** 筛选、搜索、选中项存在页面外面，切走再回来还在 */
export function useViewState<T>(key: string, initial: T) {
  const { views, setView } = useNavigation();
  const set = useCallback((value: T) => setView(key, value), [key, setView]);
  return [key in views ? (views[key] as T) : initial, set] as const;
}

const isPage = (id: string | undefined): id is PageId => PAGE_IDS.includes(id as PageId);

/** 浮窗新开主窗口时，目的地写在地址里，例如 `#quota/claude` */
function initial(): { page: PageId; views: Record<string, unknown> } {
  const [page, agent] = location.hash.slice(1).split('/');
  if (!isPage(page)) return { page: 'dashboard', views: {} };
  return { page, views: agent ? { [`${page}.agent`]: agent } : {} };
}

export function NavigationProvider({ children }: { children: ReactNode }) {
  const [start] = useState(initial);
  const [page, setPage] = useState<PageId>(start.page);
  const [views, setViews] = useState(start.views);
  const [dirty, setDirty] = useState(false);
  const [discards, setDiscards] = useState(0);
  const [asking, setAsking] = useState<{ action: () => void } | null>(null);
  const unsaved = useRef(false);
  unsaved.current = dirty;

  const leave = useCallback((action: () => void) => {
    if (unsaved.current) setAsking({ action });
    else action();
  }, []);
  const setView = useCallback((key: string, value: unknown) => setViews((v) => ({ ...v, [key]: value })), []);
  const go = useCallback((next: PageId) => leave(() => setPage(next)), [leave]);

  useEffect(() => {
    const subscription = listen<{ page: string; agent: string | null }>('navigate', ({ payload }) => {
      const next = payload.page;
      if (!isPage(next)) return;
      leave(() => {
        if (payload.agent) setView(`${next}.agent`, payload.agent);
        setPage(next);
      });
    });
    return () => void subscription.then((off) => off());
  }, [leave, setView]);

  // 关窗会销毁整个页面，草稿跟着没了，所以也要先问
  useEffect(() => {
    if (!dirty) return;
    const current = getCurrentWindow();
    const subscription = current.onCloseRequested((e) => {
      e.preventDefault();
      leave(() => void current.destroy());
    });
    return () => void subscription.then((off) => off());
  }, [dirty, leave]);

  const value = useMemo(() => ({ page, go, leave, setDirty, discards, views, setView }), [page, go, leave, discards, views, setView]);
  return (
    <Context value={value}>
      {children}
      {asking && (
        <Confirm
          title="放弃没保存的修改？"
          action="放弃修改"
          cancel="继续编辑"
          onClose={() => setAsking(null)}
          onConfirm={() => {
            unsaved.current = false;
            setDirty(false);
            setDiscards((n) => n + 1);
            asking.action();
          }}
        >
          你编辑的内容还没有保存，离开后就找不回来了。
        </Confirm>
      )}
    </Context>
  );
}
