import { listen } from '@tauri-apps/api/event'
import type { DiagnosticStatus } from './diagnostics'

// Queue events until the shell is ready, then switch to direct delivery.
export async function listenForProcessStatus(onStatus: (status: DiagnosticStatus) => void) {
  let pending: DiagnosticStatus[] | undefined = []
  await listen<DiagnosticStatus>('process-status', ({ payload }) => {
    if (pending) pending.push(payload)
    else onStatus(payload)
  })
  return () => {
    if (!pending) return
    const events = pending
    pending = undefined
    for (const event of events) onStatus(event)
  }
}

// Mix into Config. Persist changes through the usual save_config queue.
export interface WindowPreference {
  rememberWindowState: boolean
}
