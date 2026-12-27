import test from 'node:test'
import assert from 'node:assert/strict'
import {compileWorld,worldCLI,worldContract} from './world.mjs'
import {loadExample} from './world-library.mjs'
import {rideRows} from './ride-course.mjs'

test('world example wheelhouse binds each control to one native vertex clip',async()=>{
  assert.ok((await worldCLI('example')).examples.includes('wheelhouse'))
  const recipe=JSON.parse(JSON.stringify(await loadExample('wheelhouse')))
  assert.deepEqual(recipe.ride,{rider:'rider',wheel:'wheel',rows:rideRows(),tunnel:{radius:5.52,centerHeight:1.48,clearance:.58}})
  for(const flag of [1,2,4,8])assert.ok(recipe.ride.rows.some(row=>row[5]&flag))
  const {source,report}=await compileWorld(recipe)
  assert.equal(report.frames,600)
  assert.ok(report.clipBytes<32*1024*1024 && report.triangles<250000)
  const scene=source.document.design.scene.objects.terrain.render.scene
  for(const id of [recipe.ride.rider,recipe.ride.wheel]){
    const [part,...rest]=scene.objects.filter(o=>o.id.startsWith('batch-'+id+'-'))
    assert.equal(rest.length,0)
    // The Dev player resolves these exact IDs from the packaged world JSON.
    assert.equal(part.id,'batch-'+id+'-0')
    assert.ok(source.files.has(part.mesh.vertexClip.digest+'.vclip'))
    assert.ok(!scene.graph?.bindings.some(b=>b.target===part.id))
  }
})

function fixture(){
  const actors=['pilot','tire'].map(id=>({id,position:[0,.32,0],nodes:[{type:'box',size:[.2,.3,.4]}]}))
  return {...worldContract().example,actors,ride:{rider:'pilot',wheel:'tire',rows:[[0,0,0,4,0,2],[0,0,-4,4,0,8]]}}
}

test('ride tunnel clearance is optional and must fit in the bore',async()=>{
  const r=fixture()
  assert.equal(worldContract().ride.flags.tunnel,4)
  for(const tunnel of [null,{}, {radius:3,centerHeight:0,clearance:3},{radius:2,centerHeight:Infinity,clearance:1}]){
    await assert.rejects(compileWorld({...r,ride:{...r.ride,tunnel}}),/tunnel/)
  }
})

test('ride rows require finite bounded coordinates, valid flags and decreasing Z',async()=>{
  const r=fixture(),[a,b]=r.ride.rows
  await compileWorld(r)
  const invalid=[[a],[a,a],[b,a],[a,b.slice(1)],Array.from({length:2049},(_,i)=>[0,0,-i,4,0,0])]
  for(const [column,value] of [[0,4097],[1,NaN],[2,-.001],[3,0],[3,1001],[4,-71],[5,-1],[5,16],[5,1.5]])
    invalid.push([a,b.with(column,value)])
  for(const rows of invalid)
    await assert.rejects(compileWorld({...r,ride:{...r.ride,rows}}),/ride rows/)
})

test('ride controls require distinct, untracked, single-batch actors on the axle',async()=>{
  const r=fixture()
  for(const wheel of ['pilot','missing'])
    await assert.rejects(compileWorld({...r,ride:{...r.ride,wheel}}),/distinct untracked/)
  for(const override of [{move:[{time:1,position:[0,.32,-1]}]},{physics:{floor:0}},{heading:[[0,0],[1,45]]}]){
    const a=fixture()
    Object.assign(a.actors[0],override)
    await assert.rejects(compileWorld(a),/distinct untracked/)
  }
  const box=r.actors[1].nodes[0]
  const split=[box,{...box,position:[1,0,0],fps:2,loopSeconds:1,keyframes:[{time:1,rotation:[0,90,0]}]}]
  for(const override of [{position:[0,.34,0]},{nodes:split},{panels:[{id:'mirror',position:[0,1,0],size:[1,1]}]}]){
    const a=fixture()
    Object.assign(a.actors[1],override)
    await assert.rejects(compileWorld(a),/one geometry batch/)
  }
})
