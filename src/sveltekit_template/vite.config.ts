import adapterBun from '@sveltejs/adapter-bun'
import adapterStatic from '@sveltejs/adapter-static'
import { sveltekit } from '@sveltejs/kit/vite'
import tailwindcss from '@tailwindcss/vite'
import { defineConfig } from 'vite'

// Captured markup is translated 1:1, so the warnings it is known to raise are
// listed here by code instead of being rewritten away. Every other warning
// still fails `bun run check`.
const ignoredWarnings = new Set(['a11y_missing_attribute', 'attribute_illegal_colon'])

export default defineConfig({
  plugins: [
    tailwindcss(),
    sveltekit({
      // Both adapters stay installed until the serving decision (D10) is made;
      // `MOCHI_ADAPTER=static bun run build` writes a server-less tree.
      adapter: process.env.MOCHI_ADAPTER === 'static' ? adapterStatic() : adapterBun(),
      // Only captured routes exist, so links are not crawled: a link to a path
      // that was never captured must not fail the build.
      prerender: { crawl: false, entries: ['/', '/docs', '/docs/intro', '/about/'] },
      compilerOptions: { warningFilter: (warning) => !ignoredWarnings.has(warning.code) },
    }),
  ],
  server: { host: '127.0.0.1', port: Number(process.env.PORT) || 3000, strictPort: true },
})
