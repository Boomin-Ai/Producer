import {test} from 'node:test'
import assert from 'node:assert/strict'
import {sourceFor} from './build.mjs'
import {motion,commercial} from './motion.mjs'

// Walk the authored graph and native sequence side by side. A valid object can
// still be unusable if its source is missing in the active sequence or if the
// inspector targets an unbound layer in one of the two presentation layouts.
for(const id of ['classic','screen','dialogue',...Object.keys(commercial)]){
  test(id+' has connected passes, editable type and placed sources in both views',async()=>{
    const {document,segments}=await sourceFor(id)
    const {design,sequences,show,images}=document
    assert.equal(design.scene.clock,'timeline')
    const {fields,sections}=design.controller
    assert.deepEqual(sections.flatMap(section=>section.controls).sort(),Object.keys(fields).sort())
    const used=new Set()
    for(const item of show.segments){
      const {look,frames}=segments.find(s=>s.id===item.id)
      const layers=design.looks.find(l=>l.id===look).layers
      const sequence=sequences[item.sequence]
      assert.deepEqual(sequence.duration,{ticks:String(frames),rate:30})
      const placed=sequence.placements.map(p=>p.source)
      const text=new Set()
      const path=new Set()
      function visit(key){
        assert.ok(!path.has(key),'cycle at '+key)
        path.add(key)
        const {inputs,render}=design.scene.objects[key]
        assert.equal(render.kind,'surface')
        assert.ok(Buffer.byteLength(render.shader)<=8192)
        assert.doesNotMatch(render.shader,/@[A-Z]/)
        assert.equal(render.fields.length,4)
        for(const field of render.fields)if(field)used.add(field)
        for(const ref of inputs){
          if(ref.kind==='pass')visit(ref.id)
          else if(ref.kind==='image')assert.ok(images[ref.asset])
          else if(ref.kind==='sourceLayer'){
            const matches=layers.filter(l=>l.id===ref.id&&l.content.kind==='source')
            assert.equal(matches.length,1,ref.id)
            assert.ok(placed.includes(matches[0].content.source),ref.id)
          }
          else if(ref.kind==='layers')for(const node of ref.nodes)text.add(node)
          else assert.fail('Unexpected reference '+ref.kind)
        }
        path.delete(key)
      }
      visit(design.scene.views[look].output)
      for(const side of ['landscape','vertical']){
        assert.equal(item[side],look+'-'+side)
        for(const node of text){
          const layer=layers.find(l=>l.id===node)
          assert.equal(layer.content.kind,'text')
          const [x,y,w,h]=layer[side]
          assert.ok(x>=0&&y>=0&&w>0&&h>0&&x+w<=1.001&&y+h<=1.001,node)
          const [key,field]=Object.entries(fields).find(([,f])=>f.bindings?.some(
            b=>b.path===node&&b.property==='text'&&b.layouts.includes(item[side])))??[]
          assert.equal(field?.input.kind,'text',node+' '+item[side])
          used.add(key)
        }
      }
    }
    assert.deepEqual([...used].sort(),Object.keys(fields).sort())
  })
}

for(const id of Object.keys(commercial)){
  test(id+' ties sound samples and picture to the same 450-frame timeline',async()=>{
    const breaks=[0,62,141,211,346,450]
    const {segments,design}=await motion(id,{breaks})
    const {document,files}=await sourceFor(id)
    const key=id+'-response'
    const fallback=files.get(document.images[key]+'.png')
    assert.equal(fallback.readUInt32BE(16),900)
    assert.equal(fallback.readUInt32BE(20),1)
    assert.deepEqual(segments.map(s=>s.frames),breaks.slice(1).map((v,i)=>v-breaks[i]))
    for(const [i,{look}] of segments.entries()){
      const passes=Object.entries(design.scene.objects).filter(([name])=>name.startsWith(look+'-'))
      const audio=passes.filter(([,o])=>o.inputs.some(r=>r.asset===key))
      assert.ok(audio.length>=2)
      for(const [,pass] of audio){
        assert.equal(pass.render.fields[1],'response')
        assert.ok(pass.render.shader.includes('select('+breaks[i].toFixed(4)+',frame.cameraTarget.w-1.'))
        assert.match(pass.render.shader,/frameAt=clamp\(firstFrame\+floor\(clock\*30\./)
      }
    }
  })
}

test('refuse invalid cut sheets before rendering',async()=>{
  await assert.rejects(motion('missing'),/Unknown commercial/)
  for(const breaks of [[0,60,90,190,250,449],[1,70,157,220,300,450],
    [0,20,130,240,310,450],[0,100,200,198,320,450],[0,102,,281,344,450],
    [0,130,200.5,270,350,450],[0,60,130,190,450]]){
    await assert.rejects(motion('kinetic',{breaks}),/5 shots/)
  }
})

test('response stays neutral in silence, including the opening frame',async()=>{
  const {response}=await import('./response.mjs')
  const {inflateSync}=await import('node:zlib')
  const {image,events}=response(null,commercial.orchard.cuts)
  const bytes=inflateSync(image.subarray(41,41+image.readUInt32BE(33)))
  assert.equal(bytes.length,1+900*3)
  assert(bytes.every(x=>x===0))
  assert.deepEqual(events,[])
})
