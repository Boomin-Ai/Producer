import {test} from 'node:test'
import assert from 'node:assert/strict'
import makeGraph, {shots,defaults} from './scene-preview.test-helper.mjs'

for (const portrait of [false,true]) {
  const label=portrait?'portrait':'landscape'
  test(label+' uses a camera and one material texture in a bounded native graph',()=>{
    const stages=makeGraph({portrait})
    const ids=new Set(['camera','die'])
    const used=new Set()
    for (const {id,body,inputs,params} of stages) {
      assert(!ids.has(id))
      assert(inputs.length<=2)
      for(const input of inputs) {
        assert(ids.has(input),input+' is not ready for '+id)
        used.add(input)
      }
      assert(Buffer.byteLength(body)<=8192)
      assert(!/@[A-Z]/.test(body))
      assert.equal(params.length,4)
      assert(params.every(Number.isFinite))
      ids.add(id)
    }
    assert(stages.length<=8)
    assert.deepEqual([...ids].filter(id=>!used.has(id)),['floor'])
    const pass = Object.fromEntries(stages.map(p=>[p.id,p]))
    for(const id of ['glass','probe'])assert(pass[id].inputs.includes('camera'))
    for(const id of ['vault','floor','coin'])assert(pass[id].inputs.includes('probe'))
    assert(pass.floor.inputs.includes('mount'))
    assert.deepEqual(pass.mount.inputs,['glass'])
    for(const id of ['glass','mount','coin','vault','floor']) {
      for (const key of ['cameraEye','cameraRight','cameraUp'])
        assert(pass[id].body.includes('frame.'+key),id+' must use the Set lens')
    }
    assert.deepEqual(pass.vault.inputs,['probe','coin'])
    assert.match(pass.glass.body,/frame\.controls\.x/)
  })
  test(label+' keeps the master shots in frame and above the reflection plane',()=>{
    const {glass:[x,y,w,h],medal:[cx,cy,r],floor}=shots[label]
    const rx=r*(portrait?16/9:9/16)
    assert(x>0 && y>0 && x+w<1 && y+h<floor)
    assert(cx>rx && cx+rx<1 && cy>r && cy+r<floor)
    assert(portrait?y+h<cy-r:cx+rx<x)
  })
}
test('controls survive expansion and reject malformed recipes',()=>{
  for(const key of Object.keys(defaults)){
    const zero=makeGraph({settings:{[key]:0}})
    const changed=zero.filter((p,i)=>p.params.join()!==makeGraph({})[i].params.join())
    assert.equal(changed.length,1,key)
  }
  for(const settings of [[],null,false,{metal:NaN},{sweep:-1},{spill:3},{foo:1},{roughness:'1'},{constructor:1}])
    assert.throws(()=>makeGraph({settings}))
})

import {cameraRun} from './build.mjs'
test('show frame keys address exact paired camera snapshots, independently of bookmarks',()=>{
  const {views,cues,schedule}=cameraRun(30,3600)
  assert.equal(schedule[0],0)
  assert.equal(schedule[150],5000)
  assert.deepEqual(cues[0].camera,cues[118000].camera)
  assert.deepEqual(cues[5000].camera,cues[7000].camera)
  for(const [frame,ms] of Object.entries(schedule)) {
    assert.equal(+frame*1000,ms*30)
    assert(+frame<3600)
    assert.deepEqual(cues[ms].layout,{landscape:'mint-landscape',vertical:'mint-vertical'})
    const {eye,target,fov}=cues[ms].camera
    assert(eye[2]>target[2] && fov>=12 && fov<=110)
  }
  views[0].eye[2] = 42
  assert.equal(cues[0].camera.eye[2],3)
  assert.throws(()=>cameraRun(30,10))
})

