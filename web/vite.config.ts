// L'interface de Strata Intercom. `npm run dev` : avec strata-intercom lancé à côté (INTERCOM,
// sinon http://127.0.0.1:8108). `npm run build` : dist/, embarqué dans le binaire strata-intercom.
import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

const intercom = process.env.INTERCOM ?? 'http://127.0.0.1:8108';

export default defineConfig({
  plugins: [react()],
  resolve: { dedupe: ['react', 'react-dom', 'zustand', 'lucide-react'] },
  build: { assetsDir: 'assets' },
  server: { proxy: { '/api': { target: intercom, ws: true } } },
});
