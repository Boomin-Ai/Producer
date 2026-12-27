import test from 'node:test'
import assert from 'node:assert/strict'
import {readFile,writeFile,mkdtemp,rm,realpath} from 'node:fs/promises'
import {join} from 'node:path'
import {tmpdir} from 'node:os'
import {fileURLToPath} from 'node:url'
import {execFileSync} from 'node:child_process'
import {worldCLI,worldContract,buildWorld,verifyWorld,compileWorld} from './world.mjs'
import {pickActor,trigger,cameraRun,positionSampler} from './world-motion.mjs'
const example=()=>worldContract().example
const temp=async t=>{
  const path=await mkdtemp(join(tmpdir(),'test-world-'))
  t.after(()=>rm(path,{recursive:true,force:true}))
  return path
}
test('world batches and panel slots share one 128-object budget',async()=>{
  const {budget}=worldContract()
  assert.equal(budget.objects,128)
  assert.equal(budget.clipBytes,64*1024*1024)
  const recipe={...example(),actors:[],panels:Array.from({length:127},(_,i)=>
    ({id:'screen-'+i,position:[i,1,0],size:[2,1]}))}
  const {report}=await compileWorld(recipe)
  assert.equal(report.objects,128)
  recipe.panels.push({id:'screen-extra',position:[0,0,0],size:[1,1]})
  await assert.rejects(compileWorld(recipe),/object slots/)
  recipe.nodes=[]
  assert.equal((await compileWorld(recipe)).report.objects,128)
  recipe.panels.push({id:'overflow',position:[0,0,0],size:[1,1]})
  await assert.rejects(compileWorld(recipe),/object budget/)
})

