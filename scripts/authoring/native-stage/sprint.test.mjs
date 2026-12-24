import assert from 'node:assert/strict'
import test from 'node:test'
import {segments} from './five.mjs'
import graph from './scene-preview.test-helper.mjs'
import {headlines} from './headlines.mjs'
import {timing,pairFor,sprintRun,directSprint} from './sprint.mjs'

const music={frames:600,breaks:timing,sprint:true,walkthrough:true}

test('all five timed layouts make one 20 second edit, with a shared lens at each take',()=>{
  assert.equal(timing[0],0)
  assert.equal(timing[5],600)
  let prev
  for(const [i,[id]] of segments.entries()){
    const pair=pairFor(id)
    const length=timing[i+1]-timing[i]
    const {schedule,cues}=sprintRun(i,length,pair)
    const keys=Object.keys(schedule).map(Number)
    assert.equal(keys[0],0)
    assert.equal(keys.at(-1),length-6)
    if(prev)assert.deepEqual(cues[0].camera,prev)
    prev=Object.values(cues).at(-1).camera
    for(const frame of keys){
      const ms=schedule[frame],cue=cues[ms]
      assert.equal(Math.round(ms*30/1000),frame)
      assert.deepEqual(cue.layout,pair)
      assert.equal(cue.stageLook[3],i+1)
    }
    if(i===3)assert.deepEqual([...new Set(Object.values(cues).map(c=>c.stageLook[2]*6))],[0,1,2,3,4,5])
  }
  assert.throws(()=>sprintRun(0,119,pairFor('opening-bell')))
})

test('the live controller can edit both headlines and names and Guest has its own placement',()=>{
  const blocks=segments.map(([id])=>({id,sequence:id}))
  const {design,sequences}=directSprint({design:{looks:[{layers:[{id:'host',content:{source:'camera'}}]}],cameraRoles:{}},
    show:{segments:blocks},sequences:Object.fromEntries(blocks.map(b=>[b.id,{placements:[{source:'camera'}]}]))},headlines)
  assert.deepEqual(sequences.guest.placements.map(p=>p.source),['camera','rtc-guest'])
  assert.equal(design.controller.sections.length,4)
  for(const [key,field] of Object.entries(design.controller.fields)){
    const layer=design.looks.find(l=>l.layers.some(n=>n.id===key))
    assert.deepEqual(field.bindings[0].layouts,Object.values(pairFor(layer.id)))
    assert.equal(field.bindings[0].property,'text')
  }
})
test('the native paired graphs fit the 4K texture budget including layout surfaces',()=>{
  for(const [segment] of segments)for(const portrait of [true,false]){
    const passes=graph({segment,portrait,music,show:true})
    const layers=new Set()
    for(const p of passes){
      assert(p.inputs.length<=2)
      for(const input of p.inputs)if(input.kind==='layers')layers.add(input.nodes.join())
      assert(!/@[A-Z]/.test(p.body))
      assert(Buffer.byteLength(p.body)<=8192)
    }
    assert(passes.length+layers.size<=8)
    assert.equal(passes.at(-1).id,'floor')
    if(segment==='guest')assert(passes.some(p=>p.inputs.includes('rtc-guest')))
    if(segment==='brand-review')assert.deepEqual(passes.filter(p=>p.inputs.includes('posters')).map(p=>p.params[0]),[1,0])
  }
})