import {segments,seconds,direct,views} from './five.mjs'
test('all five segments share the same Set with frame-snapped light, iris and camera keys',()=>{
  const pair={landscape:'mint-landscape',vertical:'mint-vertical'}
  assert.equal(segments.length,5)
  assert.equal(new Set(segments.map(([id])=>id)).size,5)
  assert.equal(Object.keys(views).length,6)
  let before
  for (const [i] of segments.entries()){
    const {cues,schedule}=direct(i,30,seconds*30,pair)
    const keys=Object.values(cues)
    const first=keys.at(0),last=keys.at(-1)
    assert.equal(first.stageLook[2],0)
    assert.equal(last.stageLook[2],0)
    assert(keys.some(c=>c.stageLook[2]===1))
    if(before) {
      assert.deepEqual(first.camera,before.camera)
      assert.deepEqual(first.stageLook.slice(0,3),before.stageLook.slice(0,3))
    }
    before=last
    assert.deepEqual(Object.keys(schedule)[0],'0')
    for(const [frame,ms] of Object.entries(schedule)){
      assert.equal(+frame,Math.round(ms*30/1000))
      assert(+frame<seconds*30)
      const c=cues[ms]
      assert.deepEqual(c.layout,pair)
      assert.equal(c.stageLook[3],i+1)
      assert(c.stageLook.slice(0,3).every((v,j)=>v>=0&&v<=(j?1:2)))
    }
  }
})
test('the member is an independent object before the reflective floor on both outputs',()=>{
  for (const portrait of [true,false]){
    const graph=makeGraph({portrait,show:true})
    assert.equal(graph.length,8)
    const available=new Set(['die','plates','camera','audience-seat'])
    for(const p of graph) {
      assert(!available.has(p.id))
      assert(p.inputs.every(key=>available.has(key)))
      assert(!/@[A-Z]/.test(p.body))
      if(p.id!=='probe') assert.match(p.body,/frame\.stageLook/)
      available.add(p.id)
    }
    assert.deepEqual(graph.at(-2).inputs,['mount','audience-seat'])
    assert.equal(graph.at(-1).inputs[0],'member')
    assert.match(graph.at(-2).body,/frame\.cameraEye/)
  }
})

test('glass optics stay in the wall pass with or without a backing',()=>{
  assert.throws(()=>makeGraph({settings:{spectrum:1}}))
  assert.throws(()=>makeGraph({show:true,settings:{glassDepth:-1}}))
  for(const portrait of [false,true])for(const music of [null,{frames:150,breaks:[0,30,60,90,120,150]}]){
    const base = makeGraph({portrait,show:true,music})
    const preset = makeGraph({portrait,show:true,music,settings:{glassDepth:1.6,spectrum:0}})
    const wall = preset.find(p=>p.id==='vault')
    assert.deepEqual(wall.inputs,['probe','iris'])
    assert.deepEqual(wall.params,[1,1,1.6,0])
    assert(wall.body.startsWith('// producer:optics/1\n'))
    for(const name of ['opticFlute','opticGuide','opticReflection','opticSocket']){
      assert.equal(wall.body.split(name+'(').length,2)
    }
    assert.equal(wall.body.includes('textureSampleLevel(input0,linear_sampler,vec2<f32>(.75,.75)'),!!music)
    assert.equal(preset.length,8)
    assert.deepEqual(preset.filter(p=>p!==wall),base.filter(p=>p.id!=='vault'))
  }
})

import {lightRun} from './music-run.mjs'
test('the opening glass tracking shot clears the portrait host before the reveal',()=>{
  const {cues}=lightRun(0,90,{landscape:'mint-landscape',vertical:'mint-vertical'})
  const left=(shots.portrait.glass[0]-.5)*9/16*6*Math.tan(Math.PI/9)
  for(const {camera:{eye,target,fov}} of Object.values(cues).slice(0,2)){
    const [x,y,z]=target.map((v,i)=>v-eye[i])
    const flat=Math.hypot(x,z)
    const lens=Math.tan(fov*Math.PI/360)
    const margin=(flat-Math.abs(y)*lens)/Math.hypot(flat,y)
    const right=Math.atan2(x,-z)+Math.atan(lens*9/16/margin)
    assert(right<Math.PI/2)
    assert(eye[0]+eye[2]*Math.tan(right)<left-.016)
  }
})
