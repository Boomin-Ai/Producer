import test from 'node:test'
import assert from 'node:assert/strict'
import graph from './scene-preview.test-helper.mjs'
import {lightClock} from './lights.mjs'
import {walkRun} from './walkthrough.mjs'

const pair = {landscape:'mint-landscape',vertical:'mint-vertical'}
const music = {bpm:162,phase:.047,breaks:[0,268,535,891,1157,1422],frames:1422,walkthrough:true}

function sections(track) {
  return track.breaks.slice(1).map((end,i)=>{
    const start=track.breaks[i], duration=end-start
    const {schedule,cues}=walkRun(i,duration,pair,track)
    const frames=Object.keys(schedule).map(Number)
    assert.equal(frames[0],0)
    assert.equal(frames.at(-1),duration-6)
    assert(frames.length>2)
    assert.deepEqual(Object.values(schedule),Object.keys(cues).map(Number))
    for(const frame of frames){
      const ms=schedule[frame]
      assert.equal(ms,Math.round(frame*1000/30))
      assert.equal(Math.round(ms*30/1000),frame)
      const {layout,camera,stageLook}=cues[ms]
      assert.deepEqual(layout,pair)
      assert([...camera.eye,...camera.target].every(Number.isFinite))
      assert(camera.fov>=12 && camera.fov<=110)
      const [key,hue,iris,card]=stageLook
      assert(key>=0 && key<=2 && hue>=0 && hue<=1 && iris>=0 && iris<=1)
      assert.equal(card,i+1)
    }
    return {start,duration,frames,poses:Object.values(cues)}
  })
}

test('all five stages hand off a continuous camera and wash with the graphic hidden',()=>{
  const run=sections(music)
  assert.equal(run.length,5)
  assert.equal(run.reduce((total,s)=>total+s.duration,0),1422)
  let previous
  for(const {poses} of run){
    const first=poses[0], last=poses.at(-1)
    assert.equal(first.stageLook[2],0)
    assert.equal(last.stageLook[2],0)
    assert(poses.some(p=>p.stageLook[2]===1))
    if(previous){
      assert.deepEqual(first.camera,previous.camera)
      assert.notEqual(first.camera,previous.camera)
      assert.deepEqual(first.stageLook.slice(0,3),previous.stageLook.slice(0,3))
    }
    previous=last
  }
})

test('interior camera arrivals land on the global 162 BPM downbeats at 30 fps',()=>{
  const barFrames=30*60*4/music.bpm
  const phaseFrames=music.phase*30
  for(const {start,frames} of sections(music)){
    // The opening cue and the six-frame exit hold belong to the handoff.
    for(const frame of frames.slice(1,-1)){
      const global=start+frame
      const bar=Math.round((global-phaseFrames)/barFrames)
      assert.equal(global,Math.round(phaseFrames+bar*barFrames))
    }
  }
})

test('short sections retain distinct editable marks and respect the exit hold',()=>{
  for(const duration of [30,33,45]){
    const breaks=music.breaks.map((_,i)=>i*duration)
    sections({...music,bpm:120,breaks,frames:breaks.at(-1)})
  }
  assert.throws(()=>walkRun(0,29,pair,{...music,breaks:[0,29]}))
  assert.throws(()=>walkRun(1,268,pair,music))
})

test('the music probe and all moving stage surfaces share a continuous clock in both views',()=>{
  const clock=lightClock(music)
  assert.match(clock,/frame\.cameraTarget\.w/)
  assert.match(clock,/frame\.stageLook\.w/)
  assert.match(clock,/268\.,267\.,356\.,266\./)
  for(const portrait of [false,true]){
    const stages=graph({portrait,show:true,music})
    for(const id of ['probe','coin','iris','glass','mount','member']){
      const {body}=stages.find(p=>p.id===id)
      assert(body.includes(clock),id)
      const surface=body.replace(clock,'')
      assert.match(surface,/\btrackTime\b/,id)
      assert.doesNotMatch(surface,/frame\.info\.z/,id)
    }
    const wall=stages.find(p=>p.id==='vault')
    assert.equal(wall.inputs[0],'probe')
    assert.match(wall.body,/bandData\.r/)
    assert.match(wall.body,/bandData\.b/)
  }
})

test('tubeFill adjusts both emitter and gap without changing the rest of the stage',()=>{
  for(const portrait of [false,true]){
    const make=tubeFill=>graph({portrait,show:true,music,settings:{tubeFill}})
    const levels=[0,1,2].map(make)
    const other=stages=>stages.filter(p=>p.id!=='vault')
    for(const stage of levels.slice(1))assert.deepEqual(other(stage),other(levels[0]))
    const walls=levels.map(stages=>stages.find(p=>p.id==='vault').body)
    for(const name of ['body','surround']){
      const line=new RegExp('let '+name+' = [^;]+;')
      assert.equal(new Set(walls.map(body=>body.match(line)?.[0])).size,3,name)
    }
    for(const bad of [-1,2.1,NaN])assert.throws(()=>make(bad))
  }
})
