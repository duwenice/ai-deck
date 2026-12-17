import { call } from '@/lib/ipc';
import type { PlanView } from '@/lib/types';

export type Preset = 'today' | '7d' | '30d' | 'all';

/** 起止日期两头都算，同一天时按小时画 */
export interface DaySpan {
  from: string;
  to: string;
}

export type Range = Preset | { custom: DaySpan };

export interface Filter {
  agent: string | null;
  seat: string | null;
  range: Range;
}

export interface Sum {
  requests: number;
  input: number;
  cache_read: number;
  cache_write_short: number;
  cache_write_long: number;
  output: number;
  subagent_output: number;
  total: number;
  cost: number;
  unpriced: number;
}

export interface Group {
  agent: string;
  name: string;
  sum: Sum;
  priced: boolean;
}

/** 没有可靠计时样本时 tok_per_sec 为 null，界面显示「—」 */
export interface Speed {
  tok_per_sec: number | null;
  is_lower_bound: boolean;
  avg_duration_sec: number | null;
  timed_samples: number;
}

export interface ModelSpeed extends Speed {
  agent: string;
  model: string;
  requests: number;
}

export interface Dashboard {
  totals: Sum;
  sessions: number;
  hit_rate: number | null;
  granularity: 'hour' | 'day';
  /** models / speeds 的键是 `agent/model` */
  series: { key: string; models: Record<string, Sum>; speeds: Record<string, number> }[];
  speed: Speed;
  speeds: ModelSpeed[];
  models: Group[];
  agents: Group[];
  seats: Group[];
  first_day: string | null;
  last_scan: number | null;
  prices_checked_at: string;
}

export interface HeatDay {
  day: string;
  tokens: number;
  requests: number;
  cost: number;
}

export interface StatuslineStatus {
  script: string;
  exists: boolean;
  enabled: boolean;
  /** 装的是旧版同步代码，可以更新 */
  outdated: boolean;
  supported: boolean;
}

export const modelKey = (agent: string, model: string) => `${agent}/${model}`;

export const loadDashboard = (filter: Filter) => call<Dashboard>('usage_dashboard', { filter });
export const loadHeatmap = (agent: string | null) => call<HeatDay[]>('usage_heatmap', { agent });
export const loadStatusline = () => call<StatuslineStatus>('statusline_status');
export const previewStatusline = (enable: boolean) => call<PlanView>('statusline_preview', { enable });
