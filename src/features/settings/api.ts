import { call } from '@/lib/ipc';
import type { PlanView } from '@/lib/types';

/** 与后端的枚举一一对应 */
export type TrayDisplay =
  | { kind: 'icon' }
  | { kind: 'today_tokens' }
  | { kind: 'today_cost' }
  | { kind: 'primary_quota' }
  | { kind: 'quota'; agent: string; window: string };

export interface Settings {
  terminal: string;
  working_dir: string;
  refresh_minutes: number;
  tray_display: TrayDisplay;
  agy_quota_mode: 'auto' | 'manual';
  extra_instructions: string[];
}

export interface HealthIssue {
  level: 'warn' | 'error';
  title: string;
  detail: string;
  fix: string | null;
}

export type BackupCategory = 'memory' | 'mcp' | 'skill' | 'workflow' | 'other';

export interface Backup {
  id: string;
  category: BackupCategory;
  title: string;
  created_at: number;
  targets: string[];
  dir: string;
}

export interface Price {
  id: string;
  vendor: string;
  input: number;
  output: number;
  cache_read: number;
  cache_write_short: number;
  cache_write_long: number;
  long: { over: number; input: number; output: number } | null;
  note: string | null;
  custom?: boolean;
}

export interface CustomPrice {
  id: string;
  vendor: string;
  input: number;
  output: number;
  cache_read: number;
  cache_write_short: number;
  cache_write_long: number;
}

export interface SettingsView {
  settings: Settings;
  terminals: string[];
  /** 有额度数据的 Agent 才会出现在选项里 */
  tray_options: { value: TrayDisplay; label: string }[];
  data_dir: string;
}

export interface Autostart {
  enabled: boolean;
  /** 开着，但指向的是别的位置的应用 */
  stale: boolean;
  /** 只有打包好的应用才能开 */
  supported: boolean;
  file: string;
}

export const loadAutostart = () => call<Autostart>('autostart_status');
export const setAutostart = (enabled: boolean) => call<Autostart>('autostart_set', { enabled });
export const loadSettings = () => call<SettingsView>('settings_get');
export const saveSettings = (settings: Settings) => call<void>('settings_save', { settings });
export const loadHealth = () => call<{ issues: HealthIssue[] }>('health_check');
export const previewFix = (fix: string) => call<PlanView>('health_fix_preview', { fix });
export const loadBackups = () => call<Backup[]>('backup_list');
export const previewRestore = (id: string) => call<PlanView>('backup_restore_preview', { id });
export const loadPrices = () => call<{ checked_at: string; unit: string; models: Price[] }>('usage_prices');
export const savePrice = (price: CustomPrice) => call<void>('usage_price_save', { price });
export const removePrice = (id: string) => call<void>('usage_price_remove', { id });
