import test from 'node:test'
import assert from 'node:assert/strict'
import {createHash} from 'node:crypto'
import {mkdir,mkdtemp,readFile,realpath,rm,writeFile} from 'node:fs/promises'
import {tmpdir} from 'node:os'
import {join} from 'node:path'
import {addBacking} from './backing.mjs'

async function fixture(t) {
  const roomDir=await mkdtemp(join(tmpdir(),'producer-show-backing-'))
  t.after(()=>rm(roomDir,{recursive:true,force:true}))
  await mkdir(join(roomDir,'assets'))
  const wav=join(roomDir,'Local.wav')
  // Include a LIST chunk so this also exercises files beyond a 44-byte header.
  const data=Buffer.alloc(56+4*1600*3)
  data.write('RIFF')
  data.writeUInt32LE(data.length-8,4)
  data.write('WAVEfmt ',8)
  data.writeUInt32LE(16,16)
  data.set([1,0,2,0,128,187,0,0,0,238,2,0,4,0,16,0],20)
  data.write('LIST',36)
  data.writeUInt32LE(4,40)
  data.write('INFOdata',44)
  data.writeUInt32LE(data.length-56,52)
  await writeFile(wav,data)
  const segments=[{segment:'one',duration:1},{segment:'two',duration:2}]
  const showRun={show:'test-show',set:'stage',segments}
  const project={edit:{fps:30,showRun,assets:{},clips:[],titles:[],lanes:{}},paths:{}}
  return {project,roomDir,wav,data,segments}
}

test('the private A1 and verified room asset share the exact 48 kHz samples',async t=>{
  const f=await fixture(t)
  const {asset,hash,frames,samples}=await addBacking(f)
  assert.equal(hash,createHash('sha256').update(f.data).digest('hex'))
  assert.equal(frames,3)
  assert.equal(samples,4800)
  assert.equal(f.project.paths[asset],await realpath(f.wav))
  assert.deepEqual(f.project.edit.clips,[{id:'show-backing',asset,lane:-1,start:0,sourceIn:0,duration:3,gainDb:0}])
  assert.deepEqual(await readFile(join(f.roomDir,'assets',hash+'.wav')),f.data)
  const manifest=JSON.parse(await readFile(join(f.roomDir,'show-music.json')))
  assert.deepEqual(manifest,{set:'stage',show:'test-show',hash,fps:30,offsets:{one:0,two:1}})
  await assert.rejects(addBacking(f),/A1/)
})

test('reject mismatched PCM or invalid shows before changing the edit',async t=>{
  const f=await fixture(t)
  f.segments[1].segment='one'
  await assert.rejects(addBacking(f),/unique/)
  f.segments[1].segment='two'
  f.segments[1].duration++
  await assert.rejects(addBacking(f),/Trim/)
  f.segments[1].duration--
  f.data.writeUInt32LE(44100,24)
  await writeFile(f.wav,f.data)
  await assert.rejects(addBacking(f),/48 kHz/)
  assert.deepEqual(f.project.edit.clips,[])
  assert.deepEqual(f.project.paths,{})
})

import {lights} from './lights.mjs'
import {lightRun,musicViews} from './music-run.mjs'
import graph from './scene-preview.test-helper.mjs'

test('a cue-aligned strip prioritizes a marked transient and releases between hits',async t=>{
  const {wav,data}=await fixture(t)
  const raw=Buffer.concat([data.subarray(0,56),Buffer.alloc(1600*4*150)])
  raw.writeUInt32LE(raw.length-8,4)
  raw.writeUInt32LE(raw.length-56,52)
  await writeFile(wav,raw)
  const spec={file:wav,bpm:120,phase:0,breaks:[0,30,60,90,120,150],kickFrames:[30],snareFrames:[31]}
  const music=await lights(spec)
  assert.deepEqual(music.curve[30],[1,0,0])
  assert.equal(music.curve[31][0],.8)
  assert.equal(music.curve[31][1],1)
  assert.equal(music.pixels.readUInt32BE(16),150)
  assert.deepEqual(music.curve,(await lights(spec)).curve)
  const {curve}=await lights({...spec,choreography:'walkthrough'})
  for(const [channel,peak,lead,decay] of [[0,30,5,13],[1,31,3,9]]){
    const band=curve.map(row=>row[channel])
    assert.equal(band[peak-lead],0)
    assert.equal(band[peak],1)
    for(let i=peak-lead;i<peak;i++)assert(band[i]<band[i+1])
    for(let i=peak;i<peak+decay;i++)assert(band[i]>band[i+1])
  }
  await assert.rejects(lights({...spec,choreography:'typo'}),/choreography/)
  await assert.rejects(lights({...spec,kickFrames:[150]}))
  await assert.rejects(lights({...spec,breaks:[0,30,60,90,120,153]}))
  for(const portrait of [true,false]){
    const stages=graph({portrait,show:true,music})
    assert.deepEqual(stages[0].inputs,['camera','light-track'])
    assert.match(stages[0].body,/cameraTarget.w/)
    assert.match(stages.find(x=>x.id==='vault').body,/bandData/)
    assert.equal(stages.length,8)
    for(const pass of stages)assert(!/@[A-Z]/.test(pass.body))
  }
})

test('the five music sections keep the close moves editable on exact frame boundaries',()=>{
  assert.equal(musicViews.length,6)
  for(const [i,length] of [90,178,178,178,87].entries()) {
    const {cues,schedule}=lightRun(i,length,{landscape:'a',vertical:'b'})
    assert.equal(schedule[0],0)
    assert.equal(+Object.keys(schedule).at(-1),length-6)
    for(const [frame,ms] of Object.entries(schedule)) {
      assert.equal(Math.round(ms*30/1000),Number(frame))
      assert.equal(cues[ms].stageLook[3],i+1)
      assert(cues[ms].camera.eye[2]>0)
    }
  }
})
