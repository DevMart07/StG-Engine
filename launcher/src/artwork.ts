import { reducedMotion } from './motion'
import { invoke } from '@tauri-apps/api/core'
import { icons } from './controls'

const scenes = ['Boulevard','Sentinel','Forest','Wreck','Observatory','Underpass','Coast']
const builtins = scenes.length
const rotationMs = 30_000
const folderImages = new Map<number,string>()
let loaded=false
let savedName=''
let elapsed=0
const preference = 'stg.artwork.v1'
const local = new Map<number, string>()
let auto = true
let current = 0
try {
  const saved = JSON.parse(localStorage.getItem(preference) ?? '{}')
  if (Number.isInteger(saved.index) && scenes[saved.index]) current = saved.index
  savedName=typeof saved.file==='string' ? saved.file : ''
  auto = saved.auto !== false
} catch { /* Defaults also work when storage is disabled. */ }

function save() {
  try { localStorage.setItem(preference, JSON.stringify({index:current,auto,file:folderImages.has(current)?scenes[current]:''})) } catch { /* Session only */ }
}

// One deadline owns rotation. The compositor only draws its progress.
class StgArtwork extends HTMLElement {
  private serial = 0
  private progress?: Animation
  private deadline?: number
  private startedAt = 0
  private loading=false
  private pause=()=>{
    const paused=!this.isConnected||document.hidden||document.documentElement.matches('.stg-running,.stg-hidden')||
      this.hasAttribute('data-paused')||!!this.querySelector('dialog[open]')
    if(!paused&&!loaded&&!this.loading) void this.refresh()
    const rotating = auto && !reducedMotion()
    this.toggleAttribute('data-rotating', rotating)
    if(paused || !rotating) {
      this.stopClock()
      return
    }
    if (this.deadline !== undefined) return
    const remaining = rotationMs - elapsed
    if (remaining <= 0) {
      this.select((current + 1) % scenes.length)
      return
    }
    this.startedAt = performance.now()
    this.progress?.play()
    this.deadline = window.setTimeout(() => {
      this.stopClock()
      this.pause()
    }, remaining)
  }
  private stopClock() {
    if (this.deadline === undefined) return
    window.clearTimeout(this.deadline)
    this.deadline = undefined
    elapsed = Math.min(rotationMs, elapsed + performance.now() - this.startedAt)
    if (this.progress) {
      this.progress.pause()
      this.progress.currentTime = elapsed
    }
  }
  private activity=new MutationObserver(this.pause)
  private inView = new IntersectionObserver(entries => {
    this.toggleAttribute('data-paused', !entries.at(-1)?.isIntersecting)
    this.pause()
  })
  connectedCallback() {
    this.setAttribute('data-paused', '')
    this.activity.observe(document.documentElement,{attributes:true,attributeFilter:['class']})
    this.inView.observe(this)
    document.addEventListener('visibilitychange',this.pause)
    document.addEventListener('stg-motion-change',this.pause)
    this.draw()
  }
  private draw(){
    this.innerHTML = `<div class="stg-scene" aria-hidden="true">${scenes.map(()=>'<i></i>').join('')}</div>
      <div class="art-strip" role="group" aria-label="Home artwork">
        ${scenes.map((_,i)=>`<button type="button" data-scene="${i}"></button>`).join('')}
        <button type="button" title="Artwork settings" aria-label="Artwork settings" data-art-settings>${icons.settings}</button>
      </div>
      <dialog class="art-settings" aria-label="Home artwork">
        <header><strong>Home artwork</strong><button class="btn" type="button" data-close>Close</button></header>
        <label><input type="checkbox" data-auto> Rotate every 30 seconds</label>
        <small>Turn rotation off to keep your selection. The launcher’s reduced-motion preference also pauses rotation.</small>
        <div class="art-picker">${scenes.map((_,i)=>`<button type="button" class="btn" data-scene="${i}"></button>`).join('')}</div>
        <div class="art-files">
          <button type="button" class="btn" data-folder>Open artwork folder</button>
          <button type="button" class="btn" data-refresh>Refresh artwork</button>
        </div>
        <small>Up to six banners from the first twelve PNG, WebP or JPEG files. 8 MiB each, 24 MiB total. Recommended 2560 × 800. Keep subjects centred.</small>
        <small>Replace the selected scene for this session with an image you have permission to use.</small>
        <input type="file" accept="image/png,image/jpeg,image/webp" aria-label="Local artwork">
        <button class="btn" type="button" data-reset>Restore selected scene</button>
        <output class="art-location" data-art-location></output>
        <output role="status"></output>
      </dialog>`
    const dialog = this.querySelector('dialog')!
    const rotate = this.querySelector<HTMLInputElement>('[data-auto]')!
    rotate.checked = auto
    rotate.onchange = () => { auto=rotate.checked; this.select(current); save() }
    this.querySelector<HTMLButtonElement>('[data-art-settings]')!.onclick=()=>{dialog.showModal();this.pause()}
    dialog.onclose=this.pause
    this.querySelector<HTMLButtonElement>('[data-folder]')!.onclick=async()=>{
      try {
        const [path] = await invoke<string[]>('artwork_folder', { open: true })
        const location = dialog.querySelector<HTMLOutputElement>('[data-art-location]')!
        location.textContent = path
        status.textContent = 'Banner folder opened.'
      } catch {
        status.textContent = 'Cannot open the banner folder. Check access.'
      }
    }
    this.querySelector<HTMLButtonElement>('[data-refresh]')!.onclick=()=>void this.refresh()
    this.querySelector<HTMLButtonElement>('[data-close]')!.onclick=()=>dialog.close()
    const file = dialog.querySelector<HTMLInputElement>('input[type=file]')!
    const status = dialog.querySelector<HTMLOutputElement>('output[role=status]')!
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
    this.select(current,elapsed)
  }
  private async refresh(){
    if(this.loading||document.documentElement.classList.contains('stg-running'))return
    this.loading=true
    const next=new Map<string,string>()
    let total=0,pixels=0
    try{
      const names=await invoke<string[]>('artwork_folder',{open:false})
      for(const name of names){
        if(!this.isConnected||document.documentElement.classList.contains('stg-running'))return
        if(next.size===6)break
        let url=''
        try{
          const bytes=await invoke<ArrayBuffer>('artwork_read',{name})
          if(total+bytes.byteLength>24*1024*1024)continue
          const type=/\.png$/i.test(name)?'image/png':/\.webp$/i.test(name)?'image/webp':'image/jpeg'
          url=URL.createObjectURL(new Blob([bytes],{type}))
          const image=new Image()
          image.src=url
          await image.decode()
          const size=image.naturalWidth*image.naturalHeight
          if(!size||size>8000000||pixels+size>24000000)continue
          total+=bytes.byteLength
          pixels+=size
          next.set(name,url)
          url=''
        }catch{/* Ignore broken or removed files. */}finally{if(url)URL.revokeObjectURL(url)}
      }
      if(!this.isConnected)return
      const dialog=this.querySelector('dialog')!
      const reopen=dialog.open
      const chosen=loaded?(folderImages.has(current)?scenes[current]:''):savedName
      loaded=true
      if(next.size||folderImages.size){
        if(reopen)dialog.close()
        for(const url of folderImages.values())URL.revokeObjectURL(url)
        folderImages.clear()
        for(const [i,url] of local)if(i>=builtins){URL.revokeObjectURL(url);local.delete(i)}
        scenes.length=builtins
        for(const [name,url] of next){folderImages.set(scenes.length,url);scenes.push(name)}
        next.clear()
        if(chosen)current=Math.max(0,scenes.indexOf(chosen))
        elapsed=0
        this.draw()
        if(reopen){this.querySelector('dialog')!.showModal();this.pause()}
      }
      this.querySelector('output[role=status]')!.textContent=folderImages.size+' custom banners loaded. '+(names.length-folderImages.size)+' skipped.'
    }catch{loaded=true;this.querySelector('output[role=status]')!.textContent='Cannot read artwork folder. Check access and refresh.'}
    finally{this.loading=false;for(const url of next.values())URL.revokeObjectURL(url)}
  }
  disconnectedCallback(){
    this.stopClock()
    this.progress?.cancel()
    this.serial++
    this.inView.disconnect()
    this.activity.disconnect()
    document.removeEventListener('visibilitychange',this.pause)
    document.removeEventListener('stg-motion-change',this.pause)
  }
  private replaceScene(next?:string){
    const old=local.get(current)
    if (old) URL.revokeObjectURL(old)
    if (next) local.set(current,next)
    else local.delete(current)
    this.select(current)
  }
  private select(index:number,resume=0) {
    this.stopClock()
    this.progress?.cancel()
    this.progress=undefined
    elapsed=Math.min(rotationMs,resume)
    this.serial++
    current=index
    this.dataset.active=String(index)
    this.toggleAttribute('data-auto',auto)
    this.querySelectorAll<HTMLElement>('.stg-scene > i').forEach((layer,i)=>{
      const url=local.get(i)??folderImages.get(i)
      layer.style.backgroundImage=url?'url("'+url+'")':''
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
        if (i===index) {
          const fill = document.createElement('b')
          fill.setAttribute('aria-hidden', 'true')
          b.append(fill)
        }
      } else b.textContent=label
    })
    if(auto){
      const fill=this.querySelector<HTMLElement>('.art-strip b')!
      this.progress=fill.animate([
        { transform:'scaleX(0)' },
        { transform:'scaleX(1)' },
      ],{duration:rotationMs,fill:'both',easing:'linear'})
      this.progress.pause()
      this.progress.currentTime=elapsed
    }
    this.pause()
    this.querySelector<HTMLButtonElement>('[data-reset]')!.disabled=!local.has(index)
    this.querySelector('output[role=status]')!.textContent=''
  }
}
customElements.define('stg-artwork',StgArtwork)
