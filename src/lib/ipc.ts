import { invoke } from '@tauri-apps/api/core';
import { useCallback, useEffect, useRef, useState } from 'react';

export const call = <T,>(command: string, args?: Record<string, unknown>) => invoke<T>(command, args);

export const errorText = (e: unknown) => (e instanceof Error ? e.message : String(e));

export interface Query<T> {
  data: T | undefined;
  error: string | undefined;
  loading: boolean;
  reload: () => void;
}

/** `key` 变化或 reload() 时重新取数；旧请求晚到会被丢弃 */
export function useQuery<T>(key: string, load: () => Promise<T>): Query<T> {
  const [state, setState] = useState<{ data?: T; error?: string; loading: boolean }>({ loading: true });
  const [tick, setTick] = useState(0);
  const loader = useRef(load);
  loader.current = load;
  useEffect(() => {
    let alive = true;
    setState((s) => ({ ...s, loading: true }));
    loader.current().then(
      (data) => alive && setState({ data, loading: false }),
      (e) => alive && setState((s) => ({ data: s.data, error: errorText(e), loading: false })),
    );
    return () => {
      alive = false;
    };
  }, [key, tick]);
  const reload = useCallback(() => setTick((t) => t + 1), []);
  return { data: state.data, error: state.error, loading: state.loading, reload };
}
