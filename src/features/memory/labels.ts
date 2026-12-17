import type { IndexState, MemoryKind } from './api';

export const KINDS: { value: MemoryKind; label: string; color: string }[] = [
  { value: 'feedback', label: '规则反馈', color: '#d97757' },
  { value: 'project', label: '项目定案', color: '#5a5fd8' },
  { value: 'reference', label: '环境参考', color: '#10a37f' },
  { value: 'user', label: '个人偏好', color: '#b8860b' },
];

export const kindOf = (kind: string) => KINDS.find((k) => k.value === kind);

export const STATES: Record<IndexState, { label: string; hint: string }> = {
  pinned: { label: '常驻', hint: '在 MEMORY.md 里，每次会话都会读到索引' },
  archived: { label: '已归档', hint: '只在 MEMORY_ARCHIVE.md 里，需要时才查' },
  unindexed: { label: '未入索引', hint: '两份索引都没有引用它，Agent 很可能不知道它存在' },
  index: { label: '索引', hint: '索引文件' },
};
