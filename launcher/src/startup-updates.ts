import { Channel, invoke } from '@tauri-apps/api/core'
import { state } from './state'

export type Provider = {id:string,versions?:string[],previous?:string,installed:string,latest:string,update_version:string,channel:string,status:string,actions:string[],manual:boolean}
export type Item = {id:string, version:string, date:string, notes:string, size:number, sha256:string, dependencies:string[], mods:string}
export type Row = {local:string, name:string, version:string, status:string}
type Preferences = {engine:boolean,mods:boolean,install:boolean}
const key='stg.auto.v10'
export function preferences():Preferences {
 try {
   // Migrate only the three new switches, leaving channel and other preferences intact.
   const saved=localStorage.getItem(key)
   const opts=saved===null ? {engine:true,mods:true,install:true} : JSON.parse(saved)
   if(saved===null)localStorage.setItem(key,JSON.stringify(opts))
   return {engine:opts.engine===true,mods:opts.mods===true,install:opts.install===true}
 } catch {return {engine:false,mods:false,install:false}}
}
export function savePreferences(value:Preferences){localStorage.setItem(key,JSON.stringify(value))}
export function updateError(error:unknown){
 const text=String(error)
 if(/paused.*(?:gameplay|resume)|retry after closing the game/i.test(text))return 'Paused for gameplay. Updates continue after the game closes.'
 if(/GitHub rate limit/i.test(text))return text
 if(/download cancelled/i.test(text))return 'Download cancelled.'
 if(/No authorised StG feed/.test(text))return 'No StG feed configured. Official mod checks remain available.'
 if(/verification|digest|signatur|sha-?256|integrity|invalid distribution|tamper|expired|signing key/i.test(text))return 'Security verification failed. Check the release source before retrying.'
 return 'Update source unavailable. Retry when connected. '+text
}
const retryTag = /GitHub rate limit reached\. \[retry-until=(\d+)\]/g
export function updateStatus(text: string, now = Date.now()){
 return text.replace(retryTag, (_, seconds) => {
   const remaining = Number(seconds) * 1000 - now
   return remaining > 0
     ? 'GitHub rate limit reached. Retry in about ' + Math.ceil(remaining / 60000) + ' min.'
     : 'Retry available. Check GitHub again.'
 })
}
export function updateStatusRefresh(texts: string[], now = Date.now()){
 const upcoming = texts.flatMap(text => Array.from(text.matchAll(retryTag), m => Number(m[1]) * 1000 - now))
   .filter(delay => delay > 0)
 return upcoming.length ? Math.min(60000, ...upcoming) : undefined
}

export function blocked(){
 return !!(state.process?.active||state.starting||state.savingCount||state.runtimeBusy||state.modsBusy||state.stopping||state.updateInstalling||state.setupBusy||state.editingProfile)
}
export const startup={busy:false,channel:'',message:'',messageSource:'' as ''|'engine'|'components',items:[] as Item[],providers:[] as Provider[],feed:'',progress:''}
export const eventName='stg:update-status'
function status(text:string){
 startup.progress=text
 window.dispatchEvent(new Event(eventName))
}
export const modTitle=(id:string)=>id==='engine'?'StG Engine':id==='vise'?'VISE':id==='kerosene'?'Kerosene':id==='rpc'?'STGZ Rich Presence':id==='recording'?'Performance Recording':id.replace(/\.asi$/i,'').replaceAll('_',' ')
const discoveryInterval = 30 * 60 * 1000
let nextDiscovery = 0
let discoveryTimer: number | undefined
let deferred = false
let resumeRequested = false
let pending: {channel:string, providers:Provider[], engine:Item|undefined} | undefined

export function scheduleStartupUpdates(){
 if(discoveryTimer !== undefined)return
 const schedule = () => {
   discoveryTimer = window.setTimeout(async () => {
     try { await startupUpdates() }
     finally { schedule() }
   }, discoveryInterval)
 }
 schedule()
 return startupUpdates()
}

export function resumeStartupUpdates(){
 if(startup.busy){resumeRequested=true;return}
 if(deferred)return startupUpdates()
}

