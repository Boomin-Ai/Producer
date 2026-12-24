import {test} from 'node:test'
import assert from 'node:assert/strict'
import {createHash} from 'node:crypto'
import {sourceFor,collection} from './build.mjs'

test('six paired productions plus three private-ready commercial templates',()=>{
  for(const kind of ['flat','interior','motion'])assert.equal(Object.values(collection).filter(r=>r[3]===kind).length,3)
  assert.equal(new Set(Object.values(collection).map(r=>r[2])).size,9)
  assert(!Object.hasOwn(collection,'aic'))
})
for(const id of ['mercer','gallery','kitchen']){
  test(id+' pairs physical mounts, camera moves and controller fields',async()=>{
    const {document,files,segments,cameras,lanes,timeline}=await sourceFor(id)
    const {design,geometry,images}=document
    const {objects,views}=design.scene
    const {scene,vertical}=objects.art.render
    assert.equal(objects.art.render.kind,'geometry')
    assert.deepEqual(objects.lens.inputs,[{kind:'sourceLayer',id:'host'}])
    assert.deepEqual(objects.room.inputs,[{kind:'pass',id:'art'}])
    assert.deepEqual(images,{})
    assert(Object.keys(geometry).length>=12)
    assert.equal(segments.length,5)
    assert.equal(segments.reduce((t,s)=>t+s.frames,0),720)
    assert.equal(new Set(scene.objects.map(o=>o.id)).size,scene.objects.length)
    for(const path of [...Object.values(geometry),...Object.values(images).map(h=>h+'.png')]){
      assert.equal(createHash('sha256').update(files.get(path)).digest('hex'),path.split('.')[0])
    }
    for(const key of ['display','folio']){
      const panel=scene.objects.find(o=>o.id===key)
      const frame=id+'-'+key+'-frame'
      assert.deepEqual(panel.position,scene.objects.find(o=>o.id===frame).position)
      assert.deepEqual(vertical[key].position,vertical[frame].position)
      assert.notDeepEqual(panel.position,vertical[key].position)
      for(const m of [panel,vertical[key]])assert.equal(m.scale[0]/m.scale[1],m.textureAspect)
    }
    const {fields,sections}=design.controller
    const controls=sections.flatMap(s=>s.controls)
    assert.deepEqual(controls.sort(),Object.keys(fields).sort())
    assert.equal(fields['subject-x'].input.vertical,'subject-y')
    const used=new Set(Object.values(objects).flatMap(o=>o.render.fields??[]))
    for(const field of controls)assert(used.has(field)||fields[field].bindings?.length>0,field)
    let last
    for(const s of segments){
      const look=design.looks.find(l=>l.id===s.look)
      assert(look.layers.find(layer=>layer.id==='host'&&layer.content.source==='camera'))
      const [lens,card]=views[s.look].inputs.art
      assert.equal(lens.id,'lens')
      for(const node of objects[card.id].inputs[0].nodes){
        assert(look.layers.some(l=>l.id===node&&l.content.kind==='text'))
        for(const layout of ['landscape','vertical']){
          assert(fields[node].bindings[0].layouts.includes(s.look+'-'+layout))
        }
      }
      const keys=Object.keys(timeline[s.id]).map(Number)
      assert(keys[0]===0&&keys.at(-1)<s.frames)
      const shots=keys.map(k=>lanes[s.id][Math.round(k*1000/30)].camera)
      assert.equal(Object.keys(cameras[s.look+'-landscape'].views).length,6)
      if(last)assert.deepEqual(shots[0],last)
      last=shots.at(-1)
    }
    assert.deepEqual(last,lanes[segments[0].id][0].camera)
    // Horizontal viewing direction completes a full orbit without a flip.
    let arc=0
    for(const {marks} of segments){
      const [a,b]=marks.map(({camera:{eye,target}})=>Math.atan2(eye[0]-target[0],eye[2]-target[2]))
      const diff=Math.atan2(Math.sin(b-a),Math.cos(b-a))
      assert(Math.abs(diff)<Math.PI*.75)
      arc+=diff
    }
    assert(Math.abs(Math.abs(arc)-Math.PI*2)<1e-6)
  })
}

test('Mercer spatial batches preserve every indexed triangle at codec precision',async()=>{
  const {room}=await import('./loft.mjs')
  const {spatialBatches}=await import('./interior.mjs')
  const geometry=room(),groups=spatialBatches(geometry,39)
  assert.equal(groups.length,39)
  // Compare world coordinates after decoding, including triangles crossing
  // a split plane. Reordering triangles is fine. Winding must stay intact.
  function signatures(parts){
    const tris=[]
    for(const {tile} of parts){
      const bytes=tile.encode()
      const points=bytes.readUInt32LE(0),n=bytes.readUInt32LE(4)
      const base=16+4*n,poses=base+4*points,step=tile.scale/8192
      const key=Array.from({length:points},(_,i)=>{
        const q=poses+i*16
        const xyz=tile.center.map((c,k)=>c+step*bytes.readInt16LE(q+2*k))
        return xyz.join(',')+':'+bytes.readUInt32LE(base+i*4)+':'+bytes.readUIntLE(q+8,6)
      })
      for(let j=0;j<n;j+=3){
        tris.push([0,1,2].map(k=>key[bytes.readUInt32LE(16+4*(j+k))]).join('/'))
      }
    }
    return tris.sort()
  }
  const a=signatures(geometry),b=signatures(groups)
  assert.equal(a.length,b.length)
  assert.equal(a.findIndex((s,i)=>s!==b[i]),-1)
})
