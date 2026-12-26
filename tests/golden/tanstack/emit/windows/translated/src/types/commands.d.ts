// What a button tells the browser to do to the element that `commandfor` names: open a dialog, or
// close it. React hands both on, and its types do not have them yet.
import type React from 'react'

declare module 'react' {
  interface ButtonHTMLAttributes<T> extends React.HTMLAttributes<T> {
    command?: string
    commandfor?: string
  }
}
