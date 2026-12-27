import test from 'node:test'
import assert from 'node:assert/strict'
import {compileWorld,worldContract} from './world.mjs'
import {digest,pngRGB} from './landscape.mjs'
import {packDistrict} from './world-district.mjs'

test('a standalone world keeps camera and billboard inputs distinct',async()=>{
  const png=pngRGB(1,1,Buffer.from([0,240,61,3]))
  const camera={id:'feed',position:[1,2,0],size:[3,4]}
  const ad={...camera,id:'poster',position:[-1,2,0],source:'billboard'}
  const recipe={...worldContract().example,panels:[camera,ad]}
  await assert.rejects(compileWorld(recipe),/needs a PNG/)
  await assert.rejects(compileWorld({...recipe,billboardPNG:'./bad.png'}),/poster PNG/)
  const {source:{document,files}}=await compileWorld({...recipe,billboardPNG:png.toString('base64')})
  assert.deepEqual(files.get(digest(png)+'.png'),png)
  assert.equal(document.images.billboard,digest(png))
  const {terrain,water}=document.design.scene.objects
  assert.equal(water,undefined)
  assert.deepEqual(terrain.inputs,[{kind:'source',id:'camera'},{kind:'image',asset:'billboard'}])
  assert.deepEqual(terrain.render.scene.objects.slice(0,2).map(o=>o.input),[0,1])
})

test('static districts have separately verifiable bounded pages and preserve the resident budget',async()=>{
  const base=worldContract().example, first=await compileWorld(base)
  const recipe={...base,districts:[{nodes:[{...base.nodes[0],size:[1,2,.03],repeat:{count:360,step:[0,0,.06]}}]}]}
  const {source:{document,files},report}=await compileWorld(recipe)
  assert.equal(report.clipBytes,first.report.clipBytes)
  assert.ok(report.streaming.streamPages>1)
  let count=0
  for(const {mesh} of document.design.scene.objects.terrain.render.scene.objects){
    if(!mesh.streamClip)continue
    const {digest:address,directory}=mesh.streamClip
    const data=files.get(address+'.vclip')
    assert.equal(digest(data),address)
    assert.equal(data.toString('ascii',0,4),'PWS1')
    assert.equal(digest(data.subarray(0,16384)),directory)
    assert.equal(data.readUInt32LE(8),data.length)
    let cursor=16384
    for(let i=0;i<data.readUInt32LE(4);i++){
      const a=16+64*i
      const size=data.readUInt32LE(a+4)
      assert.equal(data.readUInt32LE(a),cursor)
      assert.ok(size>0&&size<=163840&&size%16384===0)
      assert.equal(digest(data.subarray(cursor,cursor+size)),data.toString('hex',a+32,a+64))
      cursor+=size
      count++
    }
    assert.equal(cursor,data.length)
  }
  assert.equal(count,report.streaming.streamPages)
  const invalid=Buffer.alloc(16+3*4+3*20)
  ;[3,3,1,30,0,1,99].forEach((n,i)=>invalid.writeUInt32LE(n,i*4))
  assert.throws(()=>packDistrict(invalid),/index/)
  invalid.writeUInt32LE(2,8)
  assert.throws(()=>packDistrict(invalid),/single-pose/)
})
