import { call } from '@/lib/ipc';
import type { PlanView, SeatRef } from '@/lib/types';

export interface SeatView {
  seat: { agent: string; id: string; name: string; home: string; builtin: boolean };
  dir: string;
  profile: {
    installed: boolean;
    logged_in: boolean | null;
    email: string | null;
    organization: string | null;
    plan: string | null;
    model: string | null;
    facts: [string, string][];
    warnings: string[];
  };
  cli: string | null;
  command: string;
  alias: string | null;
  account_changed: boolean;
}

export interface NewSeat {
  agent: string;
  slug: string;
  name: string;
}

export interface SeatConfig {
  model: string | null;
  proxy: string | null;
  supports_proxy: boolean;
  model_presets: string[];
}

export const loadSeats = () => call<SeatView[]>('seat_overview');
export const previewCreate = (s: NewSeat) => call<PlanView>('seat_create_preview', { ...s });
export const registerSeat = (s: NewSeat & { dir: string }) => call<void>('seat_register', { ...s });
export const unregisterSeat = (target: SeatRef) => call<void>('seat_unregister', { target });
export const renameSeat = (target: SeatRef, name: string) => call<void>('seat_rename', { target, name });
export const revealSeat = (target: SeatRef) => call<void>('seat_reveal', { target });
export const loadSeatConfig = (target: SeatRef) => call<SeatConfig>('seat_config_get', { target });
export const previewUpdateSeatConfig = (target: SeatRef, model: string | null, proxy: string | null) =>
  call<PlanView>('seat_config_preview', { target, model, proxy });
export const acknowledgeAccount = (target: SeatRef) => call<void>('seat_acknowledge_account', { target });
export const launchSeat = (target: SeatRef, action: 'session' | 'login') => call<void>('seat_launch', { target, action });
