import stylex from '@stylexjs/unplugin'
import { defineConfig } from 'vite'
import { tanstackStart } from '@tanstack/react-start/plugin/vite'
import { nitro } from 'nitro/vite'
import react from '@vitejs/plugin-react'

// Same plugins, order and server block as src/export_template/vite.config.ts, with
// stylex.vite() in the slot the template gives tailwindcss(). `before` names the layer
// in src/styles/global.css: with plain `true` the dev server and the build order the
// layers differently (docs/reports/2026-11-25-stylex-spike.md).
export default defineConfig({
  plugins: [stylex.vite({ useCSSLayers: { before: ['reset'] } }), tanstackStart(), nitro({ preset: 'bun' }), react()],
  build: { outDir: '.mochi/dist' },
  server: { host: '127.0.0.1', port: Number(process.env.PORT) || 3000, strictPort: true },
})
