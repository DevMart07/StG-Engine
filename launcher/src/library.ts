import { invoke } from '@tauri-apps/api/core'
import { open } from '@tauri-apps/plugin-dialog'
import { state } from './state'
import { changePath } from './paths'
import { esc } from './ui'
import type { Page } from './views'

const scene = new URL('./artwork/boulevard.png', import.meta.url).href

function render() {
  const folder = state.config.paths.gameDir
  const label = state.process?.active ? 'Running' : !folder ? 'Game not registered'
    : state.pathStates.gameDir.state === 'error' ? 'Installation problem'
      : state.ready ? 'Ready to play' : 'Existing game located'
  return '<section class="library-page"><article class="library-game hub-card">' +
    '<div class="library-image" style="background-image:url(' + scene + ')"></div>' +
    '<div class="library-info"><h2>Registered installation</h2><strong id="library-status" role="status">' + label + '</strong>' +
    '<p id="library-path">' + esc(folder || 'Choose the game folder already on this PC.') + '</p>' +
    '<div class="library-actions"><button class="btn primary" data-op="folder">Locate folder</button> ' +
    '<button class="btn" data-op="exe">Select executable</button> ' +
    '<button class="btn" data-op="verify">Verify files</button></div>' +
    '<small>StG checks supported build 1.0.2.1 and registers it in place.</small></div></article>' +
    '<aside class="hub-card library-help"><h2>Your files stay where they are</h2>' +
    '<p>Use Verify files to check the registered build and required startup files. Find saves and backups on the Saves page.</p>' +
    '<button class="btn" data-tab="Saves">Open Saves</button></aside></section>'
}

function mounted() {
  const page = document.querySelector<HTMLElement>('.library-page')
  if (!page) return
  const message = page.querySelector<HTMLElement>('#library-status')!
  const path = page.querySelector<HTMLElement>('#library-path')!
  const buttons = page.querySelectorAll<HTMLButtonElement>('[data-op]')
  let busy = false
  function sync() {
    for (const button of buttons) {
      button.disabled = busy || !!state.process?.active || state.editingProfile || state.updateInstalling
        || (button.dataset.op === 'verify' && !state.config.paths.gameDir)
    }
  }
  sync()
  page.onclick = async event => {
    const button = (event.target as Element).closest<HTMLButtonElement>('button[data-op]')
    if (!button || button.disabled || busy || state.process?.active || state.editingProfile || state.updateInstalling) return
    busy = true
    sync()
    try {
      let selected = state.config.paths.gameDir
      if (button.dataset.op !== 'verify') {
        const picked = await open(button.dataset.op === 'folder'
          ? { directory: true } : { filters: [{ name: 'Game executable', extensions: ['exe'] }] })
        if (!picked) return
        selected = picked
      }
      message.textContent = 'Verifying files…'
      path.textContent = selected
      const folder = await invoke<string>('library_locate', { path: selected })
      if (button.dataset.op !== 'verify' && !await changePath('gameDir', folder)) {
        throw Error('Could not register the folder. Select it again.')
      }
      message.textContent = 'Build and startup files verified'
      path.textContent = folder
    } catch (error) {
      message.textContent = 'Could not verify installation'
      path.textContent = String(error)
    } finally {
      busy = false
      sync()
    }
  }
}

export const libraryPage: Page = { render, mounted }
