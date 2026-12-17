import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';

import { TrayPopover } from '@/features/tray';
import { SharedProvider } from '@/lib/context';

import { App } from './App';
import './index.css';

const tray = location.hash === '#tray';
if (tray) document.documentElement.dataset.view = 'tray';

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    {tray ? (
      <SharedProvider>
        <TrayPopover />
      </SharedProvider>
    ) : (
      <App />
    )}
  </StrictMode>,
);
