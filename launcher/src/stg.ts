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

const switches = {
  engine: 'Engine profiling', observe: 'Observe texture reuse',
  audit: 'Shader skip audit', card: 'GPU card timing',
  second: 'Second-chance texture retention',
}
const routes = {
  Gameplay: 'Gameplay', City: 'City', RouteStart: 'Start route (+5 s)', Texture: 'Texture',
  Pedestrian: 'Pedestrian', Stutter: 'Stutter', RouteEnd: 'End marker', Finish: 'Finish & flush',
}
let pending = false
let feedback = ''
export function tools() {
  const toggle = (id: keyof typeof switches) => `<button role="switch" aria-checked="${session[id]}" data-stg-switch="${id}">${switches[id]}<i></i></button>`
  return `<div class="stg-tools">
    <section><h2>Performance</h2>${workers()}
      <p>Auto selects B for Series S and A for Series X. These choices apply to the next launch and reset when you close the launcher.</p>
      <button class="btn" data-jump-settings="advanced">Advanced settings</button></section>
    <section><h2>VISE &amp; PresentMon</h2>
      <p>Capture starts through the installed VISE plugin when you play. Allow the PresentMon prompt to record frame intervals.</p>
      <button class="btn" data-stg-route="Open">Open reports</button> <button class="btn" data-tab="Logs">View logs</button></section>
    <section><h2>Engine diagnostics</h2>${toggle('engine')}${toggle('observe')}${toggle('audit')}${toggle('card')}
      <h3>Experimental</h3>${toggle('second')}<small>May increase GPU memory pressure. Leave off for normal play.</small></section>
    <section><h2>Route markers</h2><p>Use while parked during capture. Finish and flush before closing the game. The end marker alone does not flush telemetry.</p>
      <div class="stg-routes">${Object.entries(routes).map(([id,label]) => `<button class="btn" data-stg-route="${id}">${label}</button>`).join('')}</div>
      <small role="status" id="stg-feedback"></small></section>
    </div>`
}
export function syncSession() {
  for (const b of document.querySelectorAll<HTMLButtonElement>('[data-stg-route]')) {
    b.disabled = b.dataset.stgRoute !== 'Open' && (pending || !state.process?.active || state.process.kind !== 'play')
  }
  for (const b of document.querySelectorAll<HTMLButtonElement>('[data-worker],[data-stg-switch]')) b.disabled = state.starting
  const label = el('stg-feedback')
  if (label) label.textContent = feedback
}
export async function sessionClick(button: HTMLButtonElement, redraw: () => void) {
  const { worker: choice, stgSwitch: key, stgRoute: action } = button.dataset
  if (choice || key) {
    if (choice && ['A','B','auto'].includes(choice)) session.profile = choice
    if (key && Object.hasOwn(switches,key)) {
      const field = key as keyof typeof switches
      session[field] = !session[field]
      button.setAttribute('aria-checked', String(session[field]))
    } else {
      redraw()
      document.querySelector<HTMLButtonElement>('[data-worker][aria-pressed=true]')?.focus({preventScroll:true})
    }
  } else if (action && !pending) {
    pending = true
    feedback = 'Waiting for ' + action + '…'
    syncSession()
    try { feedback = await invoke<string>('stg_diagnostics', { action }) }
    catch (error) { feedback = String(error) }
    finally { pending = false; syncSession() }
  }
}
