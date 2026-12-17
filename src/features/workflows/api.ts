import type { MemoryDocument, SaveReply } from '@/features/memory/api';
import { call } from '@/lib/ipc';
import type { PlanView } from '@/lib/types';

export type StepKind = 'agent' | 'script';
export type ModelSlot = 'primary' | 'secondary';

export interface ModelTarget {
  agent: string;
  model: string | null;
  effort: string | null;
}

export interface ModelRoles {
  primary: ModelTarget;
  secondary: ModelTarget;
}

export interface WorkflowStep {
  id: string;
  name: string;
  role: string;
  enabled: boolean;
  kind: StepKind;
  slot: ModelSlot | null;
  agent: string | null;
  model: string | null;
  effort: string | null;
  prompt_file: string | null;
  syncs_orca_entry: boolean;
  condition: string;
}

export interface Workflow {
  id: string;
  name: string;
  description: string;
  orca_automation_id: string | null;
  steps: WorkflowStep[];
}

export interface OrcaAutomation {
  id: string;
  name: string;
  enabled: boolean;
  agent: string;
  model: string | null;
  effort: string | null;
  schedule: string;
  schedule_raw: string;
  precheck: string | null;
  workspace: string | null;
  next_run_at: number | null;
  last_run_at: number | null;
  last_run_status: string | null;
  prompt: string;
}

export interface OrcaRun {
  id: string;
  run_number: number | null;
  status: string;
  trigger: string;
  started_at: number | null;
  precheck_stdout: string | null;
  error: string | null;
}

export interface WorkflowOverview {
  dir: string;
  roles: ModelRoles;
  orca_available: boolean;
  orca_error: string | null;
  workflows: Workflow[];
  automations: OrcaAutomation[];
  model_presets: Record<string, string[]>;
}

export const loadWorkflows = () => call<WorkflowOverview>('workflow_overview');
export const loadModelRoles = () => call<ModelRoles>('workflow_roles_get');
export const previewSaveRoles = (roles: ModelRoles) => call<PlanView>('workflow_roles_save_preview', { roles });
export const previewSaveWorkflow = (workflow: Workflow) => call<PlanView>('workflow_save_preview', { workflow });
export const previewDeleteWorkflow = (id: string) => call<PlanView>('workflow_delete_preview', { id });
export const loadOrcaRuns = (automationId: string, limit = 12) => call<OrcaRun[]>('workflow_orca_runs', { automationId, limit });
export const previewToggleOrca = (automationId: string, enabled: boolean) => call<PlanView>('workflow_orca_toggle_preview', { automationId, enabled });
export const runOrcaNow = (automationId: string) => call<void>('workflow_orca_run_now', { automationId });
export const readWorkflowPrompt = (path: string) => call<MemoryDocument>('workflow_prompt_read', { path });
export const previewSaveWorkflowPrompt = (path: string, text: string, baseHash: string) =>
  call<SaveReply>('workflow_prompt_save_preview', { path, text, baseHash });
export const revealWorkflowPrompt = (path: string) => call<void>('workflow_prompt_reveal', { path });
