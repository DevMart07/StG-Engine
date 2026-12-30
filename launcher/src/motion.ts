export type MotionPreference = 'enabled' | 'reduced'
const key = 'stg.motion.v1'
const system = globalThis.matchMedia?.('(prefers-reduced-motion: reduce)')

export function motionPreference(): MotionPreference {
  try {
    const saved = localStorage.getItem(key)
    if (saved === 'enabled' || saved === 'reduced') return saved
    if (saved === 'system') {
      const migrated = system?.matches ? 'reduced' : 'enabled'
      try { localStorage.setItem(key, migrated) } catch { /* Current window only. */ }
      return migrated
    }
  } catch { /* On is also the default without storage. */ }
  return 'enabled'
}

let preference = motionPreference()

export function reducedMotion(): boolean {
  return preference === 'reduced'
}

function publish() {
  document.documentElement.dataset.motion = reducedMotion() ? 'reduce' : 'allow'
  document.dispatchEvent(new Event('stg-motion-change'))
}

export function setMotionPreference(value: string) {
  if (value !== 'enabled' && value !== 'reduced') return
  preference = value
  try { localStorage.setItem(key, value) } catch { /* Current window only. */ }
  publish()
}

export function applyFreshMotionDefault(firstRun: boolean) {
  if (!firstRun) return
  try {
    if (localStorage.getItem(key) === null) setMotionPreference('enabled')
  } catch { /* On is also the default without storage. */ }
}

let initialized = false
export function initializeMotion() {
  if (initialized) return
  initialized = true
  publish()
  document.addEventListener('change', event => {
    const input = event.target
    if (input instanceof HTMLSelectElement && input.hasAttribute('data-stg-motion')) {
      setMotionPreference(input.value)
    }
  })
}
