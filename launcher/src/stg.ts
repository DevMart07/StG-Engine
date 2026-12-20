import { invoke } from '@tauri-apps/api/core'
import { icons } from './controls'
import { state } from './state'
import { esc } from './ui'
import { compactGpuName, formatBytes, settingValue, el } from './render'
import { renderConsoleProfileControl } from './pages/settings/presets'

export const logo = new URL('../../branding/StG Logo NOBG.png', import.meta.url).href
export const session = { profile: 'auto', engine: false, observe: false, second: false, audit: false, card: false }
export function worker() {
  return session.profile === 'auto' ? (state.config.launch.console === 'series-x' ? 'A' : 'B') : session.profile
}

function workers() {
  return `<div class="stg-workers" role="group" aria-label="DirectStorage workers">
    ${['auto','A','B'].map(p => `<button data-worker="${p}" aria-pressed="${session.profile === p}">${p === 'auto' ? 'Auto' : 'Profile ' + p}</button>`).join('')}
  </div><small>Profile ${worker()} · ${worker() === 'A' ? '4 primary workers' : 'Adaptive with burst helpers'}</small>`
}

export function home() {
  return `<section class="stg-home">
    <div class="stg-hero">
      <div class="stg-grid"></div>
      <img src="${logo}" alt="StG" draggable="false">
      <div class="stg-emblem">ENGINE</div>
      <div class="stg-version">0.1.0 &nbsp;/&nbsp; DEV.5</div>
      <div class="stg-hardware" id="stg-hardware"></div>
    </div>
    <div class="stg-panels">
      <section><h2>${icons.setup}Console</h2><div id="stg-console"></div><small id="stg-display"></small></section>
      <section><h2>${icons.settings}DirectStorage</h2><div id="stg-worker">${workers()}</div></section>
      <section><h2>${icons.console}Rendering</h2><div id="stg-render"></div>
        <button class="stg-link" data-jump-settings="graphics">Graphics settings ${icons.chevron}</button></section>
    </div>
  </section>`
}

function sync(id: string, html: string) {
  const box = el(id)
  if (box && box.dataset.last !== html) {
    box.innerHTML = html
    box.dataset.last = html
  }
}
export function refreshHome(summary: string) {
  if (!el('stg-console')) return
  const hw = state.hardware
  sync('stg-hardware', esc([compactGpuName(hw?.gpu), hw?.vramBytes && formatBytes(hw.vramBytes) + ' VRAM', hw?.logicalCores && hw.logicalCores + ' threads'].filter(Boolean).join('  ·  ')))
  sync('stg-console', renderConsoleProfileControl())
  sync('stg-worker', workers())
  sync('stg-display', esc(state.config.launch.resolution || 'Default resolution'))
  sync('stg-render', state.settingsLoaded ? esc(summary) + '<br>Frame generation · ' + esc(settingValue('frame_generation')) : 'Reading graphics settings…')
}

