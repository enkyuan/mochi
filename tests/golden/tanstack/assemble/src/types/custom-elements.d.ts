// Custom elements rendered by the captured pages, declared so TSX accepts them.
import type React from 'react'

declare module 'react' {
  namespace JSX {
    interface IntrinsicElements {
      'core-tabs': React.DetailedHTMLProps<React.HTMLAttributes<HTMLElement>, HTMLElement>
    }
  }
}
