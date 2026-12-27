import test from 'node:test'
import assert from 'node:assert/strict'
import {readFileSync} from 'node:fs'
import {buildGeometry} from './construction.mjs'
import {digest} from './landscape.mjs'

const docs = readFileSync(new URL('CONSTRUCTION.md',import.meta.url),'utf8')
const examples = [...docs.matchAll(/```json\n([\s\S]*?)\n```/g)].map(m=>JSON.parse(m[1]))
const box = {type:'box',size:[1,1,1]}
const mesh = {type:'mesh',vertices:[[0,0,0],[1,0,0],[0,1,0]],indices:[0,1,2]}
const range = (n,fn)=>Array.from({length:n},(_,i)=>fn(i))
const delta = (a,b)=>a.map((x,i)=>x-b[i])
const cross = ([x,y,z],[a,b,c])=>[y*c-z*b,z*a-x*c,x*b-y*a]
const dot = (a,b)=>a.reduce((s,x,i)=>s+x*b[i],0)
function near(actual,expected,error=.001) {
  assert.ok(Math.hypot(...delta(actual,expected))<=error,actual+' ≠ '+expected)
}

// Read the native wire format independently, including frame-major pose
// stride, quantized position units and the shader's int16 finish tag.
function decode({objects,files}) {
  assert.equal(new Set(objects.map(o=>o.id)).size,objects.length)
  return objects.map(o=>{
    const hash=o.mesh.vertexClip.digest, b=files.get(hash+'.vclip')
    assert.equal(digest(b),hash)
    const [count,n,frames,fps]=range(4,i=>b.readUInt32LE(4*i))
    assert.ok(count>=3 && count<=65535 && n%3===0 && n<=300000)
    assert.ok(frames>=1 && frames<=600 && fps>=1 && fps<=120)
    assert.equal(b.length,16+n*4+count*(4+16*frames))
    const indices=range(n,i=>b.readUInt32LE(16+4*i))
    assert.ok(indices.every(i=>i<count))
    const colors=16+4*n, data=colors+4*count
    function vertex(i,f=0) {
      const at=data+(i+count*f)*16
      return {
        p:range(3,k=>o.position[k]+o.scale[k]*b.readInt16LE(at+2*k)/8192),
        n:range(3,k=>b.readInt16LE(at+8+2*k)/32766),
        c:range(4,k=>b[colors+4*i+k]),surface:b.readInt16LE(at+6)
      }
    }
    return {o,count,indices,frames,fps,vertex}
  })
}
const compile=(nodes,opts={})=>decode(buildGeometry({nodes,duration:2,...opts}))

test('all documented JSON examples compile and animated clips are budgeted separately',()=>{
  const [recipe,parts,grid,morph]=examples
  const result=buildGeometry(recipe)
  const clips=decode(result)
  assert.deepEqual(clips.map(c=>c.frames),[1,61,61,61,61])
  assert.ok([...result.files.values()].reduce((s,b)=>s+b.length,0)<550000)
  assert.equal(clips.find(c=>c.o.emission>0).count,5*24)
  assert.ok(compile([...parts,grid,morph],{materials:recipe.materials}).length>1)
})

test('closed solids have outward winding, unit normals and consistent triangle orientation',()=>{
  const shapes=[box,{...box,bevel:.1,segments:3},{type:'sphere'},
    {type:'cylinder',topRadius:.5},{type:'tube',path:[[0,0,-1],[0,0,1]],radius:.3},
    {type:'sweep',path:[[0,0,-1],[0,0,1]],profile:[[-1,-1],[-1,1],[1,1],[1,-1]]}]
  for (const shape of shapes) {
    const [{indices,vertex}]=compile([shape])
    for (let i=0;i<indices.length;i+=3) {
      const [a,b,c]=indices.slice(i,i+3).map(j=>vertex(j))
      const face=cross(delta(b.p,a.p),delta(c.p,a.p))
      assert.ok(dot(face,a.p)>0,shape.type+' inside-out triangle '+i/3)
      for (const v of [a,b,c]) {
        assert.ok(Math.abs(Math.hypot(...v.n)-1)<.0001)
        assert.ok(dot(face,v.n)>0,shape.type+' inverted normal '+i/3)
      }
    }
  }
})

test('concave profiles retain the notch and transported sections survive a vertical tangent',()=>{
  const [extrude]=examples[1]
  const [{indices,vertex}]=compile([extrude])
  let area=0
  for (let i=0;i<indices.length;i+=3) {
    const [a,b,c]=indices.slice(i,i+3).map(j=>vertex(j).p)
    if ([a,b,c].every(v=>v[2]>0)) area+=cross(delta(b,a),delta(c,a))[2]/2
  }
  assert.ok(Math.abs(area-8)<.002)
  const path=[[0,0,0],[1,1,0],[1,2,0],[1,3,0],[0,4,0]]
  const [pipe]=compile([{type:'tube',path,radius:.2,segments:8,caps:false}])
  assert.equal(pipe.count,40)
  for (let j=0;j<5;j++) {
    const v=pipe.vertex(j*8)
    assert.ok(Math.abs(Math.hypot(...delta(v.p,path[j]))-.2)<.0002)
    if (j) assert.ok(dot(v.n,pipe.vertex((j-1)*8).n)>.99)
  }
})

