import type { Sum } from '@/features/dashboard/api';
import { call } from '@/lib/ipc';
import type { SeatRef } from '@/lib/types';

/** 按当前节奏的推算；用得太少、不好推算时没有这一项 */
export type Forecast = { kind: 'runs_out'; at: number } | { kind: 'lasts' };

export interface QuotaWindow {
  label: string;
  /** 官方没给出数字时为空，显示「未知」 */
  used_percent: number | null;
  resets_at: number | null;
  /** 一家内部分开计的额度，例如 Gemini 与 Claude/GPT */
  group: string | null;
  kind: string | null;
  forecast?: Forecast;
}

export interface QuotaReport {
  windows: QuotaWindow[];
  updated_at: number | null;
  source: string;
  plan: string | null;
  note: string | null;
  /** 最近一次查询失败的原因；数字仍是上一次成功的 */
  error: string | null;
}

export interface QuotaCard extends SeatRef {
  seat_name: string;
  report: QuotaReport;
  local: { label: string; requests: number; sessions: number; total: number; output: number }[];
  refreshable: boolean;
}

export type RefreshOutcome = 'updated' | 'failed' | 'too_soon' | 'running' | 'unavailable';

export const loadQuota = () => call<QuotaCard[]>('quota_overview');
export const refreshQuota = ({ agent, seat }: SeatRef) => call<RefreshOutcome>('quota_refresh', { target: { agent, seat } });

export type Tag = 'early_reset' | 'model_changed' | 'outside_usage' | 'small_sample' | 'log_replay' | 'adjusted';

/** 官方的一个额度周期。时间都是秒 */
export interface Cycle {
  start: number;
  end: number;
  resets_at: number;
  last_captured_at: number;
  current: boolean;
  used: number;
  cost: number;
  tokens: number;
  unpriced: number;
  /** 反推的 100% 限额，样本不够时为空 */
  limit_usd: number | null;
  limit_tokens: number | null;
  week_ratio: { short_used: number; ratio: number; windows: number } | null;
  models: { model: string; sum: Sum }[];
  plan: string | null;
  tags: Tag[];
  change: number | null;
  maybe_changed: boolean;
}

export interface GroupHistory {
  group: string | null;
  weekly: Cycle[];
  five_hour: Cycle[];
}

export interface QuotaHistory {
  first_sample_at: number | null;
  last_sample_at: number | null;
  groups: GroupHistory[];
}

export interface Attribution {
  total: Sum;
  session_count: number;
  /** repo 为空：认不出在哪个目录；worktree 的 name 为空：主工作区 */
  repos: { repo: string; sessions: number; sum: Sum; worktrees: { name: string; sessions: number; sum: Sum }[] }[];
  sessions: {
    session: string;
    repo: string;
    worktree: string;
    main_model: string;
    avg_context: number;
    hit_rate: number | null;
    first_at: number;
    last_at: number;
    sum: Sum;
  }[];
}

export const loadHistory = (target: SeatRef) => call<QuotaHistory>('quota_history', { target });
export const loadAttribution = ({ agent, seat }: SeatRef, group: string | null, from: number, to: number) =>
  call<Attribution>('quota_attribution', { target: { agent, seat }, group, from, to });
