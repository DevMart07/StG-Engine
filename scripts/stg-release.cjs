// Offline signing only. No credentials, uploads or network calls.
const fs=require('node:fs'),crypto=require('node:crypto'),assert=require('node:assert/strict')
function build(key,pin,origin,channel,version,minimum,notes,installer){
 const pub=crypto.createPublicKey(key)
 assert.equal(pub.asymmetricKeyType,'ed25519')
 assert.equal(pub.export({type:'spki',format:'der'}).subarray(-32).toString('hex'),pin)
 assert.equal(new URL(origin).origin,origin)
 assert.equal(new URL(origin).protocol,'https:')
 assert(['development','experimental','stable'].includes(channel))
 const valid=/^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-[a-zA-Z0-9.-]+)?$/
 assert(valid.test(version)&&valid.test(minimum)&&notes.trim().length)
 if(channel==='stable')assert(!version.includes('-'))
 assert(installer.length>0&&installer.length<=1073741824)
 const sha256=crypto.createHash('sha256').update(installer).digest('hex')
 const item={id:'engine',version,date:new Date().toISOString().slice(0,10),notes,
 url:origin+'/v'+version+'/StG-Engine-Setup.exe',size:installer.length,sha256,minimum,
 runtime:'0.8.1',source:'https://github.com/DevMart07/StG_Engine/tree/v'+version,license:'GPL-3.0-or-later',
 architecture:'windows-x64',game:'1.0.2.1',dependencies:[],mods:'preserve',abi:'',previous:null}
 const payload=JSON.stringify({schema:1,channel,expires:Math.floor(Date.now()/1000)+604800,items:[item]})
 const signature=crypto.sign(null,Buffer.from(payload),key)
 assert(crypto.verify(null,Buffer.from(payload),pub,signature))
 assert(!crypto.verify(null,Buffer.from(payload+' '),pub,signature))
 const envelope=JSON.stringify({payload,signature:signature.toString('hex')})
 assert(Buffer.byteLength(envelope)<=524288)
 return envelope
}
if(process.argv[2]==='--self-test'){
 const {privateKey,publicKey}=crypto.generateKeyPairSync('ed25519')
 const pin=publicKey.export({type:'spki',format:'der'}).subarray(-32).toString('hex')
 const args=['https://test.invalid','development','0.1.0-dev.11.1','0.1.0-dev.11','test',fs.readFileSync(process.argv[3])]
 const item=JSON.parse(JSON.parse(build(privateKey,pin,...args)).payload).items[0]
 assert.throws(()=>build(privateKey,'00'.repeat(32),...args))
 assert.throws(()=>build(privateKey,pin,'http://test.invalid',...args.slice(1)))
 console.log('Ephemeral signing and negative checks passed',item.sha256)
}else{
 const [channel,version,minimum,notes,setup,expected,output]=process.argv.slice(2)
 const bytes=fs.readFileSync(setup)
 assert.equal(crypto.createHash('sha256').update(bytes).digest('hex'),expected.toLowerCase())
 const key=crypto.createPrivateKey(fs.readFileSync(0))
 const result=build(key,process.env.STG_FEED_ED25519,process.env.STG_FEED_ORIGIN,channel,version,minimum,fs.readFileSync(notes,'utf8'),bytes)
 fs.writeFileSync(output,result,{flag:'wx'})
}
