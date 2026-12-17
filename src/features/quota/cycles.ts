import { percent, stamp } from '@/lib/format';

import type { Cycle, Tag } from './api';

export type Kind = 'weekly' | 'five_hour';
export type Unit = 'tokens' | 'cost';

export const KIND_LABEL: Record<Kind, string> = { weekly: '周限额', five_hour: '5 小时限额' };
export const UNIT_LABEL: Record<Unit, string> = { tokens: '按 Token', cost: '按费用' };

export const groupName = (group: string | null) => (group === null ? '全部模型' : group === 'Fable' ? 'Fable 专属' : group);

/** 相对上一条有推算值的周期涨跌了多少 */
export function tokenChange(cycles: Cycle[], index: number): number | null {
  const cur = cycles[index]?.limit_tokens;
  if (cur == null || cur <= 0) return null;
  for (let i = index - 1; i >= 0; i--) {
    const prev = cycles[i]?.limit_tokens;
    if (prev != null && prev > 0) return (cur - prev) / prev;
  }
  return null;
}

export const modelName = (model: string | undefined) => (model === undefined ? '—' : model === 'unknown' ? '未知模型' : model);

export const spanOf = (c: Cycle) => `${stamp(c.start)} – ${c.current ? '现在' : stamp(c.end)}`;

/** +12% / -8%；不到半个点当作没变 */
export const changeText = (change: number | null) => (change === null ? '—' : Math.abs(change) < 0.005 ? '持平' : `${change > 0 ? '+' : ''}${(change * 100).toFixed(0)}%`);

export const weekText = (c: Cycle) => (c.week_ratio ? `${c.week_ratio.windows.toFixed(1)} 个` : '—');

/** 主要模型占花费的多少；都没有单价时按 Token */
export function mainShare(c: Cycle): string {
  const main = c.models[0];
  if (!main) return '';
  const share = c.cost > 0 ? main.sum.cost / c.cost : main.sum.total / Math.max(1, c.tokens);
  return percent(share);
}

export const TAGS: Record<Tag, { label: string; hint: string; tone: 'neutral' | 'warn' | 'primary' }> = {
  early_reset: { label: '提前重置', hint: '没用满、也没到 7 天就重新开始了一个周期', tone: 'primary' },
  model_changed: { label: '换模型', hint: '主要用的模型和上一个有效周期不同，两边的限额不能直接比', tone: 'neutral' },
  outside_usage: { label: '有本机外消耗', hint: '网页、手机或别的电脑也用了额度，本机只看得到一部分，反推值会偏低', tone: 'warn' },
  small_sample: { label: '样本偏小', hint: '只用了 5%–15%，取整误差较大，反推值只作参考', tone: 'neutral' },
  log_replay: { label: '日志回溯', hint: '从日志里「额度已用完」的提示认出来的，没有中间过程', tone: 'neutral' },
  adjusted: { label: '中途调整', hint: '已用百分比中途变小后继续上涨，官方可能上调或重置过额度。这里只看调整之后', tone: 'primary' },
};

export const MAYBE_CHANGED = '限额可能调整过（也可能受高峰时段或权重变化影响）';
