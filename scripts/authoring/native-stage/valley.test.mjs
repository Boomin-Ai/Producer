import test from 'node:test'
import assert from 'node:assert/strict'
import {summitSource,descent,cameraHotkeys} from './valley.mjs'
import {ballAt} from './course.mjs'
import {digest,tileResolution as res} from './landscape.mjs'

test('Summit is a portable tiled, indexed 2 km square with a camera surface',async()=>{
  const {document,files,trees}=await summitSource()
  assert.equal(document.design.scene.objects.terrain.render.scene.cinematic,true)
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

test('Forest detail can change without moving the landscape or its trees', async()=>{
  const {terrain,Tile}=await import('./landscape.mjs')
  function build(detailRadius){
    const tiles=[]
    const count=terrain((...args)=>{
      const tile=new Tile(...args)
      tiles.push(tile)
      return tile
    },{detailRadius})
    return {count,vertices:tiles.reduce((n,t)=>n+t.points.length,0),
      bases:tiles.flatMap(t=>t.points.slice((res+1)**2).filter(p=>p.c[0]===72&&p.c[1]===47&&p.c[2]===30).map(p=>p.p))}
  }
  const coarse=build(0),mixed=build(310)
  assert.equal(coarse.count,mixed.count)
  assert.ok(mixed.vertices>coarse.vertices)
  assert.equal(mixed.bases.length,mixed.count*10)
  assert.deepEqual(mixed.bases,coarse.bases)
})

test('Baked canopy shading crosses tile boundaries without seams', async()=>{
  const {terrain,Tile}=await import('./landscape.mjs')
  const tiles=new Map()
  terrain((...args)=>{
    const tile=new Tile(...args)
    tiles.set(tile.id,tile)
    return tile
  })
  const stride=res+1
  for(let row=0;row<6;row++)for(let col=0;col<6;col++){
    const points=tiles.get('ridge-'+col+'-'+row).points
    const right=tiles.get('ridge-'+(col+1)+'-'+row)
    const below=tiles.get('ridge-'+col+'-'+(row+1))
    for(let i=0;i<=res;i++){
      if(right)assert.deepEqual(points[i*stride+res].c,right.points[i*stride].c)
      if(below)assert.deepEqual(points[res*stride+i].c,below.points[i].c)
    }
  }
})

test('Summit lighting probe, metal shell and detailed terrain fit the native renderer', async()=>{
  const {document,files}=await summitSource({detailed:true})
  const scene=document.design.scene.objects.terrain.render.scene
  const probe=files.get(scene.environment+'.png')
  assert.equal(digest(probe),scene.environment)
  assert.equal(probe.readUInt32BE(16),2*probe.readUInt32BE(20))
  assert.equal(document.images.environment,scene.environment)
  const ball=scene.objects.find(o=>o.id==='course-ball')
  assert.ok(ball.mesh.vertexClip && ball.metallic>.8)
  assert.ok([...files].reduce((n,[id,b])=>n+(id.endsWith('.vclip')?b.length:0),0)<32*1024*1024)
  assert.equal(scene.objects.filter(o=>o.id.startsWith('paving-')).length,2)
})

test('Fast flight sweeps the valley and turns around the lake inside 600 frames',async()=>{
  const {fastFlight}=await import('./valley.mjs')
  const {schedule,cues}=fastFlight()
  assert.equal(Object.keys(schedule).length,301)
  assert.ok(schedule[599])
  const cameras=Object.entries(schedule).map(([f,ms])=>{
    assert.equal(ms,Math.round(f*1000/30))
    const {camera}=cues[ms]
    assert.ok([...camera.eye,...camera.target].every(n=>Number.isFinite(n)&&Math.abs(n)<=1000))
    return camera
  })
  // No pauses at one-second boundaries or sudden direction reversals.
  const delta=points=>points.slice(1).map((p,i)=>p.map((v,k)=>v-points[i][k]))
  const speed=delta(cameras.map(c=>c.eye)).map(v=>Math.hypot(...v))
  assert.ok(speed.slice(0,284).every(s=>s>8 && s<28))
  assert.ok(speed.at(-1)<1)
  const directions=cameras.map(({eye,target})=>{
    const v=target.map((p,i)=>p-eye[i])
    assert.ok(Math.hypot(...v)>40)
    return v.map(x=>x/Math.hypot(...v))
  })
  assert.ok(delta(directions).every(v=>Math.hypot(...v)<.115))
  assert.ok(delta(delta(directions)).every(v=>Math.hypot(...v)<.016))
})
