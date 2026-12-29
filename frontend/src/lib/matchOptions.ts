export interface ComboboxOption {
  value: string
  label: string
}

const normalize = (text: string) =>
  text
    .toLowerCase()
    .normalize('NFD')
    .replace(/\p{Diacritic}/gu, '')
    .replace(/ß/g, 'ss')

/**
 * Options that contain every word of the search, regardless of case and accents. Digits must start a word, so "12" finds
 * account 1200 but not 4120; options whose value starts with the search come first.
 */
export function matchOptions<T extends ComboboxOption>(options: readonly T[], search: string): T[] {
  const terms = normalize(search).split(/\s+/).filter(Boolean)
  const found = options.filter((option) => {
    const label = normalize(option.label)
    const words = label.split(/\s+/)
    return terms.every((term) =>
      /^\d+$/.test(term) ? words.some((word) => word.startsWith(term)) : label.includes(term),
    )
  })
  const first = terms[0]
  if (first === undefined) return found
  const byValue = (option: T) => normalize(option.value).startsWith(first)
  return [...found.filter(byValue), ...found.filter((option) => !byValue(option))]
}
