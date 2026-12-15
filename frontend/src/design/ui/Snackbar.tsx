import type { ReactNode } from 'react'
import { useEffect, useState } from 'react'

interface Props {
  open: boolean
  children: ReactNode
  onClose: () => void
  duration?: number
}

/** Transient message. It stays open while the pointer is over it or focus is inside (e.g. on an "Undo" button). */
export function Snackbar({ open, children, onClose, duration = 4000 }: Props) {
  const [held, setHeld] = useState(false)
  useEffect(() => {
    if (!open || held) return
    const timer = window.setTimeout(onClose, duration)
    return () => window.clearTimeout(timer)
  }, [open, held, duration, onClose])
  if (!open) return null
  return (
    // The handlers only pause the timer; the actions inside are the interactive elements
    // oxlint-disable-next-line jsx-a11y/no-noninteractive-element-interactions
    <div
      className="ui-snackbar"
      role="status"
      onMouseEnter={() => setHeld(true)}
      onMouseLeave={() => setHeld(false)}
      onFocus={() => setHeld(true)}
      onBlur={() => setHeld(false)}
    >
      {children}
    </div>
  )
}
