import test from 'node:test'
import assert from 'node:assert/strict'
import {summitSource,descent,cameraHotkeys} from './valley.mjs'
import {ballAt} from './course.mjs'
import {digest,tileResolution as res} from './landscape.mjs'

test('Summit is a portable tiled, indexed 2 km square with a camera surface',async()=>{
  const {document,files,trees}=await summitSource()
  const {objects,graph,farClip}=document.design.scene.objects.terrain.render.scene
  assert.equal(objects.filter(o=>o.id.startsWith('ridge-')).length,36)
  assert.ok(trees>=1000)
  assert.ok(objects.length<=64 && farClip>Math.hypot(2000,2000))
  assert.deepEqual(objects.filter(o=>o.input===0).map(o=>o.id),['host-screen'])
  let total=0
  const x=[],z=[]
  for(const o of objects.filter(o=>o.mesh.vertexClip)){
    const file=document.geometry[o.id],buffer=files.get(file)
    assert.equal(digest(buffer),o.mesh.vertexClip.digest)
    total+=buffer.length
    const v=buffer.readUInt32LE(0),n=buffer.readUInt32LE(4)
    assert.equal(buffer.readUInt32LE(8),1)
    assert.equal(buffer.length,16+n*4+v*20)
    for(let i=0;i<n;i++)assert.ok(buffer.readUInt32LE(16+i*4)<v)
    if(!o.id.startsWith('ridge-'))continue
    const p=16+n*4+v*4
    for(const i of [0,res,res*(res+1),(res+1)**2-1]){
      x.push(o.position[0]+buffer.readInt16LE(p+i*16)*o.scale[0]/8192)
      z.push(o.position[2]+buffer.readInt16LE(p+i*16+4)*o.scale[2]/8192)
    }
  }
  assert.ok(total<32*1024*1024)
  for(const axis of [x,z])assert.ok(Math.abs(Math.max(...axis)-Math.min(...axis)-2000)<.02)
  assert.equal(graph.duration,20)
  for(const b of graph.bindings){
    assert.ok(objects.some(o=>o.id===b.target))
    assert.ok(graph.nodes.some(o=>o.id===b.signal))
  }
  assert.deepEqual(document.design.cameraHotkeys,cameraHotkeys)
  assert.equal(new Set(Object.values(cameraHotkeys)).size,15)
})
test('Chase uses frame-addressed native cameras and the sphere reaches the target',()=>{
  const {views,cues,schedule}=descent()
  assert.deepEqual(cues[0].camera,views[0])
  assert.equal(Object.keys(views).length,6)
  for(const [frame,time] of Object.entries(schedule)){
    assert.equal(time,Math.round(frame*1000/30))
    const {eye,target}=cues[time].camera
    assert.ok(frame>=0 && frame<600)
    assert.ok([...eye,...target].every(v=>Number.isFinite(v)&&Math.abs(v)<=1000))
    if(frame>0)assert.ok(Math.hypot(...target.map((v,i)=>v-ballAt(frame/30)[i]))<=17.001)
  }
  assert.deepEqual(ballAt(0),ballAt(20))
  const [x,y,z]=ballAt(18.17)
  assert.ok(Math.hypot(x,y-74,z+650)<.15)
})
