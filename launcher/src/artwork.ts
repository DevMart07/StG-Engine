import { icons } from './controls'

const scenes = ['Harbour','Orbit','Causeway','Palms','Expressway','Afterhours']
const preference = 'stg.artwork.v1'
const local = new Map<number, string>()
let auto = true
let current = 0
try {
  const saved = JSON.parse(localStorage.getItem(preference) ?? '{}')
  if (Number.isInteger(saved.index) && scenes[saved.index]) current = saved.index
  auto = saved.auto !== false
} catch { /* Defaults also work when storage is disabled. */ }

function save() {
  try { localStorage.setItem(preference, JSON.stringify({index:current,auto})) } catch { /* Session only */ }
}

// The browser's compositor owns the timer. No polling, frame callbacks or timers while unmounted.
class StgArtwork extends HTMLElement {
  private serial = 0
  private inView = new IntersectionObserver(entries => {
    this.toggleAttribute('data-paused', !entries.at(-1)?.isIntersecting)
  })
  connectedCallback() {
    this.innerHTML = `<div class="stg-scene" aria-hidden="true">${scenes.map(()=>'<i></i>').join('')}</div>
      <div class="art-strip" role="group" aria-label="Home artwork">
        ${scenes.map((name,i)=>`<button type="button" title="${name}" data-scene="${i}"></button>`).join('')}
        <button type="button" title="Artwork settings" aria-label="Artwork settings" data-art-settings>${icons.settings}</button>
      </div>
      <dialog class="art-settings" aria-label="Home artwork">
        <header><strong>Home artwork</strong><button class="btn" type="button" data-close>Close</button></header>
        <label><input type="checkbox" data-auto> Rotate every 30 seconds</label>
        <small>Turn rotation off to keep your selection. Reduced motion also pauses rotation.</small>
        <div class="art-picker">${scenes.map((name,i)=>`<button type="button" class="btn" data-scene="${i}">${name}</button>`).join('')}</div>
        <small>Replace the selected scene for this session with an image you have permission to use.</small>
        <input type="file" accept="image/png,image/jpeg,image/webp" aria-label="Local artwork">
        <button class="btn" type="button" data-reset>Restore selected scene</button>
        <output role="status"></output>
      </dialog>`
    const dialog = this.querySelector('dialog')!
    const rotate = this.querySelector<HTMLInputElement>('[data-auto]')!
    rotate.checked = auto
    rotate.onchange = () => { auto=rotate.checked; this.select(current); save() }
    this.querySelector<HTMLButtonElement>('[data-art-settings]')!.onclick=()=>dialog.showModal()
    this.querySelector<HTMLButtonElement>('[data-close]')!.onclick=()=>dialog.close()
    const file = dialog.querySelector<HTMLInputElement>('input[type=file]')!
    const status = dialog.querySelector('output')!
    file.onchange = async () => {
      const item = file.files?.[0]
      if (!item) return
      file.value = ''
      if (!['image/png','image/jpeg','image/webp'].includes(item.type) || item.size > 12*1024*1024) {
        status.textContent='Choose PNG, JPEG or WebP up to 12 MiB.'
        return
      }
      const ticket = ++this.serial
      const next = URL.createObjectURL(item)
      try {
        const image = new Image()
        image.src = next
        await image.decode()
        if (image.naturalWidth*image.naturalHeight > 12000000) throw Error()
        if (!this.isConnected || ticket!==this.serial) return
        this.replaceScene(next)
        status.textContent='Local image ready.'
      } catch {
        status.textContent='Choose a readable image up to 12 megapixels.'
      } finally {
        if (!Array.from(local.values()).includes(next)) URL.revokeObjectURL(next)
      }
    }
    this.querySelector<HTMLButtonElement>('[data-reset]')!.onclick=()=>this.replaceScene()
    this.querySelectorAll<HTMLButtonElement>('[data-scene]').forEach(button=>{
      button.onclick=()=>{this.select(Number(button.dataset.scene));save()}
    })
    this.onanimationend=e=>{
      if (e.animationName==='art-time' && e.target===this.querySelector('.art-strip b') && auto)
        this.select((current+1)%scenes.length)
    }
    this.inView.observe(this)
    this.select(current)
  }
  disconnectedCallback(){this.serial++;this.inView.disconnect()}
  private replaceScene(next?:string){
    const old=local.get(current)
    if (old) URL.revokeObjectURL(old)
    if (next) local.set(current,next)
    else local.delete(current)
    this.select(current)
  }
  private select(index:number) {
    this.serial++
    current=index
    this.dataset.active=String(index)
    this.toggleAttribute('data-auto',auto)
    this.querySelectorAll<HTMLElement>('.stg-scene > i').forEach((layer,i)=>{
      layer.style.backgroundImage=local.has(i)?'url("'+local.get(i)+'")':''
      layer.classList.toggle('show',i===index)
    })
    this.querySelectorAll<HTMLButtonElement>('[data-scene]').forEach(b=>{
      const i=Number(b.dataset.scene)
      const label=scenes[i]+(local.has(i)?' · Local':'')
      b.setAttribute('aria-label',label)
      b.setAttribute('aria-pressed',String(i===index))
      b.classList.toggle('past',i<index)
      if (b.closest('.art-strip')) {
        b.title=label
        b.replaceChildren()
        if (i===index) b.append(document.createElement('b'))
      } else b.textContent=label
    })
    this.querySelector<HTMLButtonElement>('[data-reset]')!.disabled=!local.has(index)
    this.querySelector('output')!.textContent=''
  }
}
customElements.define('stg-artwork',StgArtwork)