test('nested transforms preserve normal perpendicularity under shear and arbitrary pivots',()=>{
  const [clip]=compile([{type:'group',position:[4,2,0],rotation:[0,0,90],scale:[2,3,1],children:[
    {...mesh,pivot:[1,0,0],position:[0,1,0],rotation:[0,45,0]}
  ]}])
  const a=clip.vertex(0),b=clip.vertex(1),c=clip.vertex(2)
  near(b.p,[1,4,0])
  near(a.p,[1,4-Math.SQRT2,Math.SQRT1_2])
  assert.ok(Math.abs(dot(delta(b.p,a.p),a.n))<.0002)
  assert.ok(Math.abs(dot(delta(c.p,a.p),a.n))<.0002)
})

test('render-time frame addresses recover parent movement, child hinge and held endpoint',()=>{
  const [clip]=compile([{type:'group',fps:4,keyframes:[{time:2,position:[10,0,0]}],
    children:[{...mesh,pivot:[0,0,0],position:[0,2,0],curve:'smooth',
      keyframes:[{time:1,rotation:[0,90,0]}]}]}])
  assert.equal(clip.frames,9)
  near(clip.vertex(1,0).p,[1,2,0])
  const angle=Math.PI/2*.15625
  near(clip.vertex(1,1).p,[1.25+Math.cos(angle),2,-Math.sin(angle)])
  near(clip.vertex(1,4).p,[5,2,-1])
  near(clip.vertex(1,8).p,[10,2,-1])
  near(clip.vertex(1,8).n,[1,0,0])
})

test('morph weights add local deltas before world transforms and recompute shared normals',()=>{
  const [clip]=compile([{...examples[3],position:[1,2,3]}])
  assert.equal(clip.frames,24)
  assert.equal(clip.fps,12)
  near(clip.vertex(2,0).p,[2,4,3])
  near(clip.vertex(2,12).p,[2.24,4.1,3.4])
  assert.ok(clip.vertex(2,12).n[1]<-.15)
  assert.deepEqual(clip.vertex(2,12).c,[221,153,85,255])
  near(clip.vertex(2,1).p,clip.vertex(2,23).p)
})

test('repeat, explicit instances and scatter are deterministic and material-aware',()=>{
  const nodes=[
    {...mesh,repeat:{count:3,step:[0,2,0],turn:[0,0,90]}},
    {...mesh,instances:[{position:[1,0,0]},{position:[2,0,0],material:'#40fabb',scale:3}]},
    {type:'group',id:'forest',children:[mesh],
      scatter:{count:10,size:[16,0,4],yaw:[0,360],scale:[.8,1.5],materials:['#ffaa11','#ff1133']}}
  ]
  const recipe={nodes,duration:1,seed:321}
  const result=buildGeometry(recipe)
  assert.deepEqual(result,buildGeometry(structuredClone(recipe)))
  assert.notDeepEqual(result,buildGeometry({...recipe,seed:123}))
  const [clip]=decode(result)
  assert.equal(clip.count,45)
  near(clip.vertex(4).p,[0,3,0])
  near(clip.vertex(13).p,[5,0,0])
  assert.deepEqual(clip.vertex(13).c,[64,250,187,255])
})

test('co-batched surfaces keep distinct finish tags in every pose, lamps keep their radius',()=>{
  const materials={
    wall:{color:'#995544',surface:'brick'},road:{color:'#171816',surface:'asphalt'},
    light:{color:'#fffcee',surface:'lamp',engraving:[8,0],emission:1.25}
  }
  const nodes=[{type:'group',keyframes:[{time:1,rotation:[0,180,0]}],
    children:[{...box,material:'wall'},{...box,material:'road'}]},
    {type:'facade',size:[6,9],columns:2,rows:3,lit:'light',litChance:1}]
  const [walls,lamps]=compile(nodes,{materials})
  for (const f of [0,1,16]) {
    assert.equal(walls.vertex(0,f).surface,2)
    assert.equal(walls.vertex(24,f).surface,5)
  }
  assert.equal(lamps.count,24)
  assert.equal(lamps.vertex(0).surface,9)
  assert.deepEqual(lamps.o.engraving,[8,0])
  assert.equal(lamps.o.emission,1.25)
})

test('inline OBJ accepts negative references, flat quads and indexed normals without resolving paths',()=>{
  const body='mtllib ignored.mtl\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n'
  const [clip]=compile([{type:'obj',text:body+'f -4 -3 -2 -1'}])
  const [smooth]=compile([{type:'obj',text:body+'vn 0 0 1\nf 1//1 2//1 3//1\nf 1//1 3//1 4//1'}])
  assert.equal(smooth.count,4)
  assert.deepEqual(clip.indices,smooth.indices)
  near(smooth.vertex(3).p,[0,1,0])
  near(clip.vertex(0).n,[0,0,1])
})

