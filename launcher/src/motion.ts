export type MotionPreference = 'system' | 'enabled' | 'reduced'
const key = 'stg.motion.v1'
const system = globalThis.matchMedia?.('(prefers-reduced-motion: reduce)')

export function motionPreference(): MotionPreference {
  try {
    const saved = localStorage.getItem(key)
    if (saved === 'system' || saved === 'enabled' || saved === 'reduced') return saved
  } catch { /* The system setting works without storage. */ }
  return 'system'
}

let preference = motionPreference()

export function reducedMotion(): boolean {
  return preference === 'reduced' || (preference === 'system' && system?.matches === true)
}

function publish() {
  document.documentElement.dataset.motion = reducedMotion() ? 'reduce' : 'allow'
  document.dispatchEvent(new Event('stg-motion-change'))
}

export function setMotionPreference(value: string) {
  if (value !== 'system' && value !== 'enabled' && value !== 'reduced') return
  preference = value
  try { localStorage.setItem(key, value) } catch { /* Current window only. */ }
  publish()
}

export function applyFreshMotionDefault(firstRun: boolean) {
  if (!firstRun) return
  try {
    if (localStorage.getItem(key) === null) setMotionPreference('system')
  } catch { /* Leave the system setting in effect without storage. */ }
}

let initialized = false
export function initializeMotion() {
  if (initialized) return
  initialized = true
  system?.addEventListener('change', publish)
  publish()
  document.addEventListener('change', event => {
    const input = event.target
    if (input instanceof HTMLSelectElement && input.hasAttribute('data-stg-motion')) {
      setMotionPreference(input.value)
    }
  })
}