import tailwindcss from '@tailwindcss/vite';
import react from '@vitejs/plugin-react';
import { defineConfig } from 'vite';

export default defineConfig({
  plugins: [react(), tailwindcss()],
  resolve: { alias: { '@': new URL('./src', import.meta.url).pathname } },
  clearScreen: false,
  server: { port: 1427, strictPort: true, watch: { ignored: ['**/src-tauri/**'] } },
  build: { target: 'safari15', chunkSizeWarningLimit: 900 },
});
