import '../styles/global.css'
import { createRootRoute, HeadContent, Outlet, Scripts } from '@tanstack/react-router'
import { useEffect } from 'react'

export const Route = createRootRoute({
  head: () => ({
    meta: [{ charSet: 'utf-8' }, { name: 'viewport', content: 'width=device-width, initial-scale=1' }],
    // A build appends the StyleX rules to the global.css asset, which the router links by
    // itself. The dev server serves them from a virtual stylesheet that has to be linked.
    links: import.meta.env.DEV ? [{ rel: 'stylesheet', href: '/virtual:stylex.css' }] : [],
  }),
  component: Document,
})

function Document() {
  // Refetches the virtual stylesheet on hot updates (StyleX Vite guide).
  useEffect(() => {
    // @ts-ignore: a virtual module of the dev server, without types
    if (import.meta.env.DEV) import('virtual:stylex:runtime')
  }, [])
  return <html>
    <head><HeadContent /></head>
    <body><Outlet /><Scripts /></body>
  </html>
}
