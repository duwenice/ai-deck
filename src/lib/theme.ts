import { useEffect, useState } from 'react';

export type ThemeMode = 'system' | 'light' | 'dark';

const KEY = 'ai-deck.theme';
const media = window.matchMedia('(prefers-color-scheme: dark)');

const stored = (): ThemeMode => {
  const v = localStorage.getItem(KEY);
  return v === 'light' || v === 'dark' ? v : 'system';
};

function apply(mode: ThemeMode) {
  const dark = mode === 'dark' || (mode === 'system' && media.matches);
  document.documentElement.dataset.theme = dark ? 'dark' : 'light';
}

apply(stored());

/** 菜单栏浮窗一直活着，每次打开时跟上主窗口里改过的主题 */
export const syncTheme = () => apply(stored());

export function useTheme() {
  const [mode, setMode] = useState(stored);
  useEffect(() => {
    apply(mode);
    localStorage.setItem(KEY, mode);
    const onChange = () => apply(mode);
    media.addEventListener('change', onChange);
    return () => media.removeEventListener('change', onChange);
  }, [mode]);
  return [mode, setMode] as const;
}