test('unwrap camera heading, respect holds and emit exact end-exclusive cues',()=>{
  const key=(time,x)=>({time,eye:[0,0,0],target:[x,0,4]})
  const {schedule,cues}=cameraRun([key(0,.1),key(1,-.1),key(3,-.1)],3)
  assert.equal(schedule[89],2967)
  assert.equal(schedule[90],undefined)
  assert.ok(cues[schedule[14]].camera.target[2]>3.9)
  assert.deepEqual(cues[schedule[30]].camera,cues[schedule[66]].camera)
  assert.throws(()=>cameraRun([key(0,.1),key(0,.2)],3))
})
test('named actions affect both ray queries and the generated native animation',async()=>{
  const a=example()
  a.actors=[{id:'door',position:[1,0,0],nodes:[{type:'box',size:[1,1,1]}],pickSize:[1,1,1]}]
  a.behaviors=[{id:'open',target:'door',by:[-1,0,0],duration:1}]
  const b=trigger(a,'open',1)
  const ray={time:2,origin:[0,0,3],direction:[0,0,-1]}
  assert.equal(pickActor(a,ray),null)
  assert.equal(pickActor(b,ray).distance,2.5)
  assert.equal(pickActor(b,{...ray,time:.8}),null)
  assert.equal(a.events,undefined)
  const {source}=await compileWorld(b)
  const graph=source.document.design.scene.objects.terrain.render.scene.graph
  assert.equal(graph.nodes.length,1)
  assert.deepEqual(graph.nodes[0].keys.at(-1),{seconds:10,value:0})
  assert.equal(graph.bindings[0].property,'x')
  assert.throws(()=>trigger(b,'delete',2))
})
test('ballistic bodies revisit the same contact on arbitrary seeks',async()=>{
  const recipe=example(),actor=recipe.actors[0],sample=positionSampler(actor,recipe)
  assert.equal(sample(8)[1],.6)
  assert.ok(sample(.2)[1]<2)
  assert.deepEqual(sample(0),actor.position)
  const {source,report}=await compileWorld(recipe)
  const keys=source.document.design.scene.objects.terrain.render.scene.graph.nodes[0].keys
  assert.ok(keys.length<=128&&keys.length>8)
  assert.equal(report.frames,300)
})
test('reject traversal, duplicate actors, unbounded input and bogus motion',async()=>{
  for(const props of [{id:'../work'},{duration:500},{script:'foo()'},{actors:[...example().actors,...example().actors]},
    {lightingTracks:{lightBlue:[[1,5],[2,6]]}},{events:[{target:'unknown'}]}])
    await assert.rejects(compileWorld({...example(),...props}))
})
test('MCP exposes local world tools only under serve-dev, restricts names and checks recipes',async t=>{
  const dir=await temp(t),cli=fileURLToPath(new URL('../../producer.mjs',import.meta.url))
  const input=[['tools/list',{}],['tools/call',{name:'producer_world_build',arguments:{slug:'../out',recipe:example()}}],
    ['tools/call',{name:'producer_world_check',arguments:{recipe:example()}}]]
    .map(([method,params],id)=>JSON.stringify({jsonrpc:'2.0',id,method,params})).join('\n')+'\n'
  const calls=cmd=>execFileSync(process.execPath,[cli,cmd,dir,dir],{input,encoding:'utf8'}).trim().split('\n').map(line=>JSON.parse(line).result)
  const [list,error,check]=calls('serve-dev')
  assert.equal(list.tools.find(t=>t.name==='producer_world_build').annotations.readOnlyHint,false)
  assert.equal(error.isError,true)
  assert.equal(JSON.parse(check.content[0].text).frames,300)
  assert.equal(calls('serve')[2].isError,true)
})
test('native room matches packaged camera, both output sizes, alias reload and integrity', {skip:!process.env.PRODUCER_DEV_BINARY},async t=>{
  const dir=await temp(t),a=join(dir,'one'),b=join(dir,'two'),alias=join(dir,'current')
  const recipe=example()
  recipe.camera=Array.from({length:11},(_,time)=>({time,eye:[time-5,2,6],target:[0,1,0]}))
  const result=await buildWorld(recipe,a)
  const load=async name=>JSON.parse(await readFile(name))
  const config=await load(join(result.room,'room.json')),project=await load(join(result.room,'Editorial/current.json'))
  const camera=await load(join(result.studio,'camera-run.json'))
  assert.deepEqual(config.showCues[result.show].flight,camera.cues)
  assert.deepEqual(config.canvas.vertical,{width:1080,height:1920})
  assert.deepEqual(config.canvas.landscape,{width:1920,height:1080})
  assert.deepEqual(project.edit.showRun.segments[0].cues,camera.schedule)
  assert.equal((await verifyWorld(a)).frames,300)
  // Load through the desktop as well. The standalone viewer consumes
  // automation directly and would otherwise miss a malformed recall slot.
  const request=join(dir,'sample.json'),out=join(dir,'pictures')
  await writeFile(request,JSON.stringify({set:result.set,show:result.show,segment:'flight',time:2}))
  execFileSync(process.env.PRODUCER_DEV_BINARY,['--inspect-set-picture',request,out],{
    env:{...process.env,PRODUCER_NATIVE_ROOM_HOME:result.room,PRODUCER_NO_AUTO_CAPTURE:'1',PRODUCER_NO_AUTO_MICROPHONE:'1'},timeout:45000})
  const proof=await load(join(out,'receipt.json'))
  assert.equal(proof.backend,'Metal')
  assert.equal(proof.segment,'flight')
  assert.deepEqual(proof.setCamera.eye,[-3,2,6])
  for(const [name,width,height] of [['landscape',1920,1080],['portrait',1080,1920]]){
    const png=await readFile(join(out,name+'.png'))
    assert.deepEqual([png.readUInt32BE(16),png.readUInt32BE(20)],[width,height])
  }
  await assert.rejects(buildWorld(example(),a))
  await worldCLI('activate',a,alias)
  await buildWorld({...example(),id:'second'},b)
  await worldCLI('activate',b,alias)
  assert.equal(await realpath(alias),await realpath(b))
  await writeFile(join(b,'Studio','camera-run.json'),'{}')
  await assert.rejects(verifyWorld(alias))
  assert.equal((await verifyWorld(a)).frames,300)
})
test('manual view slots 0..5 do not truncate long automated shots',()=>{
  const camera=Array.from({length:21},(_,i)=>({time:i,eye:[i,0,4],target:[i,0,0]}))
  const {views,cues}=cameraRun(camera,20)
  assert.deepEqual(Object.keys(views),['0','1','2','3','4','5'])
  assert.deepEqual(views[5].eye,[20,0,4])
  assert.equal(Object.keys(cues).length,301)
})

