import test from 'node:test'
import assert from 'node:assert/strict'
import {readFile} from 'node:fs/promises'
import {compileWorld} from './world.mjs'
import {contactTracks,pickActor,positionSampler,trigger} from './world-motion.mjs'
import {loadExample} from './world-library.mjs'

const close=(a,b,tol=1e-6)=>assert.ok(Math.abs(a-b)<=tol,a+' should be near '+b)
const run=(...actors)=>({duration:2,actors})
const sphere=(id,position,props={})=>({id,position,
  physics:{shape:'sphere',radius:.5,gravity:0,restitution:1,drag:0,...props}})
const box=(id,position,size,props={})=>({id,position,
  physics:{shape:'box',size,fixed:true,restitution:1,...props}})
const floor={id:'floor',physics:{shape:'plane',fixed:true,normal:[0,1,0],restitution:1}}
const sample=(recipe,id)=>contactTracks(recipe).get(id).sample

test('contact order follows actor IDs, mass exchange conserves momentum and seeks commute',()=>{
  const a=sphere('a',[0,0,0],{velocity:[2,0,0],mass:2}),b=sphere('b',[2,0,0])
  const input=run(a,b),before=structuredClone(input)
  const tracks=contactTracks(input),x=tracks.get('a'),y=tracks.get('b')
  assert.deepEqual([...x.boundaries],[.5])
  close(x.sample(2)[0],2)
  close(y.sample(2)[0],6)
  close(x.sample(.5)[0],1)
  const backwards=sample(run(b,a),'b')
  for(const t of [2,.55,.499,1.73,0,.5,2])assert.deepEqual(y.sample(t),backwards(t))
  assert.deepEqual(input,before)
})

test('planes support stacked bodies and sloped slides, friction limits drift',()=>{
  const bottom=box('box',[0,.5,0],[2,1,2],{fixed:false})
  const top=sphere('marble',[0,1.5,0],{gravity:9.81})
  const tracks=contactTracks(run(bottom,top,floor))
  close(tracks.get('box').sample(2)[1],.5,.0001)
  close(tracks.get('marble').sample(2)[1],1.5,.0001)
  const slide=friction=>sphere('slider',[0,.5,0],{velocity:[2,0,0],friction,gravity:9.81})
  close(sample(run(slide(0),floor),'slider')(2)[0],4)
  assert.ok(sample(run(slide(1),floor),'slider')(2)[0]<.4)
  const ramp={...floor,physics:{...floor.physics,normal:[1,2,0]}}
  const [x,y]=sample(run(sphere('ball',[0,.6,0],{gravity:9.81,restitution:0,friction:0}),ramp),'ball')(1)
  assert.ok(x>1&&y<0)
  close((x+2*y)/Math.sqrt(5),.5)
})

test('substeps keep fast spheres on the near side of thin rails and clear rounded corners',()=>{
  const rail=box('rail',[.7,0,0],[.02,1,1])
  const shot=sphere('shot',[0,0,0],{radius:.025,velocity:[24,0,0]})
  assert.ok(sample(run(rail,shot),'shot')(.1)[0]<0)
  const miss={...shot,position:[0,.52,.52]}
  close(sample(run(rail,miss),'shot')(.1)[0],2.4)
  const tangent=run(sphere('one',[0,0,0]),box('far',[.9,.9,0],[1,1,1]))
  assert.doesNotThrow(()=>contactTracks(tangent))
})

test('authored moving bodies push boxes and stay on their own path',()=>{
  const platform={...box('piston',[0,0,0],[1,1,1]),move:[{time:2,position:[4,0,0]}]}
  const loose=box('piece',[2,0,0],[1,1,1],{fixed:false,restitution:0,gravity:0,drag:0})
  const recipe=run(platform,loose)
  close(positionSampler(platform,recipe)(2)[0],4)
  close(positionSampler(loose,recipe)(2)[0],5)
})

test('pick queries use the curved collider and the same timed impulse as native keys',async()=>{
  const a=sphere('cue',[0,0,0])
  a.nodes=[{type:'sphere',radius:.5}]
  const recipe={...run(a),format:'producer.world/1',id:'motion',title:'Motion',
    camera:[{time:0,eye:[0,1,5],target:[0,0,0]}],behaviors:[{id:'kick',target:'cue',impulse:[1,0,0]}]}
  const kicked=trigger(recipe,'kick',.5)
  assert.equal(recipe.events,undefined)
  const ray={time:1.5,origin:[1,0,3],direction:[0,0,-4]}
  assert.equal(pickActor(recipe,ray),null)
  assert.equal(pickActor(kicked,{...ray,origin:[1.4,.4,3]}),null)
  close(pickActor(kicked,ray).distance,2.5)
  const {source}=await compileWorld(kicked)
  const graph=source.document.design.scene.objects.terrain.render.scene.graph
  assert.equal(graph.nodes.length,1)
  assert.deepEqual(graph.nodes[0].keys.map(k=>k.seconds),[0,.5,2])
  close(graph.bindings[0].to-graph.bindings[0].from,1.5)
})

