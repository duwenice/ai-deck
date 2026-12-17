export interface Agent {
  id: string;
  name: string;
  color: string;
  binary: string;
  can_create_seat: boolean;
}

export interface SeatRef {
  agent: string;
  seat: string;
}

export interface DiffLine {
  tag: string;
  text: string;
}

export interface PlanView {
  id: string;
  title: string;
  summary: string;
  items: { kind: string; target: string; summary: string; diff: DiffLine[] }[];
  warnings: string[];
}

export interface ApplyResult {
  backup_id: string;
  applied: number;
  output: string[];
}

export const seatKey = (r: SeatRef) => `${r.agent}/${r.seat}`;
