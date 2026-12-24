import { Channel, invoke } from '@tauri-apps/api/core'
import { state } from './state'

export type Provider = {id:'vise'|'kerosene',installed:string,latest:string,update_version:string,channel:string,status:string,actions:string[],manual:boolean}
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
 if(/No authorised StG feed/.test(text))return 'No StG feed configured. Official mod checks remain available.'
 if(/verification|digest|signatur|sha-?256|integrity|invalid distribution|tamper|expired|signing key/i.test(text))return 'Security verification failed. Check the release source before retrying.'
 return 'Update source unavailable. Retry when connected. '+text
}
export function blocked(){
 return !!(state.process?.active||state.starting||state.savingCount||state.runtimeBusy||state.modsBusy||state.stopping||state.updateInstalling||state.setupBusy||state.editingProfile)
}
export const startup={busy:false,channel:'',message:'',items:[] as Item[],providers:[] as Provider[],feed:'',progress:''}
export const eventName='stg:update-status'
function status(text:string){
 startup.progress=text
 window.dispatchEvent(new Event(eventName))
}
export const modTitle=(id:string)=>id==='engine'?'StG Engine':id==='vise'?'VISE':id==='kerosene'?'Kerosene':id.replace(/\.asi$/i,'').replaceAll('_',' ')
const discoveryInterval = 30 * 60 * 1000
let nextDiscovery = 0
let discoveryTimer: number | undefined
let deferred = false
let declinedDigest: string | undefined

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
 if(deferred)return startupUpdates()
}

export async function startupUpdates(){
 if(startup.busy||(!deferred&&Date.now()<nextDiscovery))return
 if(blocked()||document.querySelector('dialog[open],.stg-downloads')){
   deferred=true
   return
 }
 deferred=false
 nextDiscovery=Date.now()+discoveryInterval
 const prefs=preferences()
 if(!prefs.engine&&!prefs.mods)return
 const selected=localStorage.getItem('stg.channel')||'development'
 startup.channel=selected
 startup.busy=true
 try{
   startup.message=''
   startup.feed=''
   status('Checking for updates…')
   const [feed,mods]=await Promise.allSettled([
     prefs.engine?invoke<{items:Item[]}>('catalog_check',{channel:selected}):null,
     prefs.mods?invoke<Provider[]>('provider_check',{online:true}):null
   ])
   localStorage.setItem('stg.check.'+selected,new Date().toLocaleString())
   if(feed.status==='fulfilled'&&feed.value){
     startup.items=feed.value.items.filter(i=>i.id==='engine'||(prefs.mods&&i.id!=='game'))
     startup.feed=startup.items.some(i=>i.id==='engine')?'':'StG · No new release listed.'
   }else if(feed.status==='rejected')startup.feed=updateError(feed.reason)
   if(mods.status==='fulfilled')startup.providers=mods.value||[]
   else startup.message=updateError(mods.reason)
   const idle=()=>preferences().install&&!blocked()&&!document.querySelector('dialog[open]')&&
     (localStorage.getItem('stg.channel')||'development')===selected
   const canApply = () => {
     if (!idle() && preferences().install && blocked()) deferred=true
     return idle()
   }
   if(!prefs.install||!canApply())return
   for(const p of startup.providers){
     // Updating the VISE foundation requires explicit approval. The managed
     // Kerosene path is the only public provider with an auto-update transaction.
     if((p.id==='vise'&&p.installed==='0.7.1')||p.manual!==false||!p.update_version||!p.actions.includes('update')||!preferences().mods||!canApply())continue
     try{
       const progress=new Channel<string>()
       progress.onmessage=m=>status(modTitle(p.id)+' · '+m)
       status('Downloading '+modTitle(p.id)+'…')
       const result=await invoke<string>('provider_apply',{id:p.id,action:'auto_update',version:p.update_version,progress})
       startup.message=result
       startup.providers=await invoke<Provider[]>('provider_check',{online:false})
       if(state.tab==='Mods')await (await import('./pages/mods')).refreshMods()
     }catch(e){startup.message=updateError(e)}
   }
   // Only the engine has authenticated setup ownership. A previous ASI hash
   // alone does not distinguish a manual copy from a managed mod.
   const item=startup.items.find(i=>i.id==='engine')
   if(!item||item.sha256===declinedDigest||!canApply()||!preferences().engine)return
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
   const file=await invoke<string|null>('catalog_fetch',{id:item.id,digest:item.sha256,pause:true,progress})
   if(!canApply()||!file||!preferences().engine)return
   startup.feed='Restart required. Verified setup is ready.'
   if(!window.confirm('Restart required for StG '+item.version+'. Close this launcher and start verified setup now? You can also install later in Updates.')){
     declinedDigest=item.sha256
     return
   }
   if(!canApply())return
   localStorage.setItem(handoff,item.sha256)
   status('Installing StG…')
   await invoke('catalog_apply',{id:item.id,digest:item.sha256,remove:false})
 }catch(e){startup.message=updateError(e)}
 finally{startup.busy=false;status('')}
}
