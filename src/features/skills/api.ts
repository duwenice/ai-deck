import type { SaveReply } from '@/features/memory/api';
import { call } from '@/lib/ipc';
import type { PlanView, SeatRef } from '@/lib/types';

export type LinkKind = 'missing' | 'direct' | 'magpie' | 'other' | 'broken' | 'local';

export interface SkillState {
  mode: string;
  link: LinkKind;
  target: string | null;
  note: string | null;
}

export interface SkillTarget extends SeatRef {
  seat_name: string;
  modes: { value: string; label: string; hint: string }[];
  error: string | null;
}

export interface SkillRow {
  name: string;
  description: string;
  source: string;
  in_truth: boolean;
  states: Record<string, SkillState>;
}

export interface SkillOverview {
  truth_dir: string;
  targets: SkillTarget[];
  skills: SkillRow[];
  magpie_links: { repairable: boolean }[];
}

export interface SkillDetail {
  name: string;
  source: string;
  hash: string;
  text: string;
}

export interface NewSkill {
  name: string;
  description: string;
  body: string;
}

export const loadSkill = (name: string) => call<SkillDetail>('skill_detail', { name });
export const revealSkill = (name: string) => call<void>('skill_reveal', { name });
export const loadSkills = () => call<SkillOverview>('skill_overview');
export const previewMode = (target: SeatRef, name: string, mode: string) => call<PlanView>('skill_set_preview', { target, name, mode });
export const previewSaveSkill = (name: string, text: string, baseHash: string) => call<SaveReply>('skill_save_preview', { name, text, baseHash });
export const previewCreateSkill = (skill: NewSkill, targets: SeatRef[]) => call<PlanView>('skill_create_preview', { skill, targets });
export const previewDeleteSkill = (name: string) => call<PlanView>('skill_delete_preview', { name });
export const previewFix = (fix: string) => call<PlanView>('health_fix_preview', { fix });
