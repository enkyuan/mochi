import { useId, type ReactNode } from 'react'

// A React component with no Base UI part: used with and without a client directive, and
// with children written in the `.astro` page.
export function Plain({ label, children }: { label: string; children?: ReactNode }) {
  const id = useId()
  return (
    <div className="underline" data-plain={label} data-use-id={id}>
      {children}
    </div>
  )
}
