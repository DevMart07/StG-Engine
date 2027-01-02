import { stgVersion } from './release'
import { open } from '@tauri-apps/plugin-dialog'
import { Channel, invoke } from '@tauri-apps/api/core'
import { state } from './state'
import { esc } from './ui'
import { formatBytes } from './render'
import { refreshMods } from './pages/mods'
import { startup, modTitle, eventName, preferences, savePreferences, blocked, updateError, updateStatus, updateStatusRefresh, type Item, type Row, type Provider } from './startup-updates'

type Meter = {received:number, remaining:number, speed:number, eta:number|null, verifying:boolean}
const descriptions:Record<string,string> = {
 'vise_core.dll':'Required for VISE plugins · requires a matching xinput proxy',
 'ViceHook.dll':'Compatibility bridge for Kerosene',
 'Kerosene.asi':'Gameplay menu hosted by ViceHook · keep its data folder',
 'Achievements.dll':'Achievement integration · native loader',
 'Vise_RPC_V2.asi':'Discord presence · VISE',
 'vise-luau.asi':'Script runtime · VISE',
 'vise-vfs.asi':'File overrides · VISE',
 'vise-mnk.asi':'Keyboard and mouse · VISE',
 'Vise_Performance_Diagnostics.asi':'Performance recording · VISE + PresentMon · manage in Tools'
}
export function downloads(manage=false){
 if(document.querySelector('.stg-library')) return
 const dialog=document.createElement('dialog')
 dialog.className='stg-library stg-downloads'
 dialog.setAttribute('aria-label',manage?'Manage mods':'Downloads and updates')
 const title=manage?'Manage mods':'Updates &amp; downloads'
 dialog.innerHTML=`<header><h2>${title}</h2><button class="btn" data-do="close">Close</button></header>
 <strong>StG Engine · ${stgVersion}</strong>
 <p><span id="last-check"></span></p>
 <div><select aria-label="Release channel"><option value="stable">Stable</option><option value="development">Development</option><option value="experimental">Experimental</option></select>
 <button class="btn" data-do="check">Check for updates</button>
 <button class="btn" data-do="mod-check">Check for mod updates</button>
 <button class="btn" data-do="all" disabled>Update all</button>
 <label><input type="checkbox"> Pause downloads while playing</label></div>
 <section id="automatic" ${manage?'hidden':''}>
 <label><input type="checkbox" data-pref="engine"> Check StG at startup</label>
 <label><input type="checkbox" data-pref="mods"> Check mods at startup</label>
 <label><input type="checkbox" data-pref="install"> Install verified managed updates automatically</label>
 <small>StG setup requires a restart. Manual mods stay under your control.</small>
 </section>
 <div id="feed-status"></div>
 <output aria-live="polite"></output>
 <progress hidden></progress><div id="package-actions" hidden><button class="btn" data-do="pause">Pause</button><button class="btn" data-do="cancel">Cancel</button></div>
 <section id="signed-packages"></section>
 <section id="official"></section>
 <div ${manage?'':'hidden'}>
 <section id="inventory"></section></div>`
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
 const official=dialog.querySelector<HTMLElement>('#official')!
 const prefs=preferences()
 const feedStatus=dialog.querySelector<HTMLElement>('#feed-status')!
 for(const input of dialog.querySelectorAll<HTMLInputElement>('[data-pref]')){
   const key=input.dataset.pref as keyof typeof prefs
   input.checked=prefs[key]
   input.onchange=()=>{prefs[key]=input.checked;savePreferences(prefs)}
 }
 let providers:Provider[]=[]
 let online=false, applying=false
 const skip=new Set<string>()
 const selected=()=>providers.filter(p=>p.manual===false&&providerUpdate(p)&&!skip.has(p.id))
 function showProviders(){
   official.innerHTML=providers.map((p,n)=>{
    if(!manage&&!online&&!providerUpdate(p))return ''
    const target=providerUpdate(p)
    return `<article><b>${modTitle(p.id)}</b> · ${esc(p.channel)}
    <small>Installed · ${esc(p.installed)} | Latest · ${esc(p.latest||'Unchecked')}</small>
    <small>${esc(updateStatus(p.status))}</small>
    ${target?`<button class="btn" data-do="provider" data-index="${n}" data-action="update">Update to ${esc(target)}</button>`:''}
    ${target&&p.manual===false?`<label><input type="checkbox" data-batch="${p.id}" ${skip.has(p.id)?'':'checked'}> Include in Update all</label>`:''}
    ${manage?p.actions.filter(action=>action!=='update').map(action=>`<button class="btn" data-do="provider" data-index="${n}" data-action="${esc(action)}">${esc(action[0].toUpperCase()+action.slice(1))}</button>`).join(' '):''}
    <details><summary>Other versions</summary>${p.versions?.filter(v=>v!==p.installed&&v!==target).map(v=>`<button class="btn" data-do="provider" data-index="${n}" data-action="version" data-version="${esc(v)}">Install ${esc(v)}</button>`).join(' ')??''}</details>
    <button class="btn" data-do="notes" data-index="${n}">Release notes</button>
    <button class="btn" data-do="project" data-index="${n}">Project</button></article>`}).join('')
 }
 official.onchange=e=>{
   const el=e.target as HTMLInputElement
   if(el.dataset.batch){if(el.checked)skip.delete(el.dataset.batch);else skip.add(el.dataset.batch);draw()}
 }
 let providerTicket=0
 async function discover(check:boolean){
   const ticket=++providerTicket
   online=false;providers=[];official.textContent=check?'Checking official releases…':'Checking installed components…'
   try{
     const result=await invoke<Provider[]>('provider_check',{online:check})
     if(ticket!==providerTicket)return
          providers=result
     if(check){
       startup.providers=result
       if(startup.messageSource==='components'){
         startup.message=''
         startup.messageSource=''
       }
     }
     online=check;showProviders();renderStatus()
   }catch(e){if(ticket===providerTicket)official.textContent='Unavailable · '+String(e)}
   draw()
 }
 function providerUpdate(p:Provider){
   return p.actions.includes('update') ? p.update_version : ''
 }
 function providerTarget(p:Provider,action:string){
   if(action==='update')return providerUpdate(p)
   if(action==='repair')return p.installed
   if(action==='rollback')return p.previous??''
   return p.latest
 }
 async function installProvider(p:Provider,action:string,chosen?:string){
   ensureIdle()
   const version=chosen??providerTarget(p,action)
   if((action==='version'?!p.versions?.includes(version):!p.actions.includes(action))||!version) throw Error('Check compatibility again.')
   const progress=new Channel<string>()
   progress.onmessage=m=>{
     say(modTitle(p.id)+' · '+m)
     const percentage=/^Downloading (\d+)%$/.exec(m)
     if(percentage){meter.max=100;meter.value=Number(percentage[1])}
     else meter.removeAttribute('value')
   }
   applying=true;actions.hidden=meter.hidden=false;meter.removeAttribute('value')
   const pauseButton=actions.querySelector<HTMLButtonElement>('[data-do=pause]')!
   pauseButton.hidden=true
   try{
     say('Checking '+modTitle(p.id)+'…')
     return await invoke<string>('provider_apply',{id:p.id,action,version,progress})
   }finally{
     applying=false;meter.hidden=actions.hidden=true;pauseButton.hidden=false
   }
 }
 async function refreshProviderResults(check:boolean){
   await discover(check)
   if(state.tab==='Mods')await refreshMods().catch(()=>{})
 }
 const stamp=()=>last.textContent='Last check · '+(localStorage.getItem('stg.check.'+channel.value)||'Never')
 stamp()
 let busy=false
 let epoch=0
 let items:Item[]=[]
 let rows:Row[]=[]
 let ready=new Set<string>()
 let retry=''
 let outputText=''
 let engineStatus=''
 let statusTimer: number | undefined
 function renderStatus(){
   window.clearTimeout(statusTimer)
   output.textContent=updateStatus(outputText)
   feedStatus.textContent=updateStatus(engineStatus)
   const delay=updateStatusRefresh([outputText,engineStatus,...providers.map(p=>p.status)])
   if(delay!==undefined&&dialog.isConnected)statusTimer=window.setTimeout(()=>{
     showProviders()
     renderStatus()
   },delay)
 }
 const say=(text:string)=>{outputText=text;renderStatus()}
 const eligible=()=>items.filter(i=>(!manage||i.id!=='engine')&&rows.some(r=>r.name===i.id && r.status==='Compatible update available'))
   .sort((a,b)=>Number(a.id==='engine')-Number(b.id==='engine'))
 function lock(value:boolean){
   busy=value
   channel.disabled=value
   pause.disabled=value
   dialog.querySelectorAll('button').forEach(b=>b.disabled=value && !actions.contains(b))
   all.disabled=value||startup.busy||blocked()||!(eligible().length+selected().length)
 }
 function draw(){
   all.disabled=busy||startup.busy||blocked()||!(eligible().length+selected().length)
   list.innerHTML=rows.map((r,index)=>`<article><b>${esc(r.name)}</b> · ${esc(r.version)}<small>${esc(descriptions[r.name]||'')} · ${esc(r.status)}</small>${r.local ? `<button class="btn" data-do="local" data-index="${index}">${r.local==='remove'?'Remove from plugins':'Install reviewed local ASI'}</button>` : ''}</article>`).join('')
   packages.innerHTML=items.map((i,index)=>{
     const row=rows.find(r=>r.name===i.id)
     if(manage?i.id==='engine':i.id!=='engine'&&row?.status!=='Compatible update available')return ''
     const remove=i.id!=='engine'&&row?.status==='Up to date'
     const enabled=!!row && ['Compatible update available','Ready to install','Up to date'].includes(row.status)
     const apply=ready.has(i.sha256)
     const label=remove?'Remove from plugins':apply?(i.id==='engine'?'Install and restart':'Install'):retry===i.id?'Resume / Retry':'Download'
     return `<article><b>${esc(modTitle(i.id))} · ${esc(i.version)}</b> · ${formatBytes(i.size)}
       <small>${esc(i.date)} · ${esc(i.notes)} · ${manage?esc(i.dependencies.join(', ')||'No additional dependencies'):esc(row?.status||'Checking compatibility')}</small>
       ${enabled?`<button class="btn" data-do="${remove?'remove':apply?'apply':'fetch'}" data-index="${index}">${label}</button>`:esc(row?.status||'Waiting for compatibility check')}</article>`
   }).join('')
 }
 async function inventory(){
    const ticket=++epoch
    const result=await invoke<Row[]>('catalog_inventory',{config:state.config})
    if(ticket!==epoch)return
    rows=result.filter(r=>!['Kerosene.asi','vise_core.dll'].includes(r.name));draw()
 }
 channel.onchange=()=>{engineStatus='';localStorage.setItem(pref,channel.value);items=[];startup.items=[];startup.feed='';ready.clear();rows=[];stamp();draw();void inventory().catch(e=>say(String(e)));say('Check the selected channel to refresh compatibility.')}
 pause.onchange=()=>localStorage.setItem('stg.pause',String(pause.checked))
 dialog.oncancel=e=>{if(busy)e.preventDefault()}
 dialog.onclose=()=>dialog.remove()
 function ensureIdle(){
    if(blocked())throw Error('Finish the current operation before installing.')
 }
 async function fetchItem(i:Item){
   actions.hidden=meter.hidden=false;meter.max=i.size;meter.value=0;retry=i.id
   const progress=new Channel<Meter>()
   progress.onmessage=m=>{
     meter.value=m.received
     say(modTitle(i.id)+' · '+(m.verifying?'Verifying':'Downloading')+' · '+formatBytes(m.remaining)+' left'+(m.speed?' · '+formatBytes(m.speed)+'/s':'')+(m.eta?' · '+m.eta+'s left':''))
   }
   say('Starting '+modTitle(i.id)+'…')
   const path=await invoke<string|null>('catalog_fetch',{id:i.id,digest:i.sha256,pause:pause.checked,progress})
   actions.hidden=meter.hidden=true
   if(!path){retry='';throw Error('Download cancelled')}
   ready.add(i.sha256);retry=''
 }
 dialog.onclick=async e=>{
   const button=(e.target as HTMLElement).closest('button')
   const op=button?.dataset.do
   if(!op)return
   if(op==='cancel'&&applying){await invoke('provider_cancel').catch(e=>say(String(e)));return}
   if(op==='pause'||op==='cancel'){await invoke('catalog_control',{cancel:op==='cancel'}).catch(e=>say(String(e)));return}
   if(busy||(startup.busy&&op!=='close'))return
   if(op==='close'){
     dialog.close();dialog.remove()

     return
   }
   lock(true)
   try {
     const i=items[Number(button?.dataset.index)]
     if(op==='notes'||op==='project'){
       const p=providers[Number(button?.dataset.index)]
       await invoke('open_link',{name:'provider-'+p.id+(op==='notes'?'-notes':'')})
     }else if(op==='provider'){
       const p=providers[Number(button?.dataset.index)]
       const action=button!.dataset.action!
       const target=button!.dataset.version??providerTarget(p,action)
       if(!window.confirm(action.toUpperCase()+' · '+modTitle(p.id)+' '+target+'?'+(p.manual?' This adopts a manual installation. StG will back up the affected originals for restoration on removal.':'')+' Review the release and close the game before proceeding.'))return
       try{
         say(await installProvider(p,action,target))
       }finally{await refreshProviderResults(online)}
     }else if(op==='local'){
       const row=rows[Number(button?.dataset.index)]
       const file=row.local==='install'?await open({filters:[{name:'Reviewed plugin',extensions:['asi']}]}):null
       if(row.local==='install' && !file)return
       if(!window.confirm((file?'Install ':'Remove from active plugins · ')+row.name+'? Check dependent scripts and mods before continuing.'))return
       say(await invoke<string>('catalog_local',{id:row.name,file}))
       await inventory()
       if(state.tab==='Mods')await refreshMods()
     }else if(op==='mod-check'){
       await discover(true)
       say(providers.filter(p=>p.status.startsWith('Check failed')).map(p=>modTitle(p.id)+' · '+p.status).join('\n')||'Official mod check finished.')
       localStorage.setItem('stg.check.'+channel.value,new Date().toLocaleString());stamp()
     }else if(op==='check'){
       items=[];rows=[];epoch++;ready.clear();draw();say('Checking official releases…')
       const [feed]=await Promise.allSettled([
          invoke<{items:Item[]}>('catalog_check',{channel:channel.value}),
          discover(true)
       ])
       localStorage.setItem('stg.check.'+channel.value,new Date().toLocaleString());stamp()
       if(feed.status==='fulfilled')items=feed.value.items.filter(p=>p.id!=='game')
       const summary=feed.status==='rejected'?updateError(feed.reason):items.length?'Verified release metadata · review each package':'No packages for this channel.'
       startup.channel=channel.value;startup.items=items;startup.feed=summary;startup.message='';startup.messageSource='';engineStatus=summary; say('')
       try{await inventory()}catch(e){say(summary+'\nInventory unavailable · '+String(e))}
     }else if(op==='all'){
       ensureIdle()
       await inventory()
       const batch=eligible()
       const external=selected().sort((a,b)=>Number(b.id==="vise")-Number(a.id==="vise"))
       if(!batch.length&&!external.length)return say(providers.filter(p=>p.status.startsWith('Check failed')).map(p=>modTitle(p.id)+' · '+p.status).join('\n')||'No updates available for this installation.')
       const plan=[
         ...external.map(p=>modTitle(p.id)+' '+providerUpdate(p)),
         ...batch.map(p=>modTitle(p.id)+' '+p.version)
       ]
       if(!window.confirm('Verify and apply these updates in order?\n'+plan.join('\n')+'\nEach change is separate. Setup closes the launcher if included.'))return
       const results:string[]=providers.filter(p=>p.status.startsWith('Check failed')).map(p=>modTitle(p.id)+' · '+p.status)
       let cancelled=false
       try{
         for(const p of external){
           const label=modTitle(p.id)+' '+providerUpdate(p)
           if(cancelled || blocked()){
             results.push(label+' · Skipped. Resume when ready.')
             continue
           }
           try{
             results.push(label+' · '+await installProvider(p,'update'))
           }catch(error){
             cancelled=/^Download cancelled$/.test(String(error))
             results.push(label+' · Failed. '+String(error))
           }
         }
         for(const p of batch){
           const label=modTitle(p.id)+' '+p.version
           if(cancelled || blocked()){
             results.push(label+' · Skipped. Resume when ready.')
             continue
           }
           try{
             if(!ready.has(p.sha256))await fetchItem(p)
             ensureIdle()
             say('Installing '+modTitle(p.id)+'…')
             const message=await invoke<string>('catalog_apply',{id:p.id,digest:p.sha256,remove:false})
             results.push(label+' · '+(message||'Applied'))
             if(p.id==='engine')break
           }catch(error){
             cancelled=/^Download cancelled$/.test(String(error))
             results.push(label+' · Failed. '+String(error))
           }
         }
       }finally{
         try{
           if(external.length)await refreshProviderResults(online)
           else if(batch.length){await inventory();if(state.tab==='Mods')await refreshMods()}
         }catch(error){results.push('Inventory refresh failed. '+String(error))}
         say(results.join('\n'))
       }
     }else if(op==='fetch'){
       await fetchItem(i)
       say(i.id==='engine'?'Restart required. Install to open verified setup.':'Verified. Review before installing.')
     }else if(i){
       ensureIdle()
       if(!window.confirm((op==='remove'?'Remove from active plugins · ':i.id==='engine'?'Close StG and open verified setup · ':'Install · ')+i.id+' '+i.version+'?'))return
       say(await invoke<string>('catalog_apply',{id:i.id,digest:i.sha256,remove:op==='remove'}))
       if(i.id!=='engine'){await inventory();if(state.tab==='Mods')await refreshMods()}
     }
   }catch(error){say(String(error))}
   finally{actions.hidden=meter.hidden=true;draw();lock(false)}
 }
 function startupState(){
   if(!dialog.isConnected)return
   channel.disabled=startup.busy
   dialog.querySelectorAll<HTMLButtonElement>('button:not([data-do=close])').forEach(b=>b.disabled=startup.busy)
   if(startup.busy){say(startup.progress);return}
   draw()
   stamp()
   if(startup.channel===channel.value){items=startup.items;engineStatus=startup.feed;draw()}
   say(startup.message)
   if(startup.providers.length){providers=startup.providers;online=providers.some(p=>!!p.latest||p.status.includes('Check failed'));showProviders();draw();renderStatus()}
   else void discover(false)
   void inventory().catch(e=>say(String(e)))
 }
 window.addEventListener(eventName,startupState)
  dialog.addEventListener('close',()=>{
   window.removeEventListener(eventName,startupState)
   window.clearTimeout(statusTimer)
 },{once:true})
 dialog.showModal()
 startupState()
}
