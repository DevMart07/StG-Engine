import { Channel, invoke } from '@tauri-apps/api/core'
import { open } from '@tauri-apps/plugin-dialog'
import { state } from './state'
import { formatBytes } from './render'
import { changePath } from './paths'

type Review = { destination: string, bytes: number, files: number, free: number }
type Plan = { path: string, parent: string, review: Review }

export function showLibrary(verifiedPackage?:string) {
  if (document.querySelector('.stg-library')) return
  const dialog = document.createElement('dialog')
  dialog.className = 'stg-library'
  dialog.setAttribute('aria-labelledby', 'library-title')
  dialog.innerHTML = `<header><h2 id="library-title">Game library</h2><button class="btn" data-op="close">Close</button></header>
    <strong role="status"></strong><p></p><progress hidden></progress>
    <div><button class="btn" data-op="folder">Locate folder</button>
    <button class="btn" data-op="exe">Select executable</button>
    <button class="btn" data-op="verify">Verify files</button>
    <button class="btn" data-op="zip">Install local ZIP</button>
    <button class="btn" data-op="install" hidden>Install</button>
    <button class="btn" data-op="cancel" hidden>Cancel installation</button></div>
    <small>Use your own trusted copy of build 1.0.2.1. Locate registers files in place. A ZIP must contain the game executable at its root. File checks cannot establish ownership or authenticity.</small>
    <small>Online downloads and updates await an authorised source.</small>`
  document.body.append(dialog)
  const title = dialog.querySelector('strong')!
  const info = dialog.querySelector('p')!
  const progress = dialog.querySelector('progress')!
  const button = (op:string) => dialog.querySelector<HTMLButtonElement>('[data-op="'+op+'"]')!
  let busy = false
  let plan: Plan | undefined
  function sync() {
    dialog.querySelectorAll('button').forEach(b => b.disabled = busy || (!!state.process?.active && b.dataset.op !== 'close'))
    button('verify').disabled ||= !state.config.paths.gameDir
    button('install').hidden = !plan || busy
    button('cancel').hidden = progress.hidden
    button('cancel').disabled = false
  }
  function status(label:string, detail:string) { title.textContent = label; info.textContent = detail }
  const current = state.config.paths.gameDir
  status(!!state.process?.active ? 'Running' : !current ? 'Game not installed' :
    state.pathStates.gameDir.state === 'error' ? 'Installation problem' :
    state.ready ? 'Ready to play' : 'Existing game located', current || 'Choose a game folder or install a package.')
  sync()
  dialog.oncancel = e => { if (busy) e.preventDefault() }
  dialog.onclose = () => dialog.remove()
  dialog.onclick = async e => {
    const op = (e.target as HTMLElement).closest('button')?.dataset.op
    if (!op) return
    if (op === 'cancel') {
      button(op).disabled = true
      try { await invoke('library_cancel') } catch (error) { info.textContent = String(error) }
      return
    }
    if (busy) return
    if (op === 'close') return dialog.close()
    if (!!state.process?.active || state.editingProfile || state.updateInstalling) return
    busy = true
    sync()
    try {
      let path = state.config.paths.gameDir
      if (op === 'zip' || op === 'install') {
        const channel = new Channel<number>()
        if (op === 'zip') {
          const archive = verifiedPackage || await open({filters:[{name:'Game package',extensions:['zip']}]})
          if (!archive) return
          const parent = await open({directory:true})
          if (!parent) return
          plan = undefined
          status('Verifying package', archive)
          const review = await invoke<Review>('library_package',{path:archive,parent,approve:null,progress:channel})
          plan = {path:archive,parent,review}
          status('Ready to install', review.destination + ' · ' + review.files + ' entries · ' +
            formatBytes(review.bytes) + ' required · ' + formatBytes(review.free) + ' free')
          return
        }
        if (!plan) return
        const {review,path:archive,parent} = plan
        plan = undefined
        progress.hidden = false
        progress.value = 0
        progress.max = review.bytes
        sync()
        status('Installing', review.destination)
        channel.onmessage = n => {
          progress.value = n
          status(n === review.bytes ? 'Verifying' : 'Installing', formatBytes(n)+' of '+formatBytes(review.bytes))
        }
        path = (await invoke<Review>('library_package',{path:archive,parent,approve:review.bytes,progress:channel})).destination
      } else if (op !== 'verify') {
        const selected = await open(op === 'folder' ? {directory:true} : {filters:[{name:'Game executable',extensions:['exe']}]})
        if (!selected) return
        path = selected
      }
      plan = undefined
      status('Verifying',path)
      const folder = await invoke<string>('library_locate',{path})
      if (op !== 'verify' && !await changePath('gameDir',folder)) throw Error('Could not register '+folder+'. Locate the folder again.')
      status(state.ready ? 'Ready to play' : 'Existing game located',folder+' · Build and required startup files checked. Close to continue.')
    } catch (error) {
      status(String(error).includes('cancelled') ? 'Installation cancelled' : 'Installation problem',String(error))
    } finally { busy = false; progress.hidden = true; sync() }
  }
  dialog.showModal()
  if (verifiedPackage && !state.process?.active) button('zip').click()
}
