import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { stripTypeScriptTypes } from 'node:module'
import vm from 'node:vm'

const src=stripTypeScriptTypes(readFileSync(new URL('../src/startup-updates.ts',import.meta.url),'utf8')
  .replace(/^import .*$/gm,'').replace(/^export /gm,''))
const current={id:'kerosene',manual:false,actions:['update'],latest:'0.14.5-alpha',update_version:'0.14.5-alpha'}
const candidate={id:'engine',sha256:'digest',version:'future'}
function fixture({saved={},rows=[current],busy=false,feed=false,approve=false}={}){
 const calls=[]
 const localStorage={getItem:k=>saved[k]??null,setItem:(k,v)=>saved[k]=v}
 const ctx=vm.createContext({
   localStorage,state:{process:{active:busy}},Event,Channel:class{},
   window:{dispatchEvent(){},confirm(){return approve}},document:{querySelector(){return null}},
   async invoke(name,args){
    calls.push([name,args])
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
 return {calls,saved,run}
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
test('a reviewed VISE upgrade stays manual and does not block managed Kerosene',async()=>{
 const vise={id:'vise',installed:'0.7.1',manual:false,actions:['update'],latest:'0.9.8',update_version:'0.9.7'}
 const {run,calls}=fixture({rows:[vise,current]})
 await run()
 assert.deepEqual(calls.filter(([name])=>name==='provider_apply').map(([,args])=>args.id),['kerosene'])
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
 for(const approve of [false,true,true]){
   const {run,calls}=fixture({feed:true,rows:[],saved,approve})
   const pending=!!saved['stg.handoff.development']
   await run()
   assert.equal(calls.some(([n])=>n==='catalog_apply'),approve&&!pending)
   assert.equal(calls.some(([n])=>n==='catalog_fetch'),!pending)
 }
})
