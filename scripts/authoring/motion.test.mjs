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
test('optical layers compile as independently editable native controls',()=>{
 const layers=['ribbon','neon','iris','prism','haze'].map(id=>({id,kind:id,color:'#CCEEFF',accent:'#00FFEE',speed:0}))
 const cue={id:'fx',start:12,duration:48,composition:{layers}}
 const {edit}=applyMotion(fixture(),[cue])
 assert.deepEqual(edit.titles[0].style.motion.composition.layers,layers)
})
test('Bézier and damped motion retain exact endpoints and independent keys',()=>{
 const path=[[.1,.2],[.45,.25],[.6,.15],[.9,.6]]
 const spring={property:'size',from:.04,to:.12}
 const {edit}=applyMotion(fixture(),[
   {clip:'host',keyframes:{path}},
   {id:'ink',start:0,duration:97,composition:{layers:[{kind:'prism',id:'ink',keyframes:{path,spring}}]}}
 ])
 const x=edit.clips[0].transform.keys.filter(k=>k.property==='x')
 assert.deepEqual([x[0].at,x[0].value,x.at(-1).at,x.at(-1).value],[87,.1,186,.9])
 const {keys}=edit.titles[0].style.motion.composition.layers[0]
 const sizes=keys.filter(k=>k.property==='size')
 assert.equal(keys.length,64)
 assert.equal(sizes.at(-1).value,.12)
 assert.ok(sizes.some(k=>k.value>.12))
 for(const keyframes of [{path,spring:{...spring,property:'x'}},{path:[[0,0]]},{spring:{...spring,cycles:99}},{spring:{...spring,to:5}}]){
   assert.throws(()=>applyMotion(fixture(),[{id:'bad',text:'Bad',keyframes,start:0,duration:60}]))
 }
})
test('lettering produces separate titles at grapheme boundaries on two curves',()=>{
 const cue={id:'arc',text:'A 👋🏾B',start:6,duration:32,recipe:'lettering',baseline:[[.2,.5],[.4,.3],[.6,.3],[.8,.5]],
   portrait:{baseline:[[.3,.3],[.4,.5],[.5,.6],[.7,.7]],size:.04}}
 const {edit}=applyMotion(fixture(),[cue])
 assert.deepEqual(edit.titles.map(t=>[t.text,t.start,t.start+t.duration]),[['A',6,38],['👋🏾',10,38],['B',12,38]])
 assert.equal(edit.titles.at(-1).x,.8)
 assert.equal(edit.titles.at(-1).style.portrait.x,.7)
 assert.throws(()=>applyMotion(fixture(),[{...cue,duration:8}]))
})
test('editable paths and masks preserve handles and reject malformed geometry atomically',()=>{
 const nodes=[{x:-1,y:0,outgoing:[-1,-1]},{x:1,y:0,incoming:[1,-1]},{x:0,y:1}]
 const shape={shape:'path',id:'badge',nodes,start:0,duration:20,strokeOnly:true,accent:'#FAD802'}
 const mask={kind:'mask',id:'cut',nodes,invert:true,detail:.04,keyframes:[{offset:0,size:.1},{offset:1,size:.5}]}
 const group={id:'reveal',start:0,duration:20,composition:{layers:[{id:'bg',kind:'fill'},mask]}}
 const {edit}=applyMotion(fixture(),[shape,group])
 const art=edit.titles[0].style.motion.composition.layers[0]
 assert.deepEqual(art.nodes,nodes)
 assert.equal(art.accent,shape.accent)
 assert.equal(art.strokeOnly,true)
 const cut=edit.titles[1].style.motion.composition.layers[1]
 assert.equal(cut.invert,true)
 assert.equal(cut.keys[1].at,19)
 for(const invalid of [{nodes:[]},{nodes:Array(33).fill(nodes[0])},{invert:'yes'},{strokeOnly:true},
   {nodes:[...nodes,{x:0,y:0,outgoing:[0,5]}]},{nodes:[...nodes,{x:0,y:0,code:'bad'}]}]){
   const p=fixture()
   const bad=structuredClone(group)
   Object.assign(bad.composition.layers[1],invalid)
   assert.throws(()=>applyMotion(p,[shape,bad]))
   assert.deepEqual(p,fixture())
 }
})
test('shutter angles and blend modes survive authoring and reject unsupported targets atomically',()=>{
  const sweep={id:'bar',kind:'box',shutter:270,blend:'screen',keyframes:[
    {offset:0,x:.2,angle:-30,easing:'ease'},{offset:1,x:.8,angle:45}
  ]}
  const cue={id:'exposure',start:0,duration:20,composition:{layers:[{id:'base',kind:'fill'},sweep]}}
  const shape={id:'dot',shape:'disc',shutter:90,start:0,duration:12}
  const {edit}=applyMotion(fixture(),[cue,shape])
  const bar=edit.titles[0].style.motion.composition.layers[1]
  assert.equal(bar.shutter,270)
  assert.equal(bar.blend,'screen')
  assert.equal(bar.keys.length,4)
  assert.equal(edit.titles[1].style.motion.composition.layers[0].shutter,90)
  for (const [blend,shutter] of [['normal',0],['add',360],['multiply',10],['difference',180]]) {
    applyMotion(fixture(),[{...cue,composition:{layers:[{...sweep,blend,shutter}]}}])
  }
  const project=fixture()
  for (const bad of [{shutter:-1},{shutter:361},{shutter:2.5},{shutter:'90'},{blend:'plus'},{kind:'iris'}]) {
    assert.throws(()=>applyMotion(project,[shape,{...cue,composition:{layers:[{...sweep,...bad}]}}]),/shutter|blend/)
    assert.deepEqual(project,fixture())
  }
  for (const bad of [{...cue,shutter:45},{...shape,blend:'screen'},{clip:'host',effect:'punch',shutter:180}])
    assert.throws(()=>applyMotion(project,[bad]),/shutter|blend/)
})
