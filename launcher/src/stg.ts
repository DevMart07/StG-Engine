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

export const logo = new URL('../../branding/StG-Engine-14.4.png', import.meta.url).href
export const session = { profile: 'auto', engine: false, observe: false, second: false, audit: false, card: false }
const workerProfiles = ['auto', 'A', 'B', 'C']
export function worker() {
  return session.profile === 'auto' ? (state.config.launch.console === 'series-x' ? 'A' : 'B') : session.profile
}

function workers() {
  const names: Record<string, string> = { auto: 'By console', A: 'Steady', B: 'Adaptive', C: 'Inherited' }
  const descriptions: Record<string, string> = {
    A: 'Four regular loading workers with no burst helpers.',
    B: 'On this PC, two regular workers and up to two helpers when reads back up.',
    C: 'Keeps inherited LARP variables, including overrides set in Windows.',
  }
  const effective = worker()
  return `<div class="stg-workers" role="group" aria-label="DirectStorage workers">
    ${workerProfiles.map(p => `<button data-worker="${p}" aria-pressed="${session.profile === p}"><b>${p === 'auto' ? 'Auto' : p}</b><span>${names[p]}</span></button>`).join('')}
  </div><small>${session.profile === 'auto' ? (effective === 'A' ? 'Auto selects A for Series X.' : 'Auto selects B for adaptive loading on this console.') : 'Profile ' + effective + '.'} ${descriptions[effective]}</small>`
}

