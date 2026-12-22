import './artwork'
import { bannerVersion } from './release'
import { invoke } from '@tauri-apps/api/core'
import { icons } from './controls'
import { state } from './state'
import { saveConfig } from './persistence'
import { openSavesFolder } from './api/saves'
import { esc } from './ui'
import { compactGpuName, formatBytes, settingValue, el } from './render'
import { renderConsoleProfileControl } from './pages/settings/presets'

export const logo = new URL('../../branding/StG-Clean.png', import.meta.url).href
export const session = { profile: 'auto', engine: false, observe: false, second: false, audit: false, card: false }
const workerProfiles = ['auto', 'A', 'B', 'C']
export function worker() {
  return session.profile === 'auto' ? (state.config.launch.console === 'series-x' ? 'A' : 'B') : session.profile
}

function workers() {
  const descriptions: Record<string, string> = {
    A: 'Four primary workers, no burst helpers. Fixed worker capacity throughout the drive.',
    B: 'On this PC, two primary workers and two adaptive burst helpers. Compare with A for pacing.',
    C: 'Uses stock worker selection and preserves inherited LARP overrides.',
  }
  const effective = worker()
  return `<div class="stg-workers" role="group" aria-label="DirectStorage workers">
    ${workerProfiles.map(p => `<button data-worker="${p}" aria-pressed="${session.profile === p}">${p === 'auto' ? 'Auto' : 'Profile ' + p}</button>`).join('')}
  </div><small>${session.profile === 'auto' ? 'Auto selects ' : ''}Profile ${effective}. ${descriptions[effective]}</small>`
}