test('contact body limits fail explicitly before packaging',()=>{
  const ball=props=>sphere('cue',[0,1,0],props)
  for(const props of [{gravity:NaN},{friction:-.02},{mass:0},{unknown:42},{radius:-1},
    {velocity:[999,0,0],radius:.01},{shape:'mesh'}]){
    assert.throws(()=>contactTracks(run(ball(props))))
  }
  assert.throws(()=>contactTracks(run(ball(),sphere('second',[0,1,0]))),/overlapped/)
  assert.throws(()=>contactTracks(run({...ball(),move:[{time:1,position:[1,2,3]}]})),/impulses/)
  assert.throws(()=>contactTracks(run({...floor,physics:{...floor.physics,normal:[0,0,0]}})),/normal/)
  assert.throws(()=>contactTracks(run(...Array(33).fill(ball()))),/budget/)
  assert.throws(()=>contactTracks({...run(ball()),duration:Infinity}),/budget/)
  assert.throws(()=>contactTracks({...run(ball()),events:[{target:'cue',time:1,impulse:[0,NaN,0]}]}),/impulse/)
})

test('the carom world and documented bank shot compile with bounded contact times',async()=>{
  const guide=await readFile(new URL('./PHYSICS.md',import.meta.url),'utf8')
  const bank=JSON.parse(guide.match(/```json\n([\s\S]*?)\n```/)[1])
  const shot=await compileWorld(trigger(bank,'strike',.5))
  assert.ok(shot.report.contacts.impacts.some(i=>i.b==='rail'||i.a==='rail'))
  const {source,report}=await compileWorld(await loadExample('break-shot'))
  assert.equal(report.frames,600)
  assert.equal(report.contacts.dynamic,7)
  assert.ok(report.contacts.impacts.some(i=>i.a==='ivory'&&i.b==='scarlet'))
  assert.ok(report.contacts.impacts.some(i=>i.a==='cloth'&&i.b==='ivory'&&i.time>9.8))
  for(const {time,frame,speed} of report.contacts.impacts){
    assert.ok(time>=0&&time<=20&&speed>0)
    assert.equal(frame,Math.round(time*30))
  }
  for(const node of source.document.design.scene.objects.terrain.render.scene.graph.nodes){
    assert.ok(node.keys.length<=128&&node.keys.every((k,i)=>!i||k.seconds>node.keys[i-1].seconds))
  }
})

test('unrepresentable collisions cannot silently discard native keys',()=>{
  const ball=sphere('cue',[0,1,0])
  const events=Array.from({length:127},(_,i)=>({target:'cue',time:(i+1)/120,impulse:[i%2?-.02:.02,0,0]}))
  assert.throws(()=>pickActor({...run(ball),events},{time:1,origin:[0,1,3],direction:[0,0,-1]}),/timing boundaries/)
  assert.throws(()=>contactTracks(run(sphere('outside',[999,1,0],{velocity:[10,0,0]}))),/out of range/)
})

test('live table ships rigid bodies and off-centre impulses instead of transform tracks',async()=>{
  const recipe=await loadExample('break-shot-live')
  const {source,report}=await compileWorld(recipe)
  const scene=source.document.design.scene.objects.terrain.render.scene
  assert.equal(report.frames,600)
  assert.deepEqual(report.livePhysics,{bodies:12,impulses:2,hz:120})
  assert.equal(report.signals,0)
  assert.equal(scene.dynamics.bodies.filter(b=>b.mass>0).length,7)
  assert.deepEqual(scene.dynamics.impulses,recipe.events)
  assert.deepEqual(trigger(recipe,'break',.4).events[0].point,recipe.behaviors[0].point)
  const names=new Set(scene.objects.map(o=>o.id))
  for(const body of scene.dynamics.bodies){
    assert.ok(body.objects.length)
    for(const name of body.objects)assert.ok(names.delete(name))
  }
  assert.throws(()=>pickActor(recipe,{time:1,origin:[0,1,0],direction:[1,0,0]}),/offline picking/i)
  const bad=structuredClone(recipe)
  bad.actors[1].physics.fixed=false
  await assert.rejects(()=>compileWorld(bad),/movable spheres/)
  bad.actors[1].physics.fixed=true
  bad.actors[5].physics.angularVelocity=[1,NaN,2]
  await assert.rejects(()=>compileWorld(bad),/angular velocity/)
})
