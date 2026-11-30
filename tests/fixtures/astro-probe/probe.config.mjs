// The template config with `build.format`, `build.assets`, `compressHTML`, `trailingSlash` and
// `outDir` taken from the environment, for the serving and asset rows and for builds that must not replace `dist`.
// The template file itself is never edited, so the rows describe what a generated project
// would get by changing one option.
import base from './astro.config.mjs'

const { PROBE_FORMAT, PROBE_ASSETS, PROBE_OUT, PROBE_COMPRESS, PROBE_SLASH } = process.env

// Names the runtime that loaded this file, for the runtime rows.
console.error(`probe-runtime: ${process.versions.bun ? `bun ${process.versions.bun}` : `node ${process.version}`}`)

export default {
  ...base,
  ...(PROBE_OUT ? { outDir: PROBE_OUT } : {}),
  ...(PROBE_COMPRESS ? { compressHTML: PROBE_COMPRESS === 'true' } : {}),
  ...(PROBE_SLASH ? { trailingSlash: PROBE_SLASH } : {}),
  build: {
    ...base.build,
    ...(PROBE_FORMAT ? { format: PROBE_FORMAT } : {}),
    ...(PROBE_ASSETS ? { assets: PROBE_ASSETS } : {}),
  },
}
