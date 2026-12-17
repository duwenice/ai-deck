import { call } from '@/lib/ipc';
import type { DiffLine, PlanView } from '@/lib/types';

export type MemoryKind = 'feedback' | 'project' | 'reference' | 'user';
export type IndexState = 'pinned' | 'archived' | 'unindexed' | 'index';

export interface MemoryEntry {
  file: string;
  /** `[[name]]` 引用的就是它 */
  name: string;
  title: string;
  description: string;
  kind: string;
  state: IndexState;
  modified: number | null;
}

export interface MemoryOverview {
  dir: string;
  exists: boolean;
  entries: MemoryEntry[];
}

export interface MemoryDocument {
  path: string;
  exists: boolean;
  text: string;
  hash: string;
  modified: number | null;
}

export interface Conflict {
  message: string;
  current_hash: string;
  diff: DiffLine[];
}

export type SaveReply = { status: 'ready'; plan: PlanView } | ({ status: 'conflict' } & Conflict);

export interface NewMemory {
  name: string;
  title: string;
  description: string;
  kind: MemoryKind;
  body: string;
  /** 同时在 MEMORY.md 里加一行 */
  pin: boolean;
}

export interface InstructionFile {
  id: string;
  agent: string | null;
  label: string;
  path: string;
  scope: 'global' | 'workspace' | 'extra';
  exists: boolean;
  modified: number | null;
}

export const loadMemory = () => call<MemoryOverview>('memory_overview');
export const searchMemory = (query: string) => call<{ file: string; snippet: string }[]>('memory_search', { query });
export const readMemory = (file: string) => call<MemoryDocument>('memory_read', { file });
export const previewSaveMemory = (file: string, text: string, baseHash: string) => call<SaveReply>('memory_save_preview', { file, text, baseHash });
export const previewCreateMemory = (memory: NewMemory) => call<PlanView>('memory_create_preview', { memory });
export const previewDeleteMemory = (file: string) => call<PlanView>('memory_delete_preview', { file });
export const previewSetMemoryIndex = (file: string, state: 'pinned' | 'archived' | 'unindexed') =>
  call<PlanView>('memory_set_index_preview', { file, state });
export const revealMemory = (file: string) => call<void>('memory_reveal', { file });

export const loadInstructions = () => call<InstructionFile[]>('instruction_list');
export const readInstruction = (id: string) => call<MemoryDocument>('instruction_read', { id });
export const previewSaveInstruction = (id: string, text: string, baseHash: string) => call<SaveReply>('instruction_save_preview', { id, text, baseHash });
export const revealInstruction = (id: string) => call<void>('instruction_reveal', { id });
export const addInstruction = (path: string) => call<void>('instruction_add', { path });
export const removeInstruction = (id: string) => call<void>('instruction_remove', { id });
