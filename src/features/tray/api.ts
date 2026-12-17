import { call } from '@/lib/ipc';

export const fitHeight = (height: number) => call<void>('popover_fit', { height });
export const dismiss = () => call<void>('popover_dismiss');
/** 可选直达指定页或额度页的某个 Agent */
export const openMainWindow = (dest?: string | { page: string; agent?: string }) =>
  call<void>('open_main_window', {
    destination: typeof dest === 'string' ? { page: 'quota', agent: dest } : dest ? { page: dest.page, agent: dest.agent ?? null } : null,
  });
export const quit = () => call<void>('quit');
