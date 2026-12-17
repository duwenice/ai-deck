import { call } from '@/lib/ipc';
import type { PlanView, SeatRef } from '@/lib/types';

export type Transport = 'stdio' | 'http' | 'sse';

export interface McpDefinition {
  transport: Transport;
  command: string;
  args: string[];
  env: [string, string][];
  url: string;
  headers: [string, string][];
}

export interface McpTarget extends SeatRef {
  seat_name: string;
  transports: Transport[];
  error: string | null;
}

export interface McpRow {
  name: string;
  def: McpDefinition;
  has_secret: boolean;
  uses_magpie: boolean;
  states: Record<string, 'on' | 'off'>;
}

export interface McpOverview {
  catalog_file: string;
  targets: McpTarget[];
  servers: McpRow[];
}

const ref = ({ agent, seat }: SeatRef): SeatRef => ({ agent, seat });

export const loadMcp = () => call<McpOverview>('mcp_overview');
export const revealMcp = (name: string) => call<McpDefinition>('mcp_reveal', { name });
export const previewToggle = (target: SeatRef, name: string, enabled: boolean) => call<PlanView>('mcp_toggle_preview', { target: ref(target), name, enabled });
export const previewSave = (name: string, def: McpDefinition, targets: SeatRef[]) => call<PlanView>('mcp_save_preview', { name, def, targets: targets.map(ref) });
export const saveTemplate = (name: string, def: McpDefinition) => call<void>('mcp_save_template', { name, def });
export const previewRemove = (name: string) => call<PlanView>('mcp_remove_preview', { name });
export const forgetMcp = (name: string) => call<void>('mcp_forget', { name });
