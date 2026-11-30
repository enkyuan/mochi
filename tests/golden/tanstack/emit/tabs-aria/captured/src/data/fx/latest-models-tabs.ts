// Tab values and labels read from the capture; `value` keys come from slug of the accessible name.
export const latestModelsTabsItems = [
  { value: 'alpha', label: 'Alpha', href: '/a' },
  { value: 'beta', label: 'Beta', href: '/b' },
  { value: 'gamma', label: 'Gamma', href: '/c' },
] as const

export type LatestModelsTabsValue = (typeof latestModelsTabsItems)[number]['value']
