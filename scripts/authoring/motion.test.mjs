import test from 'node:test'
import assert from 'node:assert/strict'
import {applyMotion,motionExamples} from './motion.mjs'
const fixture=()=>({edit:{titles:[],clips:[{id:'host',sourceIn:87,duration:100,lane:1}]}})
test('native, split placement, composition and source-time transform',()=>{
  const {edit}=applyMotion(fixture(),motionExamples,{accent:'#DDFF43'})
  assert.equal(edit.titles[0].style.portrait.y,.4)
  assert.equal(edit.titles[0].style.animation.enter.kind,'rise')
  assert.equal(edit.titles[1].style.motion.composition.layers[0].keys.length,4)
  assert.equal(edit.titles[1].color,'#DDFF43')
  assert.deepEqual(edit.clips[0].transform.keys.map(k=>k.at),[87,93])
})
test('atomic errors, protected keyframes and locks',()=>{
  const p=fixture()
  assert.throws(()=>applyMotion(p,[...motionExamples,motionExamples[0]]),/duplicate/)
  assert.deepEqual(p,fixture())
  p.edit.lanes={1:{locked:true}}
  assert.throws(()=>applyMotion(p,motionExamples),/locked/)
  p.edit.lanes={}
  applyMotion(p,motionExamples)
  assert.throws(()=>applyMotion(p,[motionExamples[2]]),/replace/)
})
test('recipes expand to editable layers and staggered words',()=>{
 const project=fixture()
 const cues=['orbit','ripple','shutter','burst','cascade'].map(recipe=>({recipe,id:recipe,text:'One Two',start:4,duration:20}))
 const {edit}=applyMotion(project,cues)
 assert.deepEqual(edit.titles.slice(0,4).map(t=>t.style.motion.composition.layers.length),[10,3,2,10])
 assert.deepEqual(edit.titles.slice(4).map(t=>[t.start,t.text]),[[4,'One'],[8,'Two']])
})
test('keyframe offsets compile to source and local frames',()=>{
 const keyframes=[{offset:0,opacity:0,easing:'hold'},{offset:1,opacity:1}]
 const {edit}=applyMotion(fixture(),[{clip:'host',keyframes},{id:'hello',text:'Hello',start:6,duration:10,keyframes},{id:'art',shape:'disc',start:17,duration:9,keyframes}])
 assert.deepEqual(edit.clips[0].transform.keys.map(k=>k.at),[87,186])
 assert.equal(edit.titles[0].style.keys[1].at,9)
 assert.equal(edit.titles[1].style.motion.composition.layers[0].keys[1].at,8)
 for(const points of [[{offset:0,opacity:2}],[{offset:0,x:0},{offset:.001,x:1}],[{offset:1,css:'bad'}]])
   assert.throws(()=>applyMotion(fixture(),[{clip:'host',keyframes:points}]))
})
test('identity parent scale, layer overrides, keys and invalid input',()=>{
 const cue=motionExamples.at(-1)
 const {edit}=applyMotion(fixture(),[cue,{id:'pin',shape:'disc',size:.03,start:0,duration:9}])
 const [group,pin]=edit.titles
 assert.equal(group.size,.1)
 assert.equal(pin.style.portrait.size,.1)
 assert.equal(pin.style.motion.composition.layers[0].size,.03)
 assert.equal(group.style.motion.composition.layers[0].keys.at(-1).at,35)
 for(const l of [{id:'pin',kind:'box'},{id:'x',kind:'box',detail:2},{id:'x',kind:'noise'}]){
   const bad=structuredClone(cue)
   bad.composition.layers.push(l)
   assert.throws(()=>applyMotion(fixture(),[bad]))
 }
})
