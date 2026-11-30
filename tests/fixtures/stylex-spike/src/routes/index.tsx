import * as stylex from '@stylexjs/stylex'
import { createFileRoute } from '@tanstack/react-router'
import { probe } from '../styles/probe'

export const Route = createFileRoute('/')({ component: Home })

function Home() {
  return <main><p id="probe" {...stylex.props(probe.box)}>stylex spike</p></main>
}
