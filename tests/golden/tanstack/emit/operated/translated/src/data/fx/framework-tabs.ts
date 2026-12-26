// Tab values and labels read from the capture; `value` keys come from slug of the accessible name.
export const frameworkTabsItems = [
  { value: 'react', label: 'React' },
  { value: 'vue', label: 'Vue' },
  { value: 'solid', label: 'Solid' },
] as const

export type FrameworkTabsValue = (typeof frameworkTabsItems)[number]['value']
