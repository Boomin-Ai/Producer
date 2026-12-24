import test from 'node:test'
import assert from 'node:assert/strict'
import {gimbal} from './library/gimbal.mjs'
import {applyMotion} from './motion.mjs'
import {setDesign} from './set.mjs'
import {contract} from './session.mjs'

const source=()=>({edit:{fps:30,name:'Gimbal',titles:[],clips:[],assets:{file:{name:'private.mov',video:true}}}})
test('same graph in a timeline and a portable set, with explicit camera mapping',()=>{
  const {motion}=gimbal('file')
  const {edit}=applyMotion(source(),motion)
  const original=structuredClone(edit)
  assert.throws(()=>setDesign(edit,'studio',{timed:true}),/live role/)
  const design=setDesign(edit,'studio',{timed:true,sources:['camera']})
  const display=design.materials.display
  assert.deepEqual(display.sources,['camera'])
  assert.deepEqual(display.scene,motion[0].world)
  assert.equal(design.motionBadge.fullLook,design.looks[0].id)
  assert.doesNotMatch(JSON.stringify(design),/private.mov|"file"/)
  display.scene.graph.bindings[0].to=0
  assert.deepEqual(edit,original)
  assert.deepEqual(contract.motionProperties.angle,[-3600,3600])
  assert.deepEqual(contract.sceneGraph.limits.roughness,[.02,1])
  assert.deepEqual(contract.sceneGraph.limits.lightRed,[0,4])
  assert.ok(contract.sceneGraph.sceneProperties.includes('ambientBlue'))
  assert.ok(!contract.sceneGraph.sceneProperties.includes('rotateX'))
})
test('bad references, cycles, duplicate writers and out-of-range material values fail before apply',()=>{
  for(const mutate of [
    g=>g.nodes[0]={id:'turn',op:'invert',a:'turn'},
    g=>g.bindings[0].target='missing',
    g=>g.bindings[0].signal='missing',
    g=>g.bindings.push(g.bindings[0]),
    g=>g.bindings[0].property='rotateW',
    g=>g.bindings[0].to=5000,
    g=>g.nodes[2].keys[1].seconds=0,
    g=>g.version=2,
  ]){
    const {motion}=gimbal(),doc=source()
    mutate(motion[0].world.graph)
    assert.throws(()=>applyMotion(doc,motion),/geometry/)
    assert.deepEqual(doc,source())
  }
  assert.throws(()=>applyMotion(source(),gimbal('unknown').motion),/video input/)
})
test('timed tracks retain offsets and gaps and never silently flatten overlapping cues',()=>{
  const cue={id:'cut',start:4,duration:10,composition:{layers:[{id:'pin',kind:'disc'}]}}
  const {edit}=applyMotion(source(),[cue,{...cue,id:'tail',start:90}])
  edit.titles[1].style.motion.offset=5
  const timed=setDesign(edit,'demo',{timed:true}).motionBadge
  assert.deepEqual(timed.cues.map(t=>t.start),[4,90])
  assert.equal(timed.cues[1].style.motion.offset,5)
  assert.deepEqual(setDesign(edit).motionBadge.cues.map(t=>t.start),[0,10])
  edit.titles[1].start=8
  const overlap=setDesign(edit,'demo',{timed:true}).motionBadge
  assert.equal(overlap.duration,18)
  assert.deepEqual(overlap.cues.map(c=>c.start),[4,8])
  edit.titles[0].style.motion.composition.layers=Array(16).fill({kind:'disc'})
  assert.throws(()=>setDesign(edit,'demo',{timed:true}),/16 simultaneous/)
})
test('diffuse spill can use a camera without projecting its image',()=>{
  const {motion}=gimbal('file')
  const obj=motion[0].world.objects[1]
  obj.reflection={input:0,strength:0,spill:.8}
  const {edit}=applyMotion(source(),motion)
  const display=setDesign(edit,'studio',{timed:true,sources:['camera']}).materials.display
  assert.deepEqual(display.scene.objects[1].reflection,obj.reflection)
  assert.deepEqual(contract.sceneGraph.reflection.spill,[0,1])
  for(const spill of [1.1,-.1,null,'1',NaN]){
    obj.reflection.spill=spill
    assert.throws(()=>applyMotion(source(),motion),/geometry/)
  }
  obj.reflection.spill=1
  obj.input=0
  assert.throws(()=>applyMotion(source(),motion),/geometry/)
})
