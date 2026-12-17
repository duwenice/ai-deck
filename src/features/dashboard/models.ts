import type { Agent } from '@/lib/types';

import { modelKey, type Dashboard, type ModelSpeed, type Sum } from './api';

export type Metric = 'total' | 'cost' | 'requests' | 'speed';

export interface ModelStat {
  key: string;
  name: string;
  color: string;
  sum: Sum;
  priced: boolean;
  speed: ModelSpeed | undefined;
  hitRate: number | null;
}

const HUES = [0, 32, -26, 62, -52, 92];

/** 从 Agent 主色出发错开色相：同一家的模型看着是一组，彼此又分得清 */
function tint(hex: string, rank: number): string {
  const [r, g, b] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255) as [number, number, number];
  const [max, min] = [Math.max(r, g, b), Math.min(r, g, b)];
  const [d, l] = [max - min, (max + min) / 2];
  const hue = d === 0 ? 0 : max === r ? ((g - b) / d) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
  const s = d === 0 ? 0 : d / (1 - Math.abs(2 * l - 1));
  const light = l + (rank % 2 === 0 ? 0 : 0.08) + (rank >= HUES.length ? 0.1 : 0);
  return `hsl(${Math.round(hue * 60 + HUES[rank % HUES.length]! + 360) % 360} ${Math.round(s * 100)}% ${Math.round(light * 100)}%)`;
}

/** 颜色按总 Token 排名定，切换指标时同一个模型不会变色 */
export function modelStats(data: Dashboard, agent: (id: string) => Agent): ModelStat[] {
  const speeds = new Map(data.speeds.map((s) => [modelKey(s.agent, s.model), s]));
  const rank: Record<string, number> = {};
  return data.models.map((m) => {
    const n = (rank[m.agent] = (rank[m.agent] ?? -1) + 1);
    const key = modelKey(m.agent, m.name);
    const prompt = m.sum.total - m.sum.output;
    return {
      key,
      name: m.name === 'unknown' ? '未知模型' : m.name,
      color: tint(agent(m.agent).color, n),
      sum: m.sum,
      priced: m.priced,
      speed: speeds.get(key),
      hitRate: prompt > 0 ? m.sum.cache_read / prompt : null,
    };
  });
}

export const metricOf = (m: ModelStat, metric: Metric) => (metric === 'speed' ? (m.speed?.tok_per_sec ?? 0) : m.sum[metric]);

export const rankBy = (models: ModelStat[], metric: Metric) => [...models].sort((a, b) => metricOf(b, metric) - metricOf(a, metric));
