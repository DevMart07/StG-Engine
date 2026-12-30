import { motionPreference } from '../motion'
import { refreshPlaytime } from './saves'
import { invoke } from '@tauri-apps/api/core'
import { confirmAction } from '../confirm'
import { flashSaved, setNotice } from '../feedback'
import { t } from '../i18n'
import { saveConfig } from '../persistence'
import { el, isBusyProcess, tx } from '../render'
import { state } from '../state'
import { renderSwitch } from '../ui'
import { views } from '../views'

let savingWindowState: boolean | undefined
export function renderLauncherRows(): string {
  const checked = savingWindowState ?? state.config.rememberWindowState ?? true
  return `
    <div class="setting-row" data-row-key="stg-motion">
      <div class="setting-info"><label class="setting-label" for="stg-motion">Launcher animations</label>
        <p class="setting-desc">On plays launcher animations. Off pauses artwork rotation and removes decorative transitions.</p></div>
      <div class="setting-control"><select class="input" id="stg-motion" data-stg-motion>${([["enabled","On"],["reduced","Off"]] as const).map(([v,label]) => `<option value="${v}"${motionPreference()===v?" selected":""}>${label}</option>`).join("")}</select></div>
    </div>
    <div class="setting-row" data-row-key="rememberWindowState">
      <div class="setting-info">
        <label class="setting-label" for="launcher-rememberWindowState">Remember restored window size</label>
      </div>
      <div class="setting-control-cell">
        ${renderSwitch('launcher', 'rememberWindowState', 'Remember window size', checked, savingWindowState !== undefined)}
      </div>
    </div>
    <div class="setting-row" data-row-key="playtime">
      <div class="setting-info">
        <span class="setting-label">${tx('Total playtime')}</span>
      </div>
      <div class="setting-control-cell">
        <button type="button" class="btn sm" id="reset-playtime" data-action="reset-playtime">${tx('Reset')}</button>
      </div>
    </div>
  `
}

export async function resetPlaytime(): Promise<void> {
  if (isBusyProcess() || state.updateInstalling) return
  const confirmed = await confirmAction(t('Reset total playtime?'),
    `<p>${tx('This clears the local counter for all profiles. Saves are unaffected.')}</p>`, t('Reset'))
  if (!confirmed || isBusyProcess() || state.updateInstalling) return
  try {
    await invoke<void>('reset_playtime')
    void refreshPlaytime()
    flashSaved(t('Saved'))
  } catch {
    setNotice(t('Could not reset playtime.'), true)
  }
}

export async function setWindowPreference(input: HTMLInputElement, value = input.checked): Promise<void> {
  if (state.updateInstalling || savingWindowState !== undefined) return
  savingWindowState = value
  input.disabled = true
  try {
    await saveConfig(undefined, { key: 'rememberWindowState', value }, async () => {
      // The row may have been rebuilt by search or a background refresh.
      const current = el<HTMLInputElement>('launcher-rememberWindowState') ?? input
      await setWindowPreference(current, value)
      views.refreshSettingsViewPreservingFocus()
    })
    flashSaved(t('Saved'))
  } catch {
    // The shared queue reports the error and leaves the committed value intact.
  } finally {
    savingWindowState = undefined
    const current = el<HTMLInputElement>('launcher-rememberWindowState')
    if (current) {
      current.checked = state.config.rememberWindowState ?? true
      current.disabled = false
      if (document.activeElement === document.body) current.focus({ preventScroll: true })
    }
  }
}
