import { open } from '@tauri-apps/plugin-dialog'
import { Channel, invoke } from '@tauri-apps/api/core'
import { state } from './state'
import { esc } from './ui'
import { formatBytes } from './render'
import { refreshMods } from './pages/mods'
import { showLibrary } from './library'

type Item = {id:string, version:string, date:string, notes:string, size:number, sha256:string, dependencies:string[], mods:string}
type Row = {local:string, name:string, version:string, status:string}
type Meter = {received:number, remaining:number, speed:number, eta:number|null, verifying:boolean}
const descriptions:Record<string,string> = {
 'vise_core.dll':'Required for VISE plugins · requires a matching xinput proxy',
 'ViceHook.dll':'Optional loader for the existing Kerosene menu',
 'Kerosene.asi':'Gameplay menu hosted by ViceHook · keep its data folder',
 'Achievements.dll':'Achievement integration · native loader',
 'Vise_RPC_V2.asi':'Discord presence · VISE',
 'vise-luau.asi':'Script runtime · VISE',
 'vise-vfs.asi':'File overrides · VISE',
 'vise-mnk.asi':'Keyboard and mouse · VISE',
 'Vise_Performance_Diagnostics.asi':'Performance recording · VISE + PresentMon · manage in Tools'
}
export function downloads(){
 if(document.querySelector('.stg-library')) return
 const dialog=document.createElement('dialog')
 dialog.className='stg-library stg-downloads'
 dialog.setAttribute('aria-label','Downloads and updates')
 dialog.innerHTML=`<header><h2>Updates &amp; downloads</h2><button class="btn" data-do="close">Close</button></header>
 <strong>StG Engine · 0.1.0-dev.8C</strong>
 <p><span id="last-check"></span> · Review updates before installing.</p>
 <div><select aria-label="Release channel"><option value="stable">Stable</option><option value="development">Development</option><option value="experimental">Experimental</option></select>
 <button class="btn" data-do="check">Check for updates</button>
 <button class="btn" data-do="all" disabled>Update all</button>
 <label><input type="checkbox"> Pause downloads while playing</label></div>
 <output aria-live="polite">Check StG, managed plugins and the official stable VISE release together.</output>
 <progress hidden></progress><div id="package-actions" hidden><button class="btn" data-do="pause">Pause</button><button class="btn" data-do="cancel">Cancel</button></div>
 <section id="signed-packages"></section>
 <div><button class="btn" data-do="library">Game library</button><button class="btn" data-do="system">System · Dependencies</button></div>
 <small id="runtime-summary"></small>
 <header><h3>Components and mods</h3></header>
 <output id="vise-result"></output><small>VISE manual releases · github.com/letilav0/VISE/releases<br>Check ABI and mod compatibility before replacing your loader.</small><small>Manage enabled items in Mods. Manual components stay in their existing folders.</small>
 <section id="inventory"></section>`
 document.body.append(dialog)
 const channel=dialog.querySelector('select')!
 const pause=dialog.querySelector('input')!
 const output=dialog.querySelector('output')!
 const meter=dialog.querySelector('progress')!
 const actions=dialog.querySelector<HTMLElement>('#package-actions')!
 const packages=dialog.querySelector<HTMLElement>('#signed-packages')!
 const list=dialog.querySelector<HTMLElement>('#inventory')!
 const pref='stg.channel'
 channel.value=localStorage.getItem(pref)||'development'
 if (!channel.value) channel.value='development'
 pause.checked=localStorage.getItem('stg.pause')!=='false'
 const all=dialog.querySelector<HTMLButtonElement>('[data-do="all"]')!
 const last=dialog.querySelector<HTMLElement>('#last-check')!
 const vise=dialog.querySelector<HTMLElement>('#vise-result')!
 const stamp=()=>last.textContent='Last check · '+(localStorage.getItem('stg.check.'+channel.value)||'Never')
 stamp()
 let busy=false
 let epoch=0
 let items:Item[]=[]
 let rows:Row[]=[]
 let ready=new Set<string>()
 let retry=''
 const say=(text:string)=>{output.textContent=text}
 const eligible=()=>items.filter(i=>rows.some(r=>r.name===i.id && r.status==='Compatible update available'))
   .sort((a,b)=>Number(a.id==='engine')-Number(b.id==='engine'))
 function lock(value:boolean){
   busy=value
   channel.disabled=value
   pause.disabled=value
   dialog.querySelectorAll('button').forEach(b=>b.disabled=value && !actions.contains(b))
   all.disabled=value||!eligible().length
 }
 function draw(){
   all.disabled=busy||!eligible().length
   list.innerHTML=rows.map((r,index)=>`<article><b>${esc(r.name)}</b> · ${esc(r.version)}<small>${esc(descriptions[r.name]||'')} · ${esc(r.status)}</small>${r.local ? `<button class="btn" data-do="local" data-index="${index}">${r.local==='remove'?'Remove from plugins':'Install reviewed local ASI'}</button>` : ''}</article>`).join('')
   packages.innerHTML=items.map((i,index)=>{
     const row=rows.find(r=>r.name===i.id)
     const remove=row?.status==='Up to date'
     const enabled=!!row && ['Compatible update available','Ready to install','Up to date'].includes(row.status)
     const apply=ready.has(i.sha256)
     const label=remove?'Remove from plugins':apply?(i.id==='engine'?'Install and restart':'Install'):retry===i.id?'Resume / Retry':'Download'
     return `<article><b>${esc(i.id)} · ${esc(i.version)}</b> · ${formatBytes(i.size)}
       <small>${esc(i.date)} · ${esc(i.notes)} · ${esc(i.dependencies.join(', ')||'No additional dependencies')} · ${esc(i.mods)}</small>
       ${enabled?`<button class="btn" data-do="${remove?'remove':apply?'apply':'fetch'}" data-index="${index}">${label}</button>`:esc(row?.status||'Waiting for compatibility check')}</article>`
   }).join('')
 }
 async function inventory(){
    const ticket=++epoch
    const result=await invoke<Row[]>('catalog_inventory',{config:state.config})
    if(ticket!==epoch)return
    rows=result;draw()
 }
 channel.onchange=()=>{localStorage.setItem(pref,channel.value);items=[];ready.clear();rows=[];stamp();draw();void inventory().catch(e=>say(String(e)));say('Check the selected channel to refresh compatibility.')}
 pause.onchange=()=>localStorage.setItem('stg.pause',String(pause.checked))
 dialog.oncancel=e=>{if(busy)e.preventDefault()}
 dialog.onclose=()=>dialog.remove()
 function ensureIdle(){
    if(state.process?.active||state.starting||state.savingCount||state.runtimeBusy||state.modsBusy||state.stopping||state.updateInstalling)throw Error('Finish the current operation before installing.')
 }
 async function fetchItem(i:Item){
   actions.hidden=meter.hidden=false;meter.max=i.size;meter.value=0;retry=i.id
   const progress=new Channel<Meter>()
   progress.onmessage=m=>{
     meter.value=m.received
     say(i.id+' · '+(m.verifying?'Verifying':'Downloading')+' · '+formatBytes(m.remaining)+' left'+(m.speed?' · '+formatBytes(m.speed)+'/s':'')+(m.eta?' · '+m.eta+'s left':''))
   }
   say('Starting '+i.id+'…')
   const path=await invoke<string|null>('catalog_fetch',{id:i.id,digest:i.sha256,pause:pause.checked,progress})
   actions.hidden=meter.hidden=true
   if(!path){retry='';throw Error('Download cancelled')}
   ready.add(i.sha256);retry=''
 }
 dialog.onclick=async e=>{
   const button=(e.target as HTMLElement).closest('button')
   const op=button?.dataset.do
   if(!op)return
   if(op==='pause'||op==='cancel'){await invoke('catalog_control',{cancel:op==='cancel'}).catch(e=>say(String(e)));return}
   if(busy)return
   if(['close','library','system'].includes(op)){
     dialog.close();dialog.remove()
     if(op==='library') showLibrary()
     if(op==='system') document.querySelector<HTMLButtonElement>('.nav [data-tab="System"]')?.click()
     return
   }
   lock(true)
   try {
     const i=items[Number(button?.dataset.index)]
     if(op==='local'){
       const row=rows[Number(button?.dataset.index)]
       const file=row.local==='install'?await open({filters:[{name:'Reviewed plugin',extensions:['asi']}]}):null
       if(row.local==='install' && !file)return
       if(!window.confirm((file?'Install ':'Remove from active plugins · ')+row.name+'? Check dependent scripts and mods before continuing.'))return
       say(await invoke<string>('catalog_local',{id:row.name,file}))
       await inventory()
       if(state.tab==='Mods')await refreshMods()
     }else if(op==='check'){
       items=[];rows=[];epoch++;ready.clear();draw();say('Checking signed catalog…')
       vise.textContent='Checking VISE…'
       const [feed,release]=await Promise.allSettled([
          invoke<{items:Item[]}>('catalog_check',{channel:channel.value}),
          invoke<string>('stg_component_status')
       ])
       vise.textContent=release.status==='fulfilled'?release.value:'VISE unavailable · '+String(release.reason)
       localStorage.setItem('stg.check.'+channel.value,new Date().toLocaleString());stamp()
       if(feed.status==='fulfilled')items=feed.value.items.filter(p=>p.id!=='game')
       const summary=feed.status==='rejected'?'StG and managed plugins unavailable · '+String(feed.reason):items.length?'Authenticated catalog · review each package':'No packages for this channel.'
       say(summary)
       try{await inventory()}catch(e){say(summary+'\nInventory unavailable · '+String(e))}
     }else if(op==='all'){
       ensureIdle()
       await inventory()
       const batch=eligible()
       if(!batch.length)return say('No compatible updates available for this installation.')
       if(!window.confirm('Verify and apply these updates in order?\n'+batch.map(p=>p.id+' '+p.version).join('\n')+'\nEach change is separate. Setup closes the launcher if included.'))return
       const completed:string[]=[]
       try{
         for(const p of batch)if(!ready.has(p.sha256))await fetchItem(p)
         for(const p of batch){
           ensureIdle()
           say('Installing '+p.id+'…')
           await invoke('catalog_apply',{id:p.id,digest:p.sha256,remove:false})
           completed.push(p.id)
           if(p.id==='engine')return say('StG setup started.')
           await inventory()
         }
         say('Installed · '+completed.join(', '))
       }catch(e){say('Stopped · '+String(e)+'\nCompleted · '+(completed.join(', ')||'None'))}
       finally{if(completed.length&&state.tab==='Mods')await refreshMods()}
     }else if(op==='fetch'){
       await fetchItem(i)
       say('Verified. Review before installing.')
     }else if(i){
       ensureIdle()
       if(!window.confirm((op==='remove'?'Remove from active plugins · ':i.id==='engine'?'Close StG and open verified setup · ':'Install · ')+i.id+' '+i.version+'?'))return
       say(await invoke<string>('catalog_apply',{id:i.id,digest:i.sha256,remove:op==='remove'}))
       if(i.id!=='engine'){await inventory();if(state.tab==='Mods')await refreshMods()}
     }
   }catch(error){say(String(error))}
   finally{actions.hidden=meter.hidden=true;draw();lock(false)}
 }
 dialog.querySelector('#runtime-summary')!.textContent=state.packages.map(p=>p.id+' · '+p.status).join('   ') || 'Review required runtime packages under System.'
 dialog.showModal()
 void inventory().catch(e=>list.textContent=String(e))
}
