import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { stripTypeScriptTypes } from 'node:module'
import vm from 'node:vm'

const src=stripTypeScriptTypes(readFileSync(new URL('../src/startup-updates.ts',import.meta.url),'utf8')
  .replace(/^import .*$/gm,'').replace(/^export /gm,''))
const current={id:'kerosene',manual:false,actions:['update'],latest:'0.14.5-alpha',update_version:'0.14.5-alpha'}
const candidate={id:'engine',sha256:'digest',version:'future'}
function fixture({saved={},rows=[current],busy=false,feed=false,approve=false,onInvoke}={}){
 const calls=[]
 const timers=[]
 const state={process:{active:busy}}
 let now=0
 const localStorage={getItem:k=>saved[k]??null,setItem:(k,v)=>saved[k]=v}
 const ctx=vm.createContext({
   localStorage,state,Date:class extends Date {static now(){return now}},Event,Channel:class{},
   window:{dispatchEvent(){},confirm(){return approve},setTimeout(fn,ms){timers.push({fn,ms});return timers.length}},document:{querySelector(){return null}},
   async invoke(name,args){
    calls.push([name,args])
    const overridden=onInvoke?.(name,args,state)
    if(overridden!==undefined)return overridden
    if(name==='provider_check')return rows
    if(name==='catalog_check'){
      if(!feed)throw Error('No authorised StG feed configured for this channel.')
      return {items:[candidate]}
    }
    if(name==='catalog_inventory') return [{name:'engine',status:'Compatible update available'}]
    return 'verified'
   }
 })
 const run=vm.runInContext(src+'\nstartupUpdates',ctx)
 const schedule=vm.runInContext('scheduleStartupUpdates',ctx)
 const resume=vm.runInContext('resumeStartupUpdates',ctx)
 return {calls,saved,run,schedule,resume,state,timers,read(code){return vm.runInContext(code,ctx)},advance(ms){now+=ms}}
}
test('first startup migrates only new switches, missing engine feed does not block managed updates',async()=>{
 const {run,calls,saved}=fixture({saved:{'stg.channel':'stable'}})
 await Promise.all([run(),run()])
 assert.equal(saved['stg.channel'],'stable')
 assert.deepEqual(JSON.parse(saved['stg.auto.v10']),{engine:true,mods:true,install:true})
 assert.equal(calls.filter(([n])=>n==='catalog_check').length,1)
 assert.equal(calls.find(([n])=>n==='provider_apply')[1].action,'auto_update')
})
test('uninstalled, disabled, manual, opted-out or busy mods are never auto-installed',async()=>{
 for(const opts of [{busy:true},{rows:[{...current,manual:true},{...current,actions:['install']},{...current,actions:['enable']}]},
   {saved:{'stg.auto.v10':JSON.stringify({engine:true,mods:true,install:false})}}]){
   const {run,calls}=fixture(opts)
   await run()
   assert.equal(calls.some(([n])=>n==='provider_apply'),false)
 }
 const opted=fixture({saved:{'stg.auto.v10':'{}'}})
 await opted.run()
 assert.equal(opted.calls.length,0)
})
test('a VISE update runs independently of managed Kerosene',async()=>{
 const vise={id:'vise',installed:'0.7.1',manual:false,actions:['update'],latest:'0.9.8',update_version:'0.9.8'}
 const {run,calls}=fixture({rows:[vise,current]})
 await run()
 assert.deepEqual(calls.filter(([name])=>name==='provider_apply').map(([,args])=>args.id),['vise','kerosene'])
})
test('official VISE foundation updates use the existing automatic update preferences',async()=>{
 const vise={id:'vise',installed:'0.9.7',manual:false,actions:['update'],latest:'0.9.10',update_version:'0.9.10'}
 const {run,calls}=fixture({rows:[vise,current]})
 await run()
 assert.deepEqual(calls.filter(([name])=>name==='provider_apply').map(([,args])=>[args.id,args.action,args.version]),
   [['vise','auto_update','0.9.10'],['kerosene','auto_update','0.14.5-alpha']])
})
test('verified engine handoff needs confirmation and cannot loop after interrupted setup',async()=>{
 const saved={}
 for(const approve of [true,true]){
   const {run,calls}=fixture({feed:true,rows:[],saved,approve})
   const pending=!!saved['stg.handoff.development']
   await run()
   assert.equal(calls.some(([n])=>n==='catalog_apply'),approve&&!pending)
   assert.equal(calls.some(([n])=>n==='catalog_fetch'),!pending)
 }
})

