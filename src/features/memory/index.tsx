import { Page, Segmented } from '@/components/ui';
import { useNavigation, useViewState } from '@/lib/navigation';

import { Instructions } from './Instructions';
import { SharedMemory } from './SharedMemory';

type Tab = 'shared' | 'instructions';

const SUBTITLES: Record<Tab, string> = {
  shared: '各 Agent 共用的长期记忆，一篇一件事',
  instructions: '每次会话开头都会读的规则文件',
};

export function MemoryPage() {
  const { leave } = useNavigation();
  const [tab, setTab] = useViewState<Tab>('memory.tab', 'shared');
  return (
    <Page
      fill
      title="记忆"
      subtitle={SUBTITLES[tab]}
      actions={
        <Segmented
          label="记忆类型"
          value={tab}
          onChange={(next) => leave(() => setTab(next))}
          options={[
            { value: 'shared', label: '共享记忆' },
            { value: 'instructions', label: '全局指令' },
          ]}
        />
      }
    >
      {tab === 'shared' ? <SharedMemory /> : <Instructions />}
    </Page>
  );
}
