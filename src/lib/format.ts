export function tokens(n: number): string {
  if (n >= 1e9) return `${(n / 1e9).toFixed(2)}B`;
  if (n >= 1e6) return `${(n / 1e6).toFixed(1)}M`;
  if (n >= 1e3) return `${(n / 1e3).toFixed(1)}K`;
  return String(n);
}

export const usd = (n: number) =>
  n >= 1000 ? `$${Math.round(n).toLocaleString('en-US')}` : `$${n.toFixed(n > 0 && n < 0.1 ? 3 : 2)}`;

export const count = (n: number) => n.toLocaleString('en-US');

export const speed = (n: number, lowerBound: boolean) => `${lowerBound ? '≥' : ''}${n >= 100 ? n.toFixed(0) : n.toFixed(1)}`;

export const percent = (n: number) => `${(n * 100).toFixed(1)}%`;

export function ago(unix: number, now = Date.now()): string {
  const s = Math.max(0, now / 1000 - unix);
  if (s < 60) return '刚刚';
  if (s < 3600) return `${Math.floor(s / 60)} 分钟前`;
  if (s < 86400) return `${Math.floor(s / 3600)} 小时前`;
  return `${Math.floor(s / 86400)} 天前`;
}

/** 5天3小时后、2小时后；余数为 0 的单位不写，不到半分钟是「即将」 */
export function until(unix: number, now = Date.now()): string {
  const m = Math.max(0, Math.round((unix - now / 1000) / 60));
  const rest = (n: number, unit: string) => (n > 0 ? `${n}${unit}` : '');
  if (m === 0) return '即将';
  if (m < 60) return `${m}分钟后`;
  if (m < 1440) return `${Math.floor(m / 60)}小时${rest(m % 60, '分')}后`;
  return `${Math.floor(m / 1440)}天${rest(Math.floor((m % 1440) / 60), '小时')}后`;
}

export const clock = (unix: number) =>
  new Date(unix * 1000).toLocaleString('zh-CN', { month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit' });

const pad = (n: number) => String(n).padStart(2, '0');

/** 12/15 13:00 */
export function stamp(unix: number): string {
  const d = new Date(unix * 1000);
  return `${pad(d.getMonth() + 1)}/${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** 今天的只写时刻，明天的加「明天」，再远的带日期 */
export function upcoming(unix: number, now = Date.now()): string {
  const text = stamp(unix);
  const days = Math.round((new Date(unix * 1000).setHours(0, 0, 0, 0) - new Date(now).setHours(0, 0, 0, 0)) / 86_400_000);
  return days === 0 ? text.slice(6) : days === 1 ? `明天 ${text.slice(6)}` : text;
}

/** 本地日期 YYYY-MM-DD */
export const isoDay = (d: Date) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
