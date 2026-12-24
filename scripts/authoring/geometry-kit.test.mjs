import test from 'node:test'
import assert from 'node:assert/strict'
import {mkdtempSync,writeFileSync,mkdirSync,rmSync} from 'node:fs'
import {join} from 'node:path'
import {tmpdir} from 'node:os'
import {execFileSync} from 'node:child_process'
import {compileGeometry} from './geometry-kit.mjs'
import {drawing,support} from './geometry-outline.mjs'
import {applyMotion} from './motion.mjs'
import {setDesign} from './set.mjs'
import {session} from './session.mjs'
const close=(x,y)=>assert.ok(Math.abs(x-y)<1e-7,x+' should equal '+y)
let skip=false
try{drawing()}catch(e){
  if(process.env.PRODUCER_MOTION_HOST||!e.message.includes('Cannot find module'))throw e
  skip='Install scripts/producer-motion dependencies to run outline integration'
}

test('swept circular support handles slopes, endpoints and gaps',()=>{
  const edges=[{a:{x:0,y:0},b:{x:2,y:2}}]
  const hit=support(edges,1,.25)
  close(hit.x,1-.25/Math.sqrt(2));close(hit.cy,1-.25*Math.sqrt(2))
  close(support(edges,0,.25).cy,-.25)
  assert.equal(support(edges,-1,.25),undefined)
})
test('the same projected contact falls on the same frame in both outputs',{skip},()=>{
  const result=compileGeometry({text:'PRODUCER',input:'camera',bpm:113})
  const {motion,contacts,recipe,fps}=result
  assert.equal(contacts.length,8)
  const [{world,composition,duration}]=motion
  assert.deepEqual(result,compileGeometry(recipe))
  assert.equal(duration,Math.round(8*60*fps/113))
  assert.equal(composition.layers.length,8)
  assert.ok(composition.layers.every(l=>l.lockSpacing&&l.kind==='path'&&l.nodes.length>=3))
  const signal=(name,time)=>world.graph.nodes.find(n=>n.id===name).keys.find(k=>k.seconds===time).value
  for(const [i,hit] of contacts.entries()){
    assert.equal(hit.frame,Math.round(i*60*fps/113))
    close(Math.hypot(hit.cx-hit.x,hit.cy-hit.y),recipe.radius)
    close(signal('pulse',hit.frame/fps),1)
    for(const [cam,aspect] of [[world.camera,16/9],[world.portraitCamera,9/16]]){
      const k=cam[0],view=2*k.eye[2]*Math.tan(k.fov*Math.PI/360)*Math.min(1,aspect)
      close((signal('travel',hit.frame/fps)-.5)*4/view,hit.cx)
      close((.5-signal('arc',hit.frame/fps))*4/view,hit.cy)
    }
  }
  for(const n of world.graph.nodes.filter(n=>n.op==='keys'))close(n.keys.at(-1).value,n.keys[0].value)
  const {edit}=applyMotion({edit:{name:'Loop',fps,titles:[],clips:[],assets:{camera:{video:true}}}},motion)
  const set=setDesign(edit,'loop',{timed:true,sources:['camera']})
  assert.deepEqual(set.materials.display.scene,world)
  assert.deepEqual(set.motionBadge.cues[0].style.motion.composition,edit.titles[0].style.motion.composition)
})
test('native paths preserve curves and compound holes, keys follow custom beats',{skip},()=>{
  const result=compileGeometry({path:'m0 0h100v100h-100zM40 20Q50 0 60 20L60 80L40 80Z',
    layout:'wave',count:48,beats:[0,.5,1.5,2,4],bpm:120})
  const cue=result.motion[0],layers=cue.composition.layers
  assert.equal(layers.length,1)
  assert.ok(layers[0].nodes.some(n=>n.incoming))
  assert.deepEqual(result.contacts.map(c=>c.frame),[0,8,23,30])
  assert.equal(cue.duration,60)
  assert.equal(cue.world.objects.filter(o=>o.id.startsWith('fin-')).length,48)
  assert.deepEqual(compileGeometry({text:'e\u0301'}),compileGeometry({text:'é'}))
  const rtl=compileGeometry({text:'سلام'})
  assert.equal(rtl.contacts.length,4)
  assert.ok(rtl.contacts[0].cx>rtl.contacts.at(-1).cx)
  const cjk=compileGeometry({text:'東京'})
  assert.equal(cjk.contacts.length,2)
  assert.ok(cjk.motion[0].composition.layers.every(l=>l.nodes.length<=32))
})
test('bounded input, no external documents, no malformed timing',{skip},()=>{
  for(const v of [{text:'A',path:'M1 2Z'},{path:'<svg/>'},{path:'M0 0L0 1Z'},{text:' '},
    {text:'A',beats:[0,.001]},{text:'A',font:'url(https://example.com)'},{text:'A',count:49},
    {text:'A',unknown:true},{text:'A',input:'../outside'},{text:'A',environment:['#000000']}])
    assert.throws(()=>compileGeometry(v))
})
test('CLI and Dev MCP return the same apply-ready plan without changing source',{skip},t=>{
  const dir=mkdtempSync(join(tmpdir(),'producer-geometry-'))
  t.after(()=>rmSync(dir,{recursive:true,force:true}))
  const src=join(dir,'source.produceredit'),path=join(dir,'recipe.json'),out=join(dir,'result.produceredit')
  mkdirSync(join(src,'media'),{recursive:true})
  writeFileSync(join(src,'edit.json'),JSON.stringify({version:'producer.project/2',project:{
    id:'abc',name:'Base',active:'main',tabs:[{id:'main',closed:false,view:{}}]},
    edit:{name:'Main',fps:30,clips:[],titles:[],assets:{},revision:0}}))
  const recipe={text:'FLUX',layout:'none'}
  writeFileSync(path,JSON.stringify(recipe))
  const cli=(args,input)=>JSON.parse(execFileSync(process.execPath,['--jitless',join(import.meta.dirname,'../producer.mjs'),...args],
    {input,encoding:'utf8',maxBuffer:4<<20}))
  const initial=session(src)('inspect')
  const plan=cli(['geometry',path,src])
  const request={id:1,jsonrpc:'2.0',method:'tools/call',params:{name:'producer_geometry',arguments:{recipe}}}
  const result=cli(['serve-dev',src,dir],JSON.stringify(request)+'\n')
  assert.deepEqual(plan,JSON.parse(result.result.content[0].text))
  assert.ok(session(src)('apply',{plan,out}).written)
  assert.equal(session(out)('inspect').titles[0].composition.layers.length,4)
  assert.deepEqual(session(src)('inspect'),initial)
})
