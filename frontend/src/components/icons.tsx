/** FediFinance-specific icons in the style of the design system's `AppIcon` (24 px grid, 1.75 px stroke). */
const PATHS = {
  accounting: [
    'M5 3h14v18H5z',
    'M8 7h8',
    'M8 11h2',
    'M14 11h2',
    'M8 15h2',
    'M14 15h2',
    'M8 18h.01',
    'M14 18h.01',
  ],
  logout: ['M9 21H5V3h4', 'm16 7 5 5-5 5', 'M21 12H9'],
  user: ['M12 12a4 4 0 1 0 0-8 4 4 0 0 0 0 8z', 'M4 21v-1a6 6 0 0 1 6-6h4a6 6 0 0 1 6 6v1'],
  lock: ['M5 11h14v10H5z', 'M8 11V7a4 4 0 0 1 8 0v4'],
  bell: ['M6 16V11a6 6 0 0 1 12 0v5l2 2H4z', 'M10 21h4'],
  sortUp: ['m7 14 5-5 5 5'],
  sortDown: ['m7 10 5 5 5-5'],
} as const

export type ShellIconName = keyof typeof PATHS

export function ShellIcon({ name, size = 24 }: { name: ShellIconName; size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.75"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
    >
      {PATHS[name].map((d) => (
        <path key={d} d={d} />
      ))}
    </svg>
  )
}
