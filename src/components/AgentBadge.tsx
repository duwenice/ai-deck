import { useShared } from '@/lib/context';

export function AgentDot({ id }: { id: string }) {
  const { agent } = useShared();
  return <span aria-hidden className="inline-block size-2 shrink-0 rounded-full" style={{ background: agent(id).color }} />;
}

export function AgentBadge({ id }: { id: string }) {
  const { agent } = useShared();
  const a = agent(id);
  return (
    <span
      className="inline-flex h-6 shrink-0 items-center gap-1.5 rounded-full px-2.5 text-xs font-semibold"
      style={{ background: `color-mix(in srgb, ${a.color} 18%, transparent)`, color: `color-mix(in srgb, ${a.color} 72%, var(--m-on-surface))` }}
    >
      <AgentDot id={id} />
      {a.name}
    </span>
  );
}
