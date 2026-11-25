import '@/styles/app.css'
import { createRootRoute, HeadContent, Outlet, Scripts, useRouterState } from '@tanstack/react-router'
import type { ComponentProps } from 'react'
import type { RouteDocument } from '@/lib/document'

export const Route = createRootRoute({
  head: () => ({ meta: [{ charSet: 'utf-8' }] }),
  component: Document,
  notFoundComponent: () => (
    <main>
      <h1>Page not captured</h1>
    </main>
  ),
})

function Document() {
  const captured = useRouterState({
    select: (state) =>
      [...state.matches]
        .reverse()
        .map((match) => (match.loaderData as { document?: RouteDocument } | undefined)?.document)
        .find(Boolean),
  })
  return (
    <html {...(captured?.html as ComponentProps<'html'> | undefined)}>
      <head>
        <HeadContent />
      </head>
      <body {...(captured?.body as ComponentProps<'body'> | undefined)}>
        <Outlet />
        <Scripts />
      </body>
    </html>
  )
}
