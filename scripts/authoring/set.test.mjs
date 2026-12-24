import test from 'node:test'
import assert from 'node:assert/strict'
import {setDesign} from './set.mjs'
import {execFileSync} from 'node:child_process'
import {mkdtempSync,mkdirSync,readFileSync,rmSync,writeFileSync} from 'node:fs'
import {tmpdir} from 'node:os'
import {join} from 'node:path'
import {randomUUID} from 'node:crypto'
const shape=(id,start,duration)=>({
  id,start,duration,text:'Accent',kind:'title',
  style:{motion:{design:'composition',composition:{seed:13,
    layers:[{id:'rim',kind:'ring',color:'#FFA245',keys:[{at:0,property:'size',value:.25}]}]}}}
})
const sample=()=>({
  name:'After hours',fps:30,assets:{raw:{name:'private.mov'}},
  titles:[shape('b',12,35),{kind:'title',text:'Hold the line',start:11},
    {kind:'caption',text:'private transcript',start:0},shape('a',1,15)]
})
test('promo to set preserves ordered native layers and editability without recorded footage',()=>{
  const original=sample()
  const design=setDesign(original)
  assert.deepEqual(design.motionBadge.cues.map(t=>[t.id,t.start,t.duration]),[['a',0,15],['b',15,35]])
  assert.equal(design.motionBadge.cues[1].style.motion.composition.seed,13)
  assert.equal(design.controller.fields.topic.input.default,'Hold the line')
  assert.equal(design.motionBadge.heroLook,'headline')
  assert.equal(design.looks.length,4)
  assert.doesNotMatch(JSON.stringify(design),/private/)
  for(const look of design.looks) {
    for(const name of ['host','topic','title'])assert.ok(look.layers.some(l=>l.id===name))
    for(const l of look.layers)for(const [x,y,w,h] of [l.landscape,l.vertical]){
      assert.ok(x>=0&&x+w<=1&&y>=0&&y+h<=1&&w>0&&h>0)
    }
  }
  const guest=design.looks.find(l=>l.id==='conversation').layers.find(l=>l.id==='guest')
  assert.equal(guest.content.source,'rtc-guest')
  design.motionBadge.cues[0].style.motion.composition.layers[0].keys[0].value=.5
  assert.deepEqual(original,sample())
})
test('a conversion cannot silently substitute rendered video or bind a world',()=>{
  assert.throws(()=>setDesign({...sample(),titles:[]}),/native Motion/)
  assert.throws(()=>setDesign(sample(),'..'),/Invalid/)
  const bad=sample()
  bad.titles[0].style.motion.inputs=['face']
  assert.throws(()=>setDesign(bad),/without world/)
})
test('copy in the live header breaks at a word boundary',()=>{
  const edit=sample()
  edit.titles[1].text='One edit in both orientations with captions'
  assert.equal(setDesign(edit).controller.fields.topic.input.default,'One edit in both orientations with')
})
test('opening copy never borrows the start of the next scene',()=>{
  const edit=sample()
  edit.titles[1].duration=12
  edit.titles.push({kind:'title',text:'Together',start:12,duration:8},{kind:'title',text:'Next',start:23,duration:9})
  assert.equal(setDesign(edit).controller.fields.topic.input.default,'Hold the line · Together')
})
test('only the linked rehearsal receives the original project and timeline IDs',t=>{
  const root=mkdtempSync(join(tmpdir(),'set-link-'))
  t.after(()=>rmSync(root,{recursive:true,force:true}))
  const src=join(root,'Source.produceredit'), stub=join(root,'native-stub')
  mkdirSync(join(src,'media'),{recursive:true})
  const active=randomUUID(), project={id:randomUUID(),name:'Show',active,tabs:[{id:active,closed:false,view:{}}]}
  const edit={name:'Show',revision:0,assets:{},clips:[],fps:30,titles:[shape('ring',0,30)]}
  writeFileSync(join(src,'edit.json'),JSON.stringify({version:'producer.project/2',project,edit}))
  writeFileSync(stub,`#!/bin/sh
set -eu
case "$1" in
  --rehearse-authored-set) mkdir "$4"; printf '%s\\n' "$@" > "$4/arguments" ;;
  --export-authored-set) mkdir "$3" ;;
  --rehearse-layout-cues) mkdir "$3" ;;
  --benchmark-motion-set) if [ "$#" -ge 4 ] && [ "$4" = --live ]; then
    mkdir "$6"
    printf '{"layout":"%s","seconds":%s}' "$5" "$7" >"$6/report.json"
    exit 0
    fi
    printf '{"landscape":{},"portrait":{}}'; echo "$2" > "$PRODUCER_NATIVE_ROOM_HOME/benchmark" ;;
  *) exit 2 ;;
esac
`,{mode:0o700})
  const run=(...args)=>JSON.parse(execFileSync(process.execPath,[join(import.meta.dirname,'../producer.mjs'),...args],
    {env:{...process.env,PRODUCER_DEV_BINARY:stub},encoding:'utf8'}))
  const design=run('reference','world')
  const destination=join(root,'Design.json'), studio=join(root,'Fixture')
  writeFileSync(destination,JSON.stringify(design))
  assert.equal(run('set','--scene',destination,studio).id,design.id)
  assert.deepEqual(run('set-check',studio,join(root,'Live'),'--live','host','30'),
    {layout:'host-landscape',seconds:30})
  const concert=run('set','--scene','resonance',join(root,'Concert'))
  assert.equal(concert.stage,'resonance')
  assert.deepEqual(concert.layouts,['aperture','duet','solo'])
  const hall=JSON.parse(readFileSync(concert.design,'utf8'))
  assert.equal(hall.resonance.light,1)
  const aperture=hall.looks[0].layers[0]
  assert.ok(aperture.style.radius>=Math.max(aperture.landscape[3],aperture.vertical[2])*1080/2)
  assert.equal(hall.looks[1].layers[1].content.source,'rtc-guest')
  run('set-check',join(root,'Concert'),join(root,'Playback'))
  const stageCues=JSON.parse(readFileSync(join(root,'Playback','cues.json'),'utf8')).cues
  assert.deepEqual(stageCues.map(c=>c.guest),[false,false,true,false])
  const school=run('set','--scene','undertow',join(root,'World'))
  assert.equal(school.instances.length,6)
  const preset=JSON.parse(readFileSync(school.design,'utf8'))
  assert.deepEqual(school.layouts,['drift','tide','shoal'])
  assert.equal(preset.motionScene.instances[0].component,'ice')
  assert.equal(preset.motionScene.clock,'live')
  const changed=run('set','--scene',school.design,join(root,'OtherWorld'))
  assert.deepEqual(changed.instances,school.instances)
  run('set-check',join(root,'World'),join(root,'Review'))
  const cues=JSON.parse(readFileSync(join(root,'Review/cues.json'),'utf8'))
  assert.equal(cues.start,'drift-landscape')
  assert.deepEqual(cues.cues.slice(0,2).map(c=>[c.at,c.voice]),[[0,0],[0,1]])
  const linked=run('set',src,join(root,'Linked'),'--with-timeline')
  assert.equal(linked.id,'motion-live')
  assert.deepEqual(linked.linkedTimeline,{project:project.id,tab:active})
  assert.deepEqual(JSON.parse(readFileSync(linked.timeline)).project,project)
  assert.deepEqual(readFileSync(join(linked.room,'arguments'),'utf8').trim().split('\n').slice(4),[project.id,active])
  assert.doesNotMatch(readFileSync(linked.design,'utf8'),new RegExp(project.id+'|'+active))
  const rehearsal=join(root,'Rehearsal')
  run('set-check',join(root,'Linked'),rehearsal)
  assert.equal(readFileSync(join(linked.room,'benchmark'),'utf8').trim(),join(rehearsal,'set'))
  const flat=run('set',src,join(root,'Unlinked'),'standalone')
  assert.equal(flat.timeline,null)
  assert.equal(flat.linkedTimeline,null)
  assert.equal(readFileSync(join(flat.room,'arguments'),'utf8').trim().split('\n').length,4)
})

test('timed geometry overlays keep overlap, offsets and the tail of a longer edit',()=>{
  const a=shape('a',12,45), b=shape('b',18,20)
  a.style.motion.offset=7
  const source={name:'Test',fps:30,titles:[b,a],clips:[{start:66,duration:10}]}
  const {motionBadge}=setDesign(source,'timed',{timed:true})
  assert.deepEqual(motionBadge.cues.map(c=>[c.id,c.start,c.duration]),[['a',12,45],['b',18,20]])
  assert.equal(motionBadge.cues[0].style.motion.offset,7)
  assert.equal(motionBadge.duration,76)
  assert.deepEqual(source.titles,[b,a])
})

test('the layer budget is shared only between overlapping timed cues',()=>{
  const titles=Array.from({length:16},(_,i)=>shape('part-'+i,0,30))
  titles.push(shape('end',30,20))
  assert.equal(setDesign({name:'Overlap',titles,fps:30},'timed',{timed:true}).motionBadge.cues.length,17)
  titles[16].start=29
  assert.throws(()=>setDesign({name:'Overlap',titles,fps:30},'timed',{timed:true}),/16 simultaneous layers at frame 29/)
})
