// Tab values and labels read from the capture; `value` keys come from slug of the accessible name.
export const installTabsItems = [
  { value: 'npm', label: 'npm' },
  { value: 'bun', label: 'bun' },
] as const

export type InstallTabsValue = (typeof installTabsItems)[number]['value']