export function home() {
  return `<section class="stg-home">
    <div class="stg-hero" aria-label="StG Engine artwork">
      <stg-artwork></stg-artwork>
      <img src="${logo}" alt="StG" draggable="false">

      <div class="stg-emblem">ENGINE</div>
      <div class="stg-version">${bannerVersion}</div>
      <div class="stg-hardware" id="stg-hardware"></div>
    </div>
    <div class="stg-panels" aria-label="Game setup">
      <section><h2>${icons.setup}Console</h2><div id="stg-console"></div><small id="stg-display"></small></section>
      <section class="loading-panel"><h2>${icons.settings}Game loading</h2><div id="stg-worker">${workers()}</div></section>
      <section><h2>${icons.console}Rendering</h2><div id="stg-render"></div>
        <button class="stg-link" data-jump-settings="graphics">Graphics settings ${icons.chevron}</button>
        <button class="stg-link" data-stg-tool="Achievements">Achievements ${icons.chevron}</button></section>
      <dialog class="achievement-view" aria-label="Achievements">
        <header><h2>Achievements</h2><button class="btn" type="button" data-stg-tool="CloseAchievements">Close</button></header>
        <div role="status" id="achievement-progress"></div>
      </dialog>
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
let padMarkers = false
let wasPlaying = false
const playing = () => !!state.process?.active && state.process.kind === 'play'
export function tools() {
  const toggle = (id: keyof typeof switches) => `<button role="switch" aria-checked="${session[id]}" data-stg-switch="${id}">${switches[id][0]}<i></i></button><small>${switches[id][1]}</small>`
  const marker = (id: keyof typeof routes) => `<button class="btn" data-stg-route="${id}" disabled>${routes[id]}</button>`
  return `<div class="stg-tools">
    <section class="tool-recording"><header class="tool-heading"><h2>Gameplay recording</h2><strong id="stg-status"></strong></header>
      <button role="switch" aria-checked="${!!state.config.launch.performanceRecording}" data-stg-tool="Recording" aria-describedby="stg-help">Performance Recording<i></i></button>
      <button class="btn sm" data-downloads id="stg-recording-components" hidden>Recording installation and repair</button><p id="stg-help">Records FPS, stuttering and hardware usage to help identify performance problems. Leave this off for normal gameplay. Applies on your next launch.</p>

      <details><summary>In-game markers · this launcher session</summary>
      <p>Confirmation sound after a saved hotkey</p><div class="stg-routes">${['Off','Quiet','Medium'].map((label,i)=>`<button class="btn" data-stg-tool="Cue" data-level="${i}" aria-pressed="${String(i)===cueLevel}">${String(i)===cueLevel?'✓ ':''}${label}</button>`).join('')}</div>
      <p>Top row numbers 1 route start, 2 route end, 3 stutter, 4 late texture, 5 visual glitch, 6 general event, 7 late pedestrian. Route end keeps recording active. Choose another combination if a mod uses these keys.</p>
      <div class="stg-routes">${['Shift','Alt','Off'].map(mode => `<button class="btn" data-stg-tool="Keys" data-marker-mode="${mode}" aria-pressed="${mode === keyMode}">${mode === keyMode ? '✓ ' : ''}${mode === 'Off' ? 'Shortcuts off' : 'Ctrl + ' + mode + ' + 1–7'}</button>`).join('')}</div>
      <button role="switch" aria-checked="${padMarkers}" data-stg-tool="Pad">Controller markers<i></i></button>
      <p>With an XInput controller, hold Back and tap LB for a late pedestrian or RB for a late texture. The game also receives these buttons. Leave this off if they conflict with your controls.</p>
      </details>
      <div class="stg-routes">${marker('RouteStart')}${marker('RouteEnd')}</div>
      <details><summary>Mark an event while parked</summary><div class="stg-routes">${marker('Gameplay')}${marker('City')}${marker('Texture')}${marker('Pedestrian')}${marker('Stutter')}</div></details>
      <p>Park safely, then finish and save. Wait for verification before closing the game.</p>
      <div class="stg-routes">${marker('Finish')}<button class="btn" data-stg-route="Status">Check Recording Status</button>
      <button class="btn" data-stg-route="Open">Open Recorded Results</button></div>
      <p role="status" id="stg-feedback">${esc(feedback)}</p>
    <details class="tool-advanced"><summary>Advanced diagnostics</summary>
      <p>Developer tools for troubleshooting. They may reduce performance, work independently of recording and reset when you close the launcher.</p>
      ${toggle('engine')}${toggle('observe')}${toggle('audit')}${toggle('card')}${toggle('second')}
      <button class="btn" data-jump-settings="advanced">Advanced settings</button></details></section>
    <aside class="tool-utilities" aria-label="Folders and troubleshooting">
      <section><h2>Folders</h2><div class="tool-action-list">
        <button class="btn" data-stg-tool="Game">Game files</button>
        <button class="btn" data-stg-tool="Saves">Saves</button>
        <button class="btn" data-stg-tool="Mods">Mods</button>
        <button class="btn" data-action="open-logs">Log folder</button>
      </div></section>
      <section><h2>Troubleshooting</h2><div class="tool-action-list">
        <button class="btn" data-tab="Logs">Recent logs</button>
        <button class="btn" data-tab="System">System information</button>
        <button class="btn" data-downloads>Downloads and updates</button>
      </div></section>
    </aside>
    </div>`
}
const verified = new WeakMap<HTMLButtonElement,string>()
export function syncSession() {
  const active = playing()
  for (const key of document.querySelectorAll<HTMLButtonElement>('[data-marker-mode], [data-stg-tool="Pad"]')) key.disabled = pending || active || state.starting
  if (active && !wasPlaying) { finished = false; feedback = '' }
  wasPlaying = active
  const on = !!state.config.launch.performanceRecording
  const status = el('stg-status')
  if (status) status.textContent = !on ? 'Off' : !active ? 'On for next launch' :
    finished ? 'Recording saved · open results' : 'Recording requested · check status to verify'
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
    const components = el('stg-recording-components')
    if (components) components.hidden = !reason || reason === 'Checking recording components…'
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
interface AchievementProgress {
  source: string
  entries: { name: string; description: string; percent: number; points: number | null }[]
  total: number | null
  unlocked: number
  earned: number | null
  available: number | null
}

async function showAchievements() {
  const panel = document.querySelector<HTMLDialogElement>('.achievement-view')
  const content = el('achievement-progress')
  if (!panel || !content) return
  panel.showModal()
  content.textContent = 'Reading achievement progress…'
  try {
    const data = await invoke<AchievementProgress | null>('stg_achievements', { config: state.config })
    if (!data) {
      content.textContent = 'No compatible achievement progress was found. Your existing mod can still track achievements in the game.'
      return
    }
    const progress = data.total
      ? `<strong>${data.unlocked} of ${data.total} unlocked · ${Math.round(100 * data.unlocked / data.total)}%</strong>
        <progress value="${data.unlocked}" max="${data.total}" aria-label="Achievements unlocked"></progress>`
      : `<strong>${data.unlocked} unlocked in the available records</strong><p>A matching catalog is unavailable. Total completion and points are unknown.</p>`
    const points = data.available === null ? '' : `<p>${data.earned} of ${data.available} points</p>`
    content.innerHTML = `<small>${esc(data.source)}</small>${progress}${points}
      <ul>${data.entries.map(item => `<li><div><strong>${esc(item.name)}</strong><p>${esc(item.description)}</p></div>
        <span>${item.percent === 100 ? 'Unlocked' : item.percent ? item.percent + '%' : 'Locked'}${item.points === null ? '' : ' · ' + item.points + ' pts'}</span></li>`).join('')}</ul>`
  } catch (error) {
    content.textContent = String(error)
  }
}

export async function sessionClick(button: HTMLButtonElement, redraw: () => void) {
  const { worker: choice, stgSwitch: key, stgRoute: action } = button.dataset
  const tool = button.dataset.stgTool
  if (tool === 'Achievements') return showAchievements()
  if (tool === 'CloseAchievements') {
    button.closest('dialog')?.close()
    return
  }
  if (tool && !pending) {
    pending = true
    syncSession()
    try {
      if (tool === 'Pad') {
        feedback = await invoke<string>('stg_diagnostics', { action: 'Pad:' + (padMarkers ? 'Off' : 'On') })
        padMarkers = !padMarkers
        button.setAttribute('aria-checked', String(padMarkers))
      } else if (tool === 'Cue' && button.dataset.level) {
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
        try {
          await saveConfig()
        } catch (error) {
          launch.performanceRecording = before
          throw error
        } finally {
          // The write resolves before its queue clears savingCount.
          await state.configQueue
        }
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
      if (action === 'Finish') finished = feedback.startsWith('Recording saved and verified.')
      if (action === 'RouteStart') feedback = 'Start marker saved. Begin driving.'
      if (action === 'RouteEnd') feedback = 'End marker saved. Finish and Save Recording before quitting.'
    }
    catch (error) { feedback = String(error) }
    finally { pending = false; syncSession() }
  }
}
