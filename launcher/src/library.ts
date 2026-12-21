import { invoke } from '@tauri-apps/api/core'
import { open } from '@tauri-apps/plugin-dialog'
import { state } from './state'
import { changePath } from './paths'


export function showLibrary() {
  if (document.querySelector('.stg-library')) return
  const dialog = document.createElement('dialog')
  dialog.className = 'stg-library'
  dialog.setAttribute('aria-labelledby', 'library-title')
  dialog.innerHTML = `<header><h2 id="library-title">Game library</h2><button class="btn" data-op="close">Close</button></header>
    <strong role="status"></strong><p></p>
    <div><button class="btn" data-op="folder">Locate folder</button>
    <button class="btn" data-op="exe">Select executable</button>
    <button class="btn" data-op="verify">Verify files</button>
    </div><small>Registers your existing build 1.0.2.1 in place. No game files will be copied or removed.</small>`
  document.body.append(dialog)
  const title = dialog.querySelector('strong')!
  const info = dialog.querySelector('p')!
  const button = (op:string) => dialog.querySelector<HTMLButtonElement>('[data-op="'+op+'"]')!
  let busy = false
  function sync() {
    dialog.querySelectorAll('button').forEach(b => b.disabled = busy || (!!state.process?.active && b.dataset.op !== 'close'))
    button('verify').disabled ||= !state.config.paths.gameDir
  }
  function status(label:string, detail:string) { title.textContent = label; info.textContent = detail }
  const current = state.config.paths.gameDir
  status(!!state.process?.active ? 'Running' : !current ? 'Game not registered' :
    state.pathStates.gameDir.state === 'error' ? 'Installation problem' :
    state.ready ? 'Ready to play' : 'Existing game located', current || 'Choose the existing game folder or executable. No files are copied.')
  sync()
  dialog.oncancel = e => { if (busy) e.preventDefault() }
  dialog.onclose = () => dialog.remove()
  dialog.onclick = async e => {
    const op = (e.target as HTMLElement).closest('button')?.dataset.op
    if (!op) return
    if (busy) return
    if (op === 'close') return dialog.close()
    if (!!state.process?.active || state.editingProfile || state.updateInstalling) return
    busy = true
    sync()
    try {
      let path = state.config.paths.gameDir
      if (op !== 'verify') {
        const selected = await open(op === 'folder' ? {directory:true} : {filters:[{name:'Game executable',extensions:['exe']}]})
        if (!selected) return
        path = selected
      }
      status('Verifying',path)
      const folder = await invoke<string>('library_locate',{path})
      if (op !== 'verify' && !await changePath('gameDir',folder)) throw Error('Could not register '+folder+'. Locate the folder again.')
      status(state.ready ? 'Ready to play' : 'Existing game located',folder+' · Build and required startup files checked. Close to continue.')
    } catch (error) {
      status('Installation problem',String(error))
    } finally { busy = false; sync() }
  }
  dialog.showModal()
}