export function home() {
  return `<section class="stg-home">
    <div class="stg-hero">
      <stg-artwork></stg-artwork>
      <img src="${logo}" alt="StG" draggable="false">

      <div class="stg-emblem">ENGINE</div>
      <div class="stg-version">${bannerVersion}</div>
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
export function refreshHome([, mode, size]: string[]) {
  if (!el('stg-console')) return
  const hw = state.hardware
  sync('stg-hardware', esc([compactGpuName(hw?.gpu), hw?.vramBytes && formatBytes(hw.vramBytes) + ' dedicated VRAM', hw?.logicalCores && hw.logicalCores + ' threads'].filter(Boolean).join('  ·  ')))
  sync('stg-console', renderConsoleProfileControl())
  sync('stg-worker', workers())
  sync('stg-display', esc(size))
  sync('stg-render', state.settingsLoaded ? esc(mode) + '<br>Frame generation · ' + esc(settingValue('frame_generation')) : 'Reading graphics settings…')
}

const switches = {
  engine: ['Engine Profiling', 'Measure where the engine spends time preparing frames.'],
  observe: ['Texture Streaming Analysis', 'Count repeated requests for texture detail.'],
  audit: ['Shader Investigation', 'Explain skipped shaders during preparation.'],
  card: ['GPU Timing Analysis', 'Collect extra graphics timing information.'],
  second: ['Experimental Texture Retention', 'Test retaining texture detail longer. This may increase graphics memory use.'],
}
const routes = {
  RouteStart: 'Start Test Route', RouteEnd: 'Finish Test Route', Finish: 'Finish and Save Recording',
  Gameplay: 'Gameplay started', City: 'Reached city', Texture: 'Late texture',
  Pedestrian: 'Late pedestrian', Stutter: 'Stutter',
}
let pending = false
let feedback = ''
let finished = false
let cueLevel = '1'
let keyMode = 'Shift'
let wasPlaying = false
const playing = () => !!state.process?.active && state.process.kind === 'play'
export function tools() {
  const toggle = (id: keyof typeof switches) => `<button role="switch" aria-checked="${session[id]}" data-stg-switch="${id}">${switches[id][0]}<i></i></button><small>${switches[id][1]}</small>`
  const marker = (id: keyof typeof routes) => `<button class="btn" data-stg-route="${id}" disabled>${routes[id]}</button>`
  return `<div class="stg-tools">
    <section><h2>Quick Tools</h2>
      <p>Find your existing files in Windows or review the hardware available to the game.</p>
      <div class="stg-routes">
        <button class="btn" data-stg-tool="Game">Open Game Folder</button>
        <button class="btn" data-stg-tool="Saves">Open Saves Folder</button>
        <button class="btn" data-downloads>Downloads and updates</button>
        <button class="btn" data-stg-tool="Mods">Open Mods Folder</button>
        <button class="btn" data-tab="System">View System Information</button>
      </div>
      <h3>Troubleshooting</h3><p>Review recent messages or find logs to share when reporting a problem.</p>
      <div class="stg-routes"><button class="btn" data-tab="Logs">View Recent Logs</button>
        <button class="btn" data-action="open-logs">Open Log Folder</button></div>
    </section>
    <section><h2>Performance Testing</h2>
      <button role="switch" aria-checked="${!!state.config.launch.performanceRecording}" data-stg-tool="Recording" aria-describedby="stg-help">Performance Recording<i></i></button>
      <p id="stg-help">Records FPS, stuttering and hardware usage to help identify performance problems. Leave this off for normal gameplay. Applies on your next launch.</p>
      <strong id="stg-status"></strong>
      <p>1. Turn recording on before Play. Approve the Windows prompt to capture frame times.</p>
      <p>2. Keyboard markers are immediate. Hold the shortcut briefly while the game has focus. The Start Test Route button instead waits five seconds.</p>
      <details><summary>In-game markers · this launcher session</summary>
      <p>Confirmation sound after a saved hotkey</p><div class="stg-routes">${['Off','Quiet','Medium'].map((label,i)=>`<button class="btn" data-stg-tool="Cue" data-level="${i}" aria-pressed="${String(i)===cueLevel}">${String(i)===cueLevel?'✓ ':''}${label}</button>`).join('')}</div>
      <p>Top row numbers 1 route start, 2 route end, 3 stutter, 4 late texture, 5 visual glitch, 6 general event. Route end keeps recording active. Choose another combination if a mod uses these keys.</p>
      <div class="stg-routes">${['Shift','Alt','Off'].map(mode => `<button class="btn" data-stg-tool="Keys" data-marker-mode="${mode}" aria-pressed="${mode === keyMode}">${mode === keyMode ? '✓ ' : ''}${mode === 'Off' ? 'Shortcuts off' : 'Ctrl + ' + mode + ' + 1–6'}</button>`).join('')}</div>
      </details>
      <div class="stg-routes">${marker('RouteStart')}${marker('RouteEnd')}</div>
      <details><summary>Mark an event while parked</summary><div class="stg-routes">${marker('Gameplay')}${marker('City')}${marker('Texture')}${marker('Pedestrian')}${marker('Stutter')}</div></details>
      <p>3. Save before quitting. Wait for confirmation, then close the game normally. Check status again after analysis.</p>
      <div class="stg-routes">${marker('Finish')}<button class="btn" data-stg-route="Status">Check Recording Status</button>
      <button class="btn" data-stg-route="Open">Open Recorded Results</button></div>
      <p role="status" id="stg-feedback">${esc(feedback)}</p></section>
    <section><details><summary>Advanced Diagnostics</summary>
      <p>Developer tools for troubleshooting. They may reduce performance, work independently of recording and reset when you close the launcher.</p>
      ${toggle('engine')}${toggle('observe')}${toggle('audit')}${toggle('card')}${toggle('second')}
      <button class="btn" data-jump-settings="advanced">Advanced settings</button></details></section>
    </div>`
}
const verified = new WeakMap<HTMLButtonElement,string>()
export function syncSession() {
  const active = playing()
  for (const key of document.querySelectorAll<HTMLButtonElement>('[data-marker-mode]')) key.disabled = pending || active || state.starting
  if (active && !wasPlaying) { finished = false; feedback = '' }
  wasPlaying = active
  const on = !!state.config.launch.performanceRecording
  const status = el('stg-status')
  if (status) status.textContent = !on ? 'Off' : !active ? 'On for next launch' :
    finished ? 'Writer stopped · check results after exit' : 'Recording requested · check status to verify'
  for (const b of document.querySelectorAll<HTMLButtonElement>('[data-stg-route]')) {
    b.disabled = pending || (!['Open','Status'].includes(b.dataset.stgRoute ?? '') && (!on || !active || finished))
  }
  for (const b of document.querySelectorAll<HTMLButtonElement>('[data-worker],[data-stg-switch]')) b.disabled = state.starting
  const toggle = document.querySelector<HTMLButtonElement>('[data-stg-tool="Recording"]')
  if (toggle) {
    if (toggle.isConnected && !verified.has(toggle)) {
      verified.set(toggle,'Checking recording components…')
      const result = (message:string) => {
        verified.set(toggle,message)
        if (toggle.isConnected) syncSession()
      }
      void invoke('recording_available',{config:state.config}).then(()=>result(''), e=>result(String(e)))
    }
    const reason = verified.get(toggle)
    if (reason) {
      if (status) status.textContent = reason + (on ? ' Switch off to continue.' : '')
      for (const b of document.querySelectorAll<HTMLButtonElement>('[data-stg-route]')) b.disabled = true
    }
    toggle.disabled = (!!reason && !on) || pending || state.starting || !!state.process?.active || !!state.savingCount
    toggle.setAttribute('aria-checked', String(on))
  }
  const label = el('stg-feedback')
  if (label && label.textContent !== feedback) label.textContent = feedback
}
export async function sessionClick(button: HTMLButtonElement, redraw: () => void) {
  const { worker: choice, stgSwitch: key, stgRoute: action } = button.dataset
  const tool = button.dataset.stgTool
  if (tool && !pending) {
    pending = true
    syncSession()
    try {
      if (tool === 'Cue' && button.dataset.level) {
        feedback=await invoke<string>('stg_diagnostics',{action:'Cue:'+button.dataset.level})
        cueLevel=button.dataset.level
        for(const b of document.querySelectorAll<HTMLButtonElement>('[data-stg-tool=Cue]')){
          const chosen=b.dataset.level===cueLevel
          b.setAttribute('aria-pressed',String(chosen))
          b.textContent=(chosen?'✓ ':'')+(b.textContent??'').replace(/^✓ /,'')
        }
      } else if (tool === 'Keys' && button.dataset.markerMode) {
        const mode = button.dataset.markerMode
        feedback = await invoke<string>('stg_diagnostics', { action: 'Keys:' + mode })
        keyMode = mode
        for (const b of document.querySelectorAll<HTMLButtonElement>('[data-marker-mode]')) {
          const chosen = b.dataset.markerMode === mode
          b.setAttribute('aria-pressed',String(chosen))
          b.textContent = (chosen ? '✓ ' : '') + (b.textContent ?? '').replace(/^✓ /,'')
        }
      } else if (tool === 'Recording') {
        const launch = state.config.launch
        const before = !!launch.performanceRecording
        launch.performanceRecording = !before
        try { await saveConfig() } catch (error) { launch.performanceRecording = before; throw error }
        feedback = before ? 'Recording off for normal play.' : 'Saved. Start the game to begin recording.'
      } else if (tool === 'Saves') await openSavesFolder(state.config.paths.dataDir)
      else if (tool === 'Mods') await invoke('open_mods_folder', { config: state.config, kind: 'default' })
      else if (tool === 'Game') await invoke('stg_game_folder', {config: state.config})
    } finally { pending = false; syncSession() }
  } else if (choice || key) {
    if (choice && workerProfiles.includes(choice)) session.profile = choice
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
    try {
      feedback = await invoke<string>('stg_diagnostics', { action })
      if (action === 'Finish') finished = true
      if (action === 'RouteStart') feedback = 'Start marker saved. Begin driving.'
      if (action === 'RouteEnd') feedback = 'End marker saved. Finish and Save Recording before quitting.'
    }
    catch (error) { feedback = String(error) }
    finally { pending = false; syncSession() }
  }
}