test('spatial batching relaxes to reserve object slots and respects vertex ceilings',()=>{
  const nodes=[{...box,repeat:{count:8,step:[100,0,0]}}]
  assert.equal(compile(nodes).length,8)
  assert.equal(compile(nodes,{maxObjects:2}).length,2)
  const split=compile([{...box,repeat:{count:2800,step:[.01,0,0]}}])
  assert.equal(split.length,2)
  assert.equal(split.reduce((s,c)=>s+c.count,0),2800*24)
})

test('128 independent finishes share identical geometry and a 129th finish fails',()=>{
  const materials=Object.fromEntries(range(129,i=>['metal-'+i,{metallic:i/128}]))
  const nodes=range(129,i=>({...box,material:'metal-'+i}))
  const result=buildGeometry({nodes:nodes.slice(0,128),materials,duration:1})
  assert.equal(result.objects.length,128)
  assert.equal(result.files.size,1)
  assert.throws(()=>buildGeometry({nodes,materials,duration:1}),/batches/)
  assert.throws(()=>buildGeometry({nodes,materials,duration:1,maxObjects:129}),/maxObjects/)
})

test('invalid recipes reject bad topology, singular transforms, incompatible clocks and excessive work',()=>{
  const invalid=[
    [{...box,scale:0},/scale/],
    [{...box,bevel:.5},/bevel/],
    [{...box,material:'missing'},/Unknown material/],
    [{...box,postion:[0,0,0]},/postion/],
    [{...box,position:[1001,0,0]},/centre/],
    [{...mesh,indices:[0,2,3]},/index/],
    [{...mesh,poses:{x:[[1,0,0]]}},/pose/],
    [{...mesh,keyframes:[{time:1,weights:{wave:.7}}]},/wave/],
    [{...mesh,poses:{flat:[[0,0,0],[1,0,0],[2,0,0]]},weights:{flat:1}},/Collapsed/],
    [{...mesh,keyframes:[{time:1},{time:1}]},/increase/],
    [{type:'obj',text:'v 0 0 0\nf 1 2 3'},/OBJ index/],
    [{type:'extrude',depth:1,profile:[[0,0],[1,1],[1,0],[0,1]]},/intersecting/],
    [{type:'tube',radius:.2,path:[[0,0,0],[0,1,0],[0,0,0]]},/Degenerate/],
    [{...box,loopSeconds:.23,fps:2,keyframes:[{time:0}]},/600 frames/],
    [{type:'group',fps:2,keyframes:[{time:1}],children:[{...box,fps:4}]},/moving branch/],
    [{type:'sphere',segments:512,rings:512},/65535 vertices/],
    [{type:'sphere',segments:128,rings:200,fps:100,keyframes:[{time:2}]},/64 MiB/]
  ]
  for (const [node,expected] of invalid) assert.throws(()=>compile([node]),expected)
  assert.throws(()=>compile([{...box,id:'a'},{...box,id:'a'}]),/duplicate/)
  assert.throws(()=>compile([box,{...box,material:'lamp'}],{
    materials:{lamp:{emission:1}},maxObjects:1}),/batches/)
})

test('bind space skin blends after morph, propagates parent transforms and resets per copy',()=>{
  const joints=[{keyframes:[{time:1,position:[2,0,0]}]},
    {parent:0,pivot:[1,0,0],keyframes:[{time:1,rotation:[0,0,90]}]}]
  const skin={joints,weights:[[[0,1]],[[1,1]],[[0,.5],[1,.5]]]}
  const node={...mesh,skin,vertices:[[0,0,0],[1,0,0],[2,1,0]],fps:2,
    poses:{up:[[0,0,0],[1,0,0],[2,1,1]]},keyframes:[{time:1,weights:{up:1}}]}
  const [clip]=decode(buildGeometry({duration:1,nodes:[node]}))
  near(clip.vertex(2,0).p,[2,1,0])
  near(clip.vertex(2,2).p,[3,1,1])
  near(clip.vertex(1,2).p,[3,0,0])
  assert.throws(()=>buildGeometry({duration:1,nodes:[{...node,skin:{...skin,joints:[{parent:0}]}}]}),/parent/)
  assert.throws(()=>buildGeometry({duration:1,nodes:[{...node,skin:{...skin,weights:[[[0,.5]],[[0,1]],[[0,1]]]}}]}),/add to one/)
})

test('reflective decks opt in without changing the metal finish code',()=>{
  for(const [surface,code] of [['mirror',10],['metal',6]]){
    const [deck]=compile([{type:'box',size:[4,.1,8],material:'deck'}],
      {materials:{deck:{color:'#aaaaaa',surface,metallic:.7}}})
    assert.equal(deck.vertex(0).surface,code)
    assert.ok(deck.indices.some(i=>deck.vertex(i).n[1]>.99))
  }
})

test('organic finishes survive vertex packing in a shared draw',()=>{
  const materials={fur:{surface:'fur'},cornea:{surface:'cornea'},membrane:{surface:'membrane'}}
  const [p]=compile(Object.keys(materials).map((material,i)=>({type:'box',position:[i,0,0],size:[.1,.1,.1],material})),{materials})
  assert.deepEqual([0,24,48].map(i=>p.vertex(i).surface),[11,12,13])
})