test('automatic discovery uses one timer and waits until gameplay ends',async()=>{
 const {calls,schedule,resume,state,timers,advance}=fixture({busy:true})
 await schedule()
 await schedule()
 assert.equal(timers.length,1)
 assert.equal(timers[0].ms,30*60*1000)
 assert.equal(calls.length,0)
 state.process.active=false
 await resume()
 assert.equal(calls.filter(([n])=>n==='provider_apply').length,1)
 const tick=timers.shift()
 advance(tick.ms)
 await tick.fn()
 assert.equal(calls.filter(([n])=>n==='catalog_check').length,2)
 assert.equal(timers.length,1)
})


test('declining a digest suppresses automatic prompts and fetches on the next launch', async()=>{
 const saved={}
 const first=fixture({feed:true,rows:[],saved})
 await first.run()
 assert.equal(saved['stg.declined.development'],candidate.sha256)
 const second=fixture({feed:true,rows:[],saved,approve:true})
 await second.run()
 assert.equal(second.calls.some(([n])=>n==='catalog_fetch'||n==='catalog_apply'),false)
})

test('paused transfer resumes the same candidates without online discovery or replaying completed providers', async()=>{
 let attempts=0
 const vise={id:'vise',installed:'0.9.7',manual:false,actions:['update'],latest:'0.9.10',update_version:'0.9.10'}
 const fixtureRun=fixture({rows:[vise,current],onInvoke(name,args,state){
   if(name==='provider_apply'&&args.id==='kerosene'&&++attempts===1){
     state.process.active=true
     return Promise.reject(Error('Update paused for gameplay. Resume when the game closes.'))
   }
 }})
 const {calls,run,resume,state}=fixtureRun
 await run()
 state.process.active=false
 await resume()
 assert.deepEqual(calls.filter(([n])=>n==='provider_apply').map(([,p])=>p.id),['vise','kerosene','kerosene'])
 assert.equal(calls.filter(([name,args])=>name==='provider_check'&&args.online).length,1)
})

test('a catalog transfer paused in gameplay retains its candidate and manual confirmation', async()=>{
 let fetches=0
 const {calls,run,resume,state}=fixture({feed:true,rows:[],approve:true,onInvoke(name,args,state){
   if(name==='catalog_fetch'&&++fetches===1){
     state.process.active=true
     return Promise.reject(Error('Paused · resume when ready'))
   }
 }})
 await run()
 state.process.active=false
 await resume()
 assert.equal(fetches,2)
 assert.equal(calls.filter(([n])=>n==='catalog_check').length,1)
 assert.equal(calls.filter(([n])=>n==='catalog_apply').length,1)
})
test('rate-limit status expires by deadline and leaves later failures visible', () => {
 const {read}=fixture()
 const active='GitHub rate limit reached. [retry-until=120]'
 const expired='GitHub rate limit reached. [retry-until=60]'
 assert.equal(read('updateStatusRefresh')([active,expired],60000),60000)
 assert.equal(read('updateStatus')(expired,60000),'Retry available. Check GitHub again.')
 assert.match(read('updateStatus')(active,60000),/GitHub rate limit reached/)
 assert.equal(read('updateStatusRefresh')([active,expired],120000),undefined)
})

test('scoped rate limits clear after a successful check and are not restored on restart', async () => {
 let limited=true
 const saved={'stg.auto.v10':'{"engine":true,"mods":true,"install":false}'}
 const row={...current,status:'Check failed: GitHub rate limit reached. [retry-until=9999]'}
 const opts={saved,onInvoke(name){
   if(name==='catalog_check')return limited ? Promise.reject(row.status) : {items:[]}
   if(name==='provider_check')return [limited ? row : {...current,status:'Official release'}]
 }}
 const first=fixture(opts)
 await first.run()
 assert.match(first.read('startup.feed'),/rate limit/)
 assert.match(first.read('startup.providers[0].status'),/rate limit/)
 limited=false
 first.advance(30*60*1000)
 await first.run()
 assert.doesNotMatch(first.read('startup.feed'),/rate limit/)
 assert.equal(first.read('startup.providers[0].status'),'Official release')
 const restarted=fixture(opts)
 await restarted.run()
 assert.doesNotMatch(restarted.read('startup.feed'),/rate limit/)
 assert.equal(restarted.read('startup.providers[0].status'),'Official release')
})