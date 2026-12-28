// L'interface de Strata Intercom. `npm run dev` : avec strata-intercom lancé à côté (INTERCOM,
// sinon http://127.0.0.1:8108). `npm run build` : dist/, embarqué dans le binaire strata-intercom.
import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
import { resolve } from 'node:path';

const intercom = process.env.INTERCOM ?? 'http://127.0.0.1:8108';

// Deux pages : Intercom (index.html, derrière le Core) et celle d'un panel à distance (remote.html,
// servie sous /l/ ; `base: './'` : ses fichiers sont sous /l/assets/).
export default defineConfig({
  base: './',
  plugins: [react()],
  resolve: { dedupe: ['react', 'react-dom', 'zustand', 'lucide-react'] },
  build: { assetsDir: 'assets', modulePreload: { polyfill: false }, rollupOptions: { input: { index: resolve(__dirname, 'index.html'), remote: resolve(__dirname, 'remote.html') } } },
  server: { proxy: { '/api': { target: intercom, ws: true }, '/l/api': { target: intercom, ws: true } } },
});
