import { test } from 'node:test'
import assert from 'node:assert/strict'
import { mkdtemp, readFile, writeFile, mkdir, rm } from 'node:fs/promises'
import { join } from 'node:path'
import { tmpdir } from 'node:os'
import { studio } from './studio.mjs'

const read = async file => JSON.parse(await readFile(file,'utf8'))
const save = (file,obj) => writeFile(file,JSON.stringify(obj))

test('source creation is exclusive and includes the offline stage',async t=>{
  const root=await mkdtemp(join(tmpdir(),'producer-setup-'))
  t.after(()=>rm(root,{force:true,recursive:true}))
  const src=join(root,'source')
  await studio('init',src,[])
  assert.equal((await read(join(src,'rundown.json'))).segments.length,5)
  assert.equal((await read(join(src,'banner.json'))).frames,48)
  await writeFile(join(src,'screen.html'),'keep')
  await assert.rejects(studio('init',src,[]),{code:'EEXIST'})
  assert.equal(await readFile(join(src,'screen.html'),'utf8'),'keep')
})

test('prepare preserves separate camera mounts, shared lower third, timed cloth and a shorter recut',async t=>{
  const root=await mkdtemp(join(tmpdir(),'producer-stage-'))
  t.after(()=>rm(root,{force:true,recursive:true}))
  const [src,house,web,studioDir] = ['source','house','web','studio'].map(x=>join(root,x))
  await studio('init',src,[])
  const file=join(src,'rundown.json')
  const rundown=await read(file)
  await mkdir(web)
  await mkdir(join(house,'Banner'),{recursive:true})
  const guest=rundown.segments.find(s=>s.guest)
  rundown.segments=[guest]
  await save(join(web,'source.json'),rundown)
  guest.seconds=9
  await save(file,rundown)
  const wide={host:[0,0,.5,1],data:[.5,0,.5,1]}
  const tall={host:[0,0,1,.5],data:[0,.5,1,.5]}
  await save(join(house,'geometry.json'),{wide,tall})
  await save(join(house,'Banner/paint.json'),{columns:4,frames:12,fps:24,looping:false})
  // This is a packer test. The Rust importer separately validates and decodes textures.
  for(const base of [join(web,'guest-wide'),join(web,'guest-tall'),join(house,'wide'),join(house,'tall'),join(house,'Banner/banner')])
    await writeFile(base+'.png',Buffer.concat([Buffer.from('89504e470d0a1a0a','hex'),Buffer.from(base)]))
  await studio('prepare',src,[house,web,studioDir])
  const {design,sequences}=await read(join(studioDir,'studio.json'))
  const layers=Object.fromEntries(design.looks[0].layers.map(x=>[x.id,x]))
  assert.deepEqual(layers.host.landscape,wide.host)
  assert.deepEqual(layers.host.vertical,tall.host)
  assert.equal(layers.guest.content.source,'rtc-guest')
  assert.equal(layers.animation.style.fill.frames,12)
  assert.equal(layers.animation.style.fill.fps,24)
  assert.equal(layers.animation.style.fill.looping,false)
  assert.equal(design.controller.fields['host-name'].input.default,rundown.host)
  assert.deepEqual(sequences['part-guest'].duration,{ticks:'9',rate:1})
  guest.title='Different display'
  await save(file,rundown)
  await assert.rejects(studio('prepare',src,[house,web,join(root,'bad')]),/Rebuild web/)
})