test('reusable worlds compile from the shipped data alone with bounded clips',async()=>{
  const {examples,loadExample}=await import('./world-library.mjs')
  await assert.rejects(loadExample('../escape'))
  for(const id of examples){
    const {report,source}=await compileWorld(await loadExample(id))
    assert.equal(report.frames,600)
    assert.equal(report.id,id)
    assert.ok(report.clipBytes<=64*1024*1024&&report.objects<=128)
    assert.equal(source.document.design.scene.clock,'timeline')
    assert.ok(source.document.design.scene.objects.terrain.render.scene.objects.length)
  }
})

test('desktop gallery routes each camera track to its own timeline and scene', {skip:!process.env.PRODUCER_DEV_BINARY},async t=>{
  const dir=await temp(t),a=join(dir,'one'),b=join(dir,'two'),out=join(dir,'collection')
  const first=example(),second={...example(),id:'second',title:'Second studio',duration:6,
    camera:[{time:0,eye:[4,4,4],target:[0,1,0]},{time:6,eye:[4,4,8],target:[0,1,0]}]}
  await buildWorld(first,a)
  await buildWorld(second,b)
  const cli=fileURLToPath(new URL('../../producer.mjs',import.meta.url))
  const send=worlds=>{
    const input=JSON.stringify({id:1,jsonrpc:'2.0',method:'tools/call',params:{
      name:'producer_world_gallery',arguments:{slug:'collection',worlds}}})+'\n'
    return JSON.parse(execFileSync(process.execPath,[cli,'serve-dev',dir,dir],{input,encoding:'utf8'})).result
  }
  assert.equal(send(['one','../two']).isError,true)
  assert.equal(send(['one','one']).isError,true)
  const {room,timelines}=JSON.parse(send(['one','two']).content[0].text)
  assert.deepEqual(timelines.map(t=>t.frames),[300,180])
  const read=async path=>JSON.parse(await readFile(path))
  const {project,edit}=await read(join(room,'Editorial/current.json'))
  const config=await read(join(room,'room.json'))
  assert.deepEqual(config.sceneOrder,[first.id,second.id])
  assert.equal(project.tabs.length,2)
  assert.equal(project.tabs[0].id,project.active)
  assert.equal(project.tabs[0].edit,undefined)
  const sequences=new Set()
  for(const [index,run] of [edit,project.tabs[1].edit].entries()){
    const {set,show,segments}=run.showRun
    const scene=config.roomScenes[set]
    assert.equal(scene.mountedSet,set)
    assert.equal(scene.mountedShow,show)
    assert.equal(run.name,timelines[index].name)
    const sequence=config.production.shows[show].segments[0].sequence
    sequences.add(sequence)
    assert.equal(Number(config.production.sequences[sequence].duration.ticks)*30,segments[0].duration)
    const camera=await read(join(index?b:a,'Studio','camera-run.json'))
    assert.deepEqual(segments[0].cues,camera.schedule)
    assert.deepEqual(config.showCues[show].flight,camera.cues)
    assert.equal((await read(join(out,'Sources',set+'.world.json'))).id,set)
  }
  assert.equal(sequences.size,2)
  await assert.rejects(worldCLI('gallery',out,a,b))
  assert.equal((await read(join(room,'Editorial/current.json'))).project.id,project.id)
})
