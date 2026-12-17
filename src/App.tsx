import { Blocks, BookText, Gauge, LayoutDashboard, Moon, Settings, Sparkles, Sun, SunMoon, Users, Workflow, type LucideIcon } from 'lucide-react';
import { Component, useEffect, type ReactNode } from 'react';

import logo from '@/assets/logo.png';
import { Button } from '@/components/ui';
import { DashboardPage } from '@/features/dashboard';
import { McpPage } from '@/features/mcp';
import { MemoryPage } from '@/features/memory';
import { QuotaPage } from '@/features/quota/QuotaPage';
import { SeatsPage } from '@/features/seats';
import { SettingsPage } from '@/features/settings';
import { SkillsPage } from '@/features/skills';
import { WorkflowsPage } from '@/features/workflows';
import { SharedProvider, useShared } from '@/lib/context';
import { NavigationProvider, PAGE_IDS, useNavigation, type PageId } from '@/lib/navigation';
import { useTheme, type ThemeMode } from '@/lib/theme';

const PAGES: Record<PageId, { label: string; icon: LucideIcon; view: () => ReactNode }> = {
  dashboard: { label: '仪表盘', icon: LayoutDashboard, view: () => <DashboardPage /> },
  quota: { label: '额度', icon: Gauge, view: () => <QuotaPage /> },
  seats: { label: '账号', icon: Users, view: () => <SeatsPage /> },
  mcp: { label: 'MCP', icon: Blocks, view: () => <McpPage /> },
  skills: { label: 'Skills', icon: Sparkles, view: () => <SkillsPage /> },
  workflows: { label: '工作流', icon: Workflow, view: () => <WorkflowsPage /> },
  memory: { label: '记忆', icon: BookText, view: () => <MemoryPage /> },
  settings: { label: '设置', icon: Settings, view: () => <SettingsPage /> },
};

const THEMES: Record<ThemeMode, { next: ThemeMode; icon: LucideIcon; label: string }> = {
  system: { next: 'light', icon: SunMoon, label: '跟随系统' },
  light: { next: 'dark', icon: Sun, label: '浅色' },
  dark: { next: 'system', icon: Moon, label: '深色' },
};

/** 单个页面出错只影响自己，导航和其它页面照常可用 */
class Boundary extends Component<{ children: ReactNode }, { error?: Error }> {
  state: { error?: Error } = {};
  static getDerivedStateFromError = (error: Error) => ({ error });
  render() {
    if (!this.state.error) return this.props.children;
    return (
      <div className="grid h-full place-items-center">
        <div className="space-y-3 text-center">
          <p className="selectable text-error">这个页面出错了：{this.state.error.message}</p>
          <Button onClick={() => this.setState({ error: undefined })}>重试</Button>
        </div>
      </div>
    );
  }
}

/** ⌘1–7 切页、⌘R 刷新、⌘F 聚焦搜索。弹窗开着时不响应，免得背后的页面被换掉 */
function useShortcuts() {
  const { go } = useNavigation();
  const { scan, startScan } = useShared();
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!e.metaKey || e.ctrlKey || e.altKey || e.shiftKey) return;
      const page = PAGE_IDS[Number(e.key) - 1];
      const search = e.key === 'f' ? document.querySelector<HTMLInputElement>('[data-page-search]') : null;
      if (!page && !search && e.key !== 'r') return;
      e.preventDefault();
      if (document.querySelector('dialog[open]')) return;
      if (page) go(page);
      else if (search) search.select();
      else if (!scan) startScan();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [go, scan, startScan]);
}

function Sidebar() {
  const { page, go } = useNavigation();
  const [mode, setMode] = useTheme();
  const theme = THEMES[mode];
  return (
    <nav data-tauri-drag-region aria-label="主导航" className="flex w-[176px] shrink-0 flex-col gap-0.5 bg-surface-low px-3 pb-3 pt-11">
      <div data-tauri-drag-region className="mb-4 flex items-center gap-2.5 px-2">
        <img src={logo} alt="" draggable={false} className="pointer-events-none size-8" />
        <span className="pointer-events-none text-[15px] font-semibold tracking-tight">ai-deck</span>
      </div>
      {PAGE_IDS.map((id, i) => {
        const { label, icon: Icon } = PAGES[id];
        const active = id === page;
        return (
          <button
            key={id}
            type="button"
            title={`${label}（⌘${i + 1}）`}
            aria-current={active ? 'page' : undefined}
            onClick={() => go(id)}
            className={`flex h-9 items-center gap-3 rounded-full px-3.5 text-[13px] transition ${
              active ? 'bg-secondary-container font-semibold text-on-secondary-container' : 'text-muted hover:bg-surface-high hover:text-on-surface'
            }`}
          >
            <Icon size={17} strokeWidth={active ? 2.3 : 1.9} className="shrink-0" />
            {label}
          </button>
        );
      })}
      <button
        type="button"
        aria-label={`主题：${theme.label}，点击切换`}
        onClick={() => setMode(theme.next)}
        className="mt-auto flex h-9 items-center gap-3 rounded-full px-3.5 text-xs text-muted transition hover:bg-surface-high hover:text-on-surface"
      >
        <theme.icon size={16} className="shrink-0" />
        {theme.label}
      </button>
    </nav>
  );
}

function Shell() {
  const { page } = useNavigation();
  useShortcuts();
  return (
    <div className="flex h-full">
      <Sidebar />
      <main className="min-w-0 flex-1">
        <Boundary key={page}>{PAGES[page].view()}</Boundary>
      </main>
    </div>
  );
}

export function App() {
  return (
    <SharedProvider>
      <NavigationProvider>
        <Shell />
      </NavigationProvider>
    </SharedProvider>
  );
}
