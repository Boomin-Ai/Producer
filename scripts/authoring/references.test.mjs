import {test} from 'node:test'
import assert from 'node:assert/strict'
import {execFileSync} from 'node:child_process'
import {join} from 'node:path'
import {reference} from './references.mjs'
import {applyMotion} from './motion.mjs'
test('all reference compositions compile without external media',()=>{
  const {timelines,sets}=reference()
  for(const {id,cues} of timelines){
    const {motion,fps}=reference(id)
    assert.ok(motion.length)
    assert.equal(applyMotion({edit:{fps,titles:[],clips:[]}},motion).edit.titles.length,cues.length)
    assert.equal(reference(id,cues[0]).motion.length,1)
  }
  assert.ok(sets.includes('world'))
  for(const id of sets)assert.equal(reference(id).op,'authorSet')
  assert.throws(()=>reference('../file'))
})
test('default MCP and CLI agree on timeline and set references',()=>{
  const cli=join(import.meta.dirname,'../producer.mjs')
  const args=[{}, {name:'undertow',cue:'east'}, {name:'resonance'}, {name:'world'},
    {name:'gimbal'},{name:'gimbal-live'},{name:'pressure'}, {name:'pressure-live'}, {name:'first-light'}]
  const input=args.map((a,id)=>JSON.stringify({jsonrpc:'2.0',id,method:'tools/call',params:{name:'producer_reference',arguments:a}})).join('\n')+'\n'
  const replies=execFileSync(process.execPath,[cli,'serve','unused',import.meta.dirname],{input,encoding:'utf8'}).trim().split('\n').map(JSON.parse)
  for(const [i,a] of args.entries()) assert.deepEqual(JSON.parse(replies[i].result.content[0].text),JSON.parse(execFileSync(process.execPath,[cli,'reference',...Object.values(a)])))
})
import {validateWorld} from './world.mjs'
test('world reference enforces ordered paths, bounded geometry and response controls',()=>{
  const sample=()=>reference('world').resonance.world
  validateWorld(sample())
  const minimal=sample()
  delete minimal.layers[0].target
  delete minimal.path
  validateWorld(minimal)
  for(const patch of [{signal:8},{target:10},{seed:1.4},{kind:0},{count:801},{file:'scene'},{color:[1,0,2]}]){
    const world=sample()
    Object.assign(world.layers[0],patch)
    assert.throws(()=>validateWorld(world))
  }
  const world=sample()
  world.path[1].time=0
  assert.throws(()=>validateWorld(world),/camera key times/)
})
test('Dev MCP world tool requires a scoped slug and validates before creating a draft',()=>{
  const cli=join(import.meta.dirname,'../producer.mjs')
  const design=reference('world')
  design.resonance.world.layers[0].signal=9
  const input=['../invalid','safe'].map((slug,id)=>JSON.stringify({jsonrpc:'2.0',id,method:'tools/call',params:{name:'producer_world',arguments:{slug,design}}})).join('\n')+'\n'
  const replies=execFileSync(process.execPath,[cli,'serve-dev','unused',import.meta.dirname],{input,encoding:'utf8'}).trim().split('\n').map(JSON.parse)
  assert.match(replies[0].result.content[0].text,/Invalid draft name/)
  assert.match(replies[1].result.content[0].text,/signal/)
})
test('world gallery contains portable dual-frame voice designs',()=>{
  for(const id of ['frequency','after-hours','bloom','monolith','liquid-gold']){
    const design=reference(id)
    assert.equal(design.id,id)
    validateWorld(design.resonance.world)
    assert.ok(design.resonance.world.layers.some(l=>l.signal===1 && l.amount>0))
    for (const look of design.looks) {
      assert.ok(look.layers.some(l=>l.content.source==='camera'&&l.landscape&&l.vertical))
    }
  }
  assert.throws(()=>validateWorld({...reference('world').resonance.world,clock:'random'}))
})

test('Pressure exposes the same native loop on the timeline and the live opener',()=>{
  const {motion,fps,cuts}=reference('pressure')
  assert.equal(cuts.length,0)
  const {edit}=applyMotion({edit:{fps,titles:[],clips:[]}},motion)
  const {motionBadge,looks}=reference('pressure-live')
  assert.equal(motionBadge.fps,fps)
  assert.deepEqual(motionBadge.cues,edit.titles)
  const layers=edit.titles[0].style.motion.composition.layers
  assert.deepEqual(layers.map(l=>l.kind),['embers','speaker','filaments'])
  for(const l of layers)assert.ok(l.keys.some(k=>k.property==='detail'&&k.value===1))
  assert.equal(looks[0].id,motionBadge.fullLook)
  assert.ok(!looks[0].layers.some(l=>l.content.kind==='source'))
  for(const look of looks.slice(1)){
    const size=look.id===motionBadge.heroLook ? .5 : 1/6
    for(const l of look.layers.filter(l=>l.content.kind==='source')){
      for(const [x,y] of [l.landscape,l.vertical])assert.ok(x>=size || y>=size)
    }
  }
})