async function applyDiscovered(plan: NonNullable<typeof pending>) {
 const {channel:selected, engine:item} = plan
 const canApply = () => {
   if(!preferences().install || (localStorage.getItem('stg.channel')||'development')!==selected)return false
   if(blocked() || document.querySelector('dialog[open],.stg-downloads')){
     deferred=true
     return false
   }
   return true
 }
 const pause = (error: unknown) => /paused.*(?:gameplay|resume)|retry after closing the game/i.test(String(error))
 while(plan.providers.length){
   const p=plan.providers[0]
   if(!preferences().mods){plan.providers.length=0;break}
   if(!canApply())return
   try{
     startup.messageSource='components'
     const progress=new Channel<string>()
     progress.onmessage=m=>status(modTitle(p.id)+' · '+m)
     status('Downloading '+modTitle(p.id)+'…')
     const result=await invoke<string>('provider_apply',{id:p.id,action:'auto_update',version:p.update_version,progress})
     startup.message=result
   }catch(e){
     startup.message=updateError(e)
     if(pause(e)||blocked()){deferred=true;return}
   }
   // The native transaction remains the authority for compatibility and ownership.
   // Keep the remaining candidates from this check for after gameplay.
   plan.providers.shift()
   try {
     const installed=await invoke<Provider[]>('provider_check',{online:false})
     startup.providers=startup.providers.map(p=>p.status?.startsWith("Check failed:") ? p : installed.find(r=>r.id===p.id)||p)
     for(const p of plan.providers){
       startup.providers=startup.providers.map(row=>row.id===p.id?p:row)
     }
     if(state.tab==='Mods')await (await import('./pages/mods')).refreshMods()
   }catch(e){startup.message=updateError(e)}
 }
 if(!item||!preferences().engine||!canApply())return
 const declined='stg.declined.'+selected
 if(localStorage.getItem(declined)===item.sha256){
   startup.feed='Verified release deferred. Install manually in Updates when ready.'
   return
 }
 const rows=await invoke<Row[]>('catalog_inventory',{config:state.config})
 if(!rows.some(r=>r.name==='engine'&&r.status==='Compatible update available'))return
 const handoff='stg.handoff.'+selected
 if(localStorage.getItem(handoff)===item.sha256){
   startup.feed='Previous setup did not finish. Retry manually.'
   return
 }
 const progress=new Channel<{received:number,verifying:boolean}>()
 progress.onmessage=m=>status(m.verifying?'Verifying StG…':'Downloading StG · '+Math.floor(m.received/item.size*100)+'%')
 if(!canApply())return
 let file: string|null
 try{
   file=await invoke<string|null>('catalog_fetch',{id:item.id,digest:item.sha256,pause:true,progress})
 }catch(e){
   if(pause(e)||blocked()){deferred=true;startup.feed=updateError(e);return}
   throw e
 }
 if(!canApply()||!file||!preferences().engine)return
 startup.feed='Restart required. Verified setup is ready.'
 if(!window.confirm('Restart required for StG '+item.version+'. Close this launcher and start verified setup now? You can also install later in Updates.')){
   localStorage.setItem(declined,item.sha256)
   return
 }
 if(!canApply())return
 localStorage.setItem(handoff,item.sha256)
 status('Installing StG…')
 await invoke('catalog_apply',{id:item.id,digest:item.sha256,remove:false})
}

export async function startupUpdates(){
 if(startup.busy||(!deferred&&Date.now()<nextDiscovery))return
 if(blocked()||document.querySelector('dialog[open],.stg-downloads')){
   deferred=true
   return
 }
 deferred=false
 const prefs=preferences()
 const selected=localStorage.getItem('stg.channel')||'development'
 if(pending?.channel!==selected || !prefs.install)pending=undefined
 if(!prefs.engine&&!prefs.mods)return
 startup.channel=selected
 startup.busy=true
 try{
   if(!pending){
     startup.message=''
     startup.messageSource=''
     startup.feed=''
     nextDiscovery=Date.now()+discoveryInterval
     status('Checking for updates…')
     const [feed,mods]=await Promise.allSettled([
       prefs.engine?invoke<{items:Item[]}>('catalog_check',{channel:selected}):null,
       prefs.mods?invoke<Provider[]>('provider_check',{online:true}):null
     ])
     localStorage.setItem('stg.check.'+selected,new Date().toLocaleString())
     startup.items=feed.status==='fulfilled'&&feed.value
       ?feed.value.items.filter(i=>i.id==='engine'||(prefs.mods&&i.id!=='game')):[]
     startup.feed=feed.status==='rejected'?updateError(feed.reason):
       prefs.engine&&!startup.items.some(i=>i.id==='engine')?'StG · No new release listed.':''
     startup.providers=mods.status==='fulfilled'?(mods.value||[]):[]
     if(mods.status==='rejected'){
       startup.message=updateError(mods.reason)
       startup.messageSource='components'
     }
     if(!prefs.install)return
     pending={channel:selected,engine:startup.items.find(i=>i.id==='engine'),providers:startup.providers.filter(
       p=>p.manual===false&&p.update_version&&p.actions.includes('update'))}
   }
   await applyDiscovered(pending)
   if(!deferred)pending=undefined
 }catch(e){startup.message=updateError(e);startup.messageSource='engine';pending=undefined}
 finally{
   startup.busy=false
   status('')
   if(resumeRequested){
     resumeRequested=false
     if(deferred&&!blocked())void startupUpdates()
   }
 }
}