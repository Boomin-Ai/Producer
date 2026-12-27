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
test('speaker, filaments, embers and horizon preserve local controls and reject invalid drive',()=>{
 const layers=['speaker','filaments','embers','horizon'].map(id=>({
   id,kind:id,size:.22,color:'#FF1457',accent:'#E0EEFF',width:.42,speed:.6,angle:-18,detail:.75,
   keyframes:[{offset:0,detail:1},{offset:1,detail:0}]
 }))
 const cue={id:'pressure',start:17,duration:24,composition:{layers}}
 const singles=layers.map(({kind,...props})=>({...props,shape:kind,start:17,duration:24}))
 const {edit}=applyMotion(fixture(),[cue,...singles])
 const native=edit.titles[0].style.motion.composition.layers
 assert.deepEqual(native.map(l=>l.kind),layers.map(l=>l.kind))
 for (const [i,l] of native.entries()) {
   assert.deepEqual(l.keys.map(k=>[k.at,k.property,k.value]),[[0,'detail',1],[23,'detail',0]])
   assert.deepEqual(edit.titles[i+1].style.motion.composition.layers[0],{...l,id:'art',x:.5,y:.5})
 }
 assert.throws(()=>applyMotion(fixture(),[{...singles[0],detail:1.1}]),/detail/)
 assert.throws(()=>applyMotion(fixture(),[{...singles[0],shape:'mask'}]),/shape/)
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

test('pose geometry and dry ink survive native authoring',()=>{
  const nodes=[{x:-1,y:0},{x:0,y:1},{x:1,y:0}]
  const pose=[nodes[0],{x:0,y:-1,incoming:[-.5,-.5]},nodes[2]]
  const cue={id:'blink',shape:'path',start:0,duration:9,nodes,pose,brush:.55,
    keyframes:[{offset:0,detail:0},{offset:.5,detail:1},{offset:1,detail:0}]}
  const result=applyMotion(fixture(),[cue]).edit.titles[0].style.motion.composition.layers[0]
  assert.deepEqual(result.pose,pose)
  assert.equal(result.brush,.55)
  assert.equal(result.keys.find(k=>k.at===4).value,1)
  for(const invalid of [{pose:pose.slice(1)},{pose:[...pose.slice(1),{x:5,y:0}]},{brush:1.2}]){
    assert.throws(()=>applyMotion(fixture(),[{...cue,...invalid}]))
  }
})

test('dimensional layers keep lens keys, material and dual-output spacing',()=>{
 const layers=[{id:'letter',kind:'solid',form:'B',finish:'chrome',lockSpacing:true,
   keyframes:[{offset:0,blur:.8},{offset:1,blur:0}]},{id:'mist',kind:'clouds'},{id:'rain',kind:'flock'}]
 const apply=ls=>applyMotion(fixture(),[{id:'intro',start:0,duration:36,composition:{layers:ls}}])
 const result=apply(layers).edit.titles[0].style.motion.composition.layers
 assert.equal(result[0].keys[1].value,0)
 assert.equal(result[0].form,'B')
 assert.equal(result[0].lockSpacing,true)
 for (const setting of [{form:'AB'},{finish:'unknown'},{blur:2},{lockSpacing:1},{kind:'flock',form:'A'}])
   assert.throws(()=>apply([{...layers[0],...setting}]))
})

test('atmosphere and glass are independent native layers',()=>{
 const layers = ['skyline','rain','lens'].map((kind,i)=>({
   id:'layer-'+i,kind,detail:.52,width:.78,speed:.37,blur:.14,
   keyframes:[{offset:0,y:.31},{offset:1,y:.63}]}))
 const t=applyMotion(fixture(),[{id:'blue-hour',start:0,duration:60,composition:{layers}}]).edit.titles[0]
 const actual=t.style.motion.composition.layers
 assert.deepEqual(actual.map(l=>l.kind),['skyline','rain','lens'])
 assert.equal(actual[2].keys[1].value,.63)
 assert.equal(actual[1].blur,.14)
 assert.throws(()=>applyMotion(fixture(),[{id:'bad',start:0,duration:60,composition:{layers:[{...layers[2],form:'A'}]}}]))
})

test('direct and layered paths keep native finishes and complete light probes',()=>{
  const nodes=[{x:-1,y:0},{x:0,y:1},{x:1,y:0}]
  const env=Array(16).fill('#22BBEE')
  for (const direct of [true,false]) {
    const draw=(extra={})=>{
      const path={nodes,finish:'gloss',environment:env,...extra}
      const cue=direct ? {shape:'path',...path} :
        {composition:{layers:[{id:'shape',kind:'path',...path}]}}
      return applyMotion(fixture(),[{id:'probe',start:0,duration:12,...cue}])
        .edit.titles[0].style.motion.composition.layers[0]
    }
    const layer=draw()
    assert.equal(layer.finish,'gloss')
    assert.deepEqual(layer.environment,env)
    for(const invalid of [{environment:env.slice(1)},{environment:Array(16).fill('opaque')},
      {environment:Array(272).fill('#000000')},{strokeOnly:true},{finish:'invalid'}])
      assert.throws(()=>draw(invalid))
  }
})

test('Light Wheel keeps physical controls on the native clock and rejects invalid combinations', async () => {
  const {readFile} = await import('node:fs/promises')
  const {cues:[plan]} = JSON.parse(await readFile(new URL('../../examples/motion/light-wheel.json', import.meta.url)))
  const {layers} = plan
  const cue = {id:plan.id, text:plan.text, start:0, duration:570, composition:{layers}}
  layers[4].keys = [{property:'angle',at:64,value:45,easing:'ease'}]
  const {edit} = applyMotion(fixture(), [cue])
  const result = edit.titles[0].style.motion.composition.layers
  assert.deepEqual(result.map(l=>l.kind), ['lightWheel','shore','spray','atmosphere','dolly'])
  assert.equal(result[4].keys[0].at,64)
  for (const invalid of [[{...layers[0],speed:-1}], [{...layers[0],travelOrigin:1e10}],
      [{...layers[0],keys:[{property:'speed',at:1,value:-1}]}],
      [layers[0],{...layers[1],travelOrigin:2}], layers.slice(1), [...layers,{...layers[1],id:'extra'}],
      [{...layers[0],shutter:180}], [layers[0],{...layers[2],keys:layers[4].keys}]]) {
    assert.throws(()=>applyMotion(fixture(), [{...cue,composition:{layers:invalid}}]))
  }
})

test('evolution, editable flight and an independent world clock use bounded controls', () => {
  const compile = layers => applyMotion(fixture(), [{
    id:'flight', start:0, duration:70, composition:{layers}
  }]).edit.titles[0].style.motion.composition.layers
  const machine = {id:'actor',kind:'evolution',speed:2,detail:.2,blur:.3}
  const flight = {id:'rig',kind:'flight',speed:-2,keys:[
    {property:'angle',at:30,value:45},{property:'angle',at:60,value:80}
  ]}
  const clock = {id:'world',kind:'clock',speed:1,keys:[
    {property:'speed',at:0,value:1,easing:'hold'},
    {property:'speed',at:20,value:0,easing:'hold'}
  ]}
  for(const actor of [machine,{...machine,kind:'lightWheel'}]) {
    const result = compile([actor,clock,flight])
    assert.equal(result[1].keys[1].value,0)
    assert.equal(result[2].speed,-2)
  }
  for(const layers of [[flight],[clock],[machine,{id:'extra',kind:'lightWheel'}],
    [machine,{...clock,speed:-1}],[machine,{...clock,keys:[{property:'speed',at:5,value:5}]}],
    [machine,{...flight,keys:[{property:'blur',at:3,value:.2}]}],
    [machine,flight,{...flight,id:'other'}]]) assert.throws(()=>compile(layers))
})
