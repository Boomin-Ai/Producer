import test from 'node:test'
import assert from 'node:assert/strict'
import {mkdtemp,rm,writeFile} from 'node:fs/promises'
import {tmpdir} from 'node:os'
import {join} from 'node:path'
import {compileWorld,worldCLI,worldContract,buildWorld} from './world.mjs'
import {loadExample} from './world-library.mjs'
import {arenaActors,switchyardRules} from './arena.mjs'

test('the public Switchyard recipe binds all 91 native game parts to single mesh clips',async()=>{
  assert.ok((await worldCLI('example')).examples.includes('switchyard'))
  const {arena,budget}=worldContract()
  assert.equal(arena.hz,120)
  assert.equal(arena.slots,10)
  const world=JSON.parse(JSON.stringify(await loadExample('switchyard')))
  assert.equal(world.arena.format,arena.format)
  assert.equal(world.arena.roster.length,arena.slots)
  const {source,report}=await compileWorld(world)
  assert.ok(report.objects<=budget.objects && report.clipBytes<=budget.clipBytes)
  const scene=source.document.design.scene.objects.terrain.render.scene
  // Keep these names independent of the generator. bindMatch looks them up by ID.
  const ids=['hands']
  for(const [part,count] of Object.entries({body:10,left:10,right:10,ball:36,spot:24}))
    for(let i=0;i<count;i++)ids.push(part+i)
  for(const id of ids){
    const matches=scene.objects.filter(o=>o.id.startsWith('batch-'+id+'-'))
    assert.deepEqual(matches.map(o=>o.id),['batch-'+id+'-0'])
    assert.ok(source.files.has(matches[0].mesh.vertexClip.digest+'.vclip'))
    assert.ok(!scene.graph?.bindings.some(b=>b.target===matches[0].id))
  }
})

function fixture(){
  const actors=arenaActors().map(id=>({id,position:[0,0,0],nodes:[{type:'box',size:[.2,.3,.4]}]}))
  return {...worldContract().example,actors,arena:switchyardRules()}
}

test('arena authoring rejects incomplete teams, invalid scripts and boxes crossing a spawn or boundary',async()=>{
  const world=fixture(),{roster,cover}=world.arena
  const invalid=(patch,re)=>assert.rejects(compileWorld({...world,arena:{...world.arena,...patch}}),re)
  await invalid({seed:0},/seed/)
  await invalid({roster:roster.slice(1)},/player scripts/)
  for(const change of [{name:' '},{reaction:0},{aggression:Infinity},{lane:14},{spread:-.01}])
    await invalid({roster:roster.with(0,{...roster[0],...change})},/player scripts/)
  await invalid({cover:[]},/cover boxes/)
  for(const change of [{x:13.9},{z:19.9},{hx:0},{hz:NaN},{height:-1}])
    await invalid({cover:[{...cover[0],...change}]},/cover boxes/)
})

test('arena parts cannot be missing, multiply driven or split across mesh batches',async()=>{
  const world=fixture(),[hands,...others]=world.actors
  await compileWorld(world)
  for(const other of [{ride:{}},{livePhysics:true}])
    await assert.rejects(compileWorld({...world,...other}),/one controller/)
  await assert.rejects(compileWorld({...world,actors:others}),/untracked arena actor hands/)
  const withHands=patch=>compileWorld({...world,actors:[{...hands,...patch},...others]})
  for(const change of [{move:[{}]},{heading:[[0,0]]},{physics:{}},{panels:[{}]},{nodes:[]}])
    await assert.rejects(withHands(change),/untracked arena actor hands/)
  const [box]=hands.nodes
  const animated={...box,fps:2,loopSeconds:1,keyframes:[{time:1,rotation:[0,90,0]}]}
  await assert.rejects(withHands({nodes:[box,animated]}),/one geometry batch for hands/)
})

test('arena-roster applies scripts to a fresh package without changing the original',async t=>{
  const tmp=await mkdtemp(join(tmpdir(),'arena-roster-'))
  t.after(()=>rm(tmp,{force:true,recursive:true}))
  const base=join(tmp,'base'),next=join(tmp,'next'),file=join(tmp,'players.json')
  const world=fixture()
  await buildWorld(world,base)
  const roster=await worldCLI('arena-roster',base)
  roster[1]={...roster[1],name:'Lou',reaction:.25,lane:-8}
  await writeFile(file,JSON.stringify(roster))
  await worldCLI('arena-roster',base,file,next)
  assert.deepEqual(await worldCLI('arena-roster',next),roster)
  assert.deepEqual(await worldCLI('arena-roster',base),world.arena.roster)
  await writeFile(file,JSON.stringify(roster.slice(1)))
  await assert.rejects(worldCLI('arena-roster',base,file,join(tmp,'bad')),/ten named/)
})
