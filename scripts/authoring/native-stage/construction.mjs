// Compile scene hierarchies at author time. Producer only sees indexed vertex
// clips and ordinary geometry objects. See CONSTRUCTION.md for the input format.
import {Tile, digest} from './landscape.mjs'

const MAX_BYTES = 64 * 1024 * 1024
const MAX_POINTS = 65535, MAX_INDICES = 300000
const ZERO = [0,0,0], ONE = [1,1,1], X = [1,0,0], Y = [0,1,0], Z = [0,0,1]
const SURFACES = ['legacy','plain','brick','window','concrete','asphalt','metal','water','foliage','lamp','mirror','fur','cornea','membrane']
const add = (a,b) => [a[0]+b[0], a[1]+b[1], a[2]+b[2]]
const sub = (a,b) => [a[0]-b[0], a[1]-b[1], a[2]-b[2]]
const mul = (a,k) => [a[0]*k,a[1]*k,a[2]*k]
const dot = (a,b) => a[0]*b[0]+a[1]*b[1]+a[2]*b[2]
const cross = ([x,y,z],[a,b,c]) => [y*c-z*b,z*a-x*c,x*b-y*a]
const range = (count,fn) => Array.from({length:count},(_,i)=>fn(i))
const tau = Math.PI*2

function check(ok,message) {
  if (!ok) throw RangeError(message)
}
function unit(v) {
  const h = Math.hypot(...v)
  check(h>1e-12 && Number.isFinite(h),'Degenerate vector or triangle')
  return mul(v,1/h)
}
function record(x,label,allowed) {
  check(x && typeof x==='object' && !Array.isArray(x),label+' must be an object')
  if (allowed) for (const k of Object.keys(x)) check(allowed.includes(k),'Unknown '+label+' field '+k)
  return x
}
function list(x,label,min=1,max=65535) {
  check(Array.isArray(x) && x.length>=min && x.length<=max,label+' needs '+min+'–'+max+' entries')
  return x
}
function number(x,label,min=-Infinity,max=Infinity) {
  check(Number.isFinite(x) && x>=min && x<=max,label+' must be a finite number in '+min+'…'+max)
  return x
}
function integer(x,label,min,max) {
  check(Number.isInteger(x),label+' must be an integer')
  return number(x,label,min,max)
}
function vec(x,label,n=3,min=-Infinity,max=Infinity) {
  list(x,label,n,n)
  for (const v of x) number(v,label,min,max)
  return x
}
const scale3 = s => vec(typeof s==='number' ? [s,s,s] : s,'scale',3,1e-6)
function rgb(color) {
  check(typeof color==='string' && /^#[a-f0-9]{6}$/i.test(color),'Expected #rrggbb color')
  return range(3,i=>parseInt(color.slice(i*2+1,i*2+3),16))
}
function finish(value) {
  const m = typeof value==='string' ? {color:value} :
    record(value,'material',['color','surface','metallic','roughness','emission','engraving'])
  const surface = SURFACES.indexOf(m.surface ?? 'plain')
  check(surface>0,'Unknown surface '+m.surface)
  const props = {
    roughness:number(m.roughness ?? .7,'roughness',.02,1),
    metallic:number(m.metallic ?? 0,'metallic',0,1),
    emission:number(m.emission ?? 0,'emission',0,2)
  }
  if (m.engraving!==undefined) props.engraving = vec(m.engraving,'engraving',2,0,256)
  return {props,surface,color:rgb(m.color ?? '#ffffff')}
}

// Hash the full parent/instance path, so inserting a sibling with its own ID
// does not shift unrelated window patterns or scatter positions.
function random(seed,path) {
  let state = seed ^ 2166136261
  for (let i=0;i<path.length;i++) state = Math.imul(state ^ path.charCodeAt(i),16777619)
  return () => {
    state = (state + 0x6d2b79f5)|0
    let t = Math.imul(state ^ (state>>>15),1|state)
    t ^= t + Math.imul(t ^ (t>>>7),61|t)
    return ((t ^ (t>>>14))>>>0)/4294967296
  }
}

// A transform stores its three basis columns followed by translation.
// Compose the complete affine map before taking the inverse-transpose for
// normals. Nested anisotropic scales can introduce shear.
const identity = [X,Y,Z,ZERO]
const linear = ([x,y,z],[a,b,c]) => [
  x[0]*a+y[0]*b+z[0]*c, x[1]*a+y[1]*b+z[1]*c, x[2]*a+y[2]*b+z[2]*c
]
const transform = (m,p) => add(linear(m,p),m[3])
function matrix(parent,pose,pivot,copy) {
  const [a,b,c] = add(pose.rotation,copy.rotation).map(x=>x*Math.PI/180)
  const [cx,cy,cz] = [Math.cos(a),Math.cos(b),Math.cos(c)]
  const [sx,sy,sz] = [Math.sin(a),Math.sin(b),Math.sin(c)]
  const basis = [
    [cy*cz,cy*sz,-sy],
    [sx*sy*cz-cx*sz,sx*sy*sz+cx*cz,sx*cy],
    [cx*sy*cz+sx*sz,cx*sy*sz-sx*cz,cx*cy]
  ].map((v,i)=>mul(v,pose.scale[i]*copy.scale[i]))
  const local = add(add(pose.position,copy.position),sub(pivot,linear(basis,pivot)))
  return [...basis.map(v=>linear(parent,v)),transform(parent,local)]
}

const baseCopy = {position:ZERO,rotation:ZERO,scale:ONE}
function copies(n,rng) {
  check([n.repeat,n.scatter,n.instances].filter(v=>v!==undefined).length<=1,'Choose one copy mode')
  if (n.instances!==undefined) return list(n.instances,'instances').map(o=>{
    record(o,'instance',['position','rotation','scale','material'])
    return {position:vec(o.position ?? ZERO,'position'),rotation:vec(o.rotation ?? ZERO,'rotation'),
      scale:scale3(o.scale ?? ONE),material:o.material}
  })
  if (n.repeat!==undefined) {
    const r = record(n.repeat,'repeat',['count','step','turn'])
    const step = vec(r.step,'step'), turn = vec(r.turn ?? ZERO,'turn')
    return range(integer(r.count,'repeat count',1,65535),i=>
      ({position:mul(step,i),rotation:mul(turn,i),scale:ONE}))
  }
  if (n.scatter!==undefined) {
    const s = record(n.scatter,'scatter',['count','size','yaw','scale','materials'])
    const size = vec(s.size,'scatter size',3,0), yaw = vec(s.yaw ?? [0,0],'yaw',2)
    const scale = vec(s.scale ?? [1,1],'scatter scale',2,1e-6)
    check(yaw[0]<=yaw[1] && scale[0]<=scale[1],'Reversed scatter range')
    const palette = s.materials===undefined ? [] : list(s.materials,'scatter materials')
    const sample = ([a,b])=>a+(b-a)*rng()
    return range(integer(s.count,'scatter count',1,65535),()=>({
      position:size.map(x=>(rng()-.5)*x),rotation:[0,sample(yaw),0],scale:mul(ONE,sample(scale)),
      material:palette[Math.floor(rng()*palette.length)]
    }))
  }
  return [baseCopy]
}

function clockFor(duration,period,rate) {
  const seconds = period ?? duration
  const fps = rate ?? Math.min(8,Math.max(1,Math.floor((period ? 600 : 599)/seconds)))
  const frames = period ? seconds*fps : Math.ceil(seconds*fps)+1
  check(Number.isInteger(frames) && frames>=2 && frames<=600,
    'Animation needs 2–600 frames. Lower fps or choose a shorter loopSeconds with integral frame count')
  return {fps,frames,seconds}
}
function keyTrack(n,seconds,poseNames) {
  check(n.curve===undefined || ['linear','smooth'].includes(n.curve),'Unknown curve')
  const entry = (k,prev) => {
    if (k.weights!==undefined) record(k.weights,'weights',poseNames)
    return {time:k.time,position:vec(k.position ?? prev.position,'position'),
      rotation:vec(k.rotation ?? prev.rotation,'rotation'),scale:scale3(k.scale ?? prev.scale),
      weights:poseNames.map((name,i)=>number(k.weights?.[name] ?? prev.weights[i],'weight '+name,0,1))}
  }
  const start = entry(n,{...baseCopy,weights:poseNames.map(()=>0)})
  start.time = 0
  if (n.keyframes===undefined) return ()=>start
  const keys = [start]
  for (const [i,k] of list(n.keyframes,'keyframes',1,4096).entries()) {
    record(k,'key',['time','position','rotation','scale','weights'])
    number(k.time,'time',0,seconds)
    check(i===0 || k.time>keys.at(-1).time,'Key times must strictly increase')
    const next = entry(k,keys.at(-1))
    if (!k.time) keys[0] = next
    else keys.push(next)
  }
  let cursor = 0
  return time=>{
    while (cursor+1<keys.length && time>=keys[cursor+1].time) cursor++
    const a=keys[cursor],b=keys[cursor+1]
    if (!b) return a
    const t = (time-a.time)/(b.time-a.time), u = n.curve==='smooth' ? t*t*(3-2*t) : t
    const lerp = (x,y)=>x.map((v,i)=>v+(y[i]-v)*u)
    return {position:lerp(a.position,b.position),rotation:lerp(a.rotation,b.rotation),
      scale:lerp(a.scale,b.scale),weights:lerp(a.weights,b.weights)}
  }
}

function budget(vertices,indices) {
  check(vertices<=MAX_POINTS && indices<=MAX_INDICES,
    'Mesh exceeds native budget of 65535 vertices or 300000 indices. Split the shape')
}
function quad(tile,a,b,c,d) {
  tile.indices.push(a,b,c,a,c,d)
}
function box(tile,n) {
  const size = vec(n.size,'size',3,1e-6)
  const bevel = number(n.bevel ?? 0,'bevel',0)
  const segments = integer(n.segments ?? 2,'segments',1,8)
  if (!bevel) return tile.box(ZERO,size)
  const inner = size.map(x=>x/2-bevel)
  check(Math.min(...inner)>0,'bevel must be smaller than every half-extent')
  // Project the edge bands of a subdivided box onto a radius around the
  // inner box. Faces, round edges and spherical corners meet tangentially.
  const width = 2*segments+2
  for (let axis=0;axis<3;axis++) for (const side of [-1,1]) {
    const u=(axis+1)%3,v=(axis+2)%3
    const coord = (i,a)=>i<=segments ? -inner[a]-bevel*(1-i/segments) : inner[a]+bevel*((i-segments-1)/segments)
    for (let j=0;j<width;j++) for (let i=0;i<width;i++) {
      const p = []
      p[axis]=side*size[axis]/2
      p[u]=coord(i,u)
      p[v]=coord(j,v)
      const core=p.map((x,k)=>Math.max(-inner[k],Math.min(x,inner[k])))
      const normal=unit(sub(p,core))
      const k=tile.point(add(core,mul(normal,bevel)),null,normal)
      if (i && j) {
        const a=k-width-1
        if (side>0) quad(tile,a,a+1,k,k-1)
        else quad(tile,a,k-1,k,a+1)
      }
    }
  }
}

function sphere(tile,n) {
  const radius=number(n.radius ?? 1,'radius',1e-6)
  const sides=integer(n.segments ?? 24,'segments',3,512)
  const rings=integer(n.rings ?? 12,'rings',2,512)
  budget(2+(rings-1)*sides,(rings-1)*sides*6)
  const top=tile.point(mul(Y,radius),null,Y)
  const bottom=tile.point(mul(Y,-radius),null,mul(Y,-1))
  for (let j=1;j<rings;j++) {
    const a=j*Math.PI/rings, first=tile.points.length
    for (let i=0;i<sides;i++) {
      const b=tau*i/sides
      const dir=[Math.sin(a)*Math.cos(b),Math.cos(a),Math.sin(a)*Math.sin(b)]
      const v=tile.point(mul(dir,radius),null,dir), w=first+(i+1)%sides
      if (j===1) tile.indices.push(top,w,v)
      else quad(tile,v-sides,w-sides,w,v)
      if (j===rings-1) tile.indices.push(v,w,bottom)
    }
  }
}

function lathe(tile,n) {
  const sides=integer(n.segments ?? 24,'segments',3,512)
  let profile
  if (n.type==='lathe') profile=list(n.profile,'profile',2,1024)
  else {
    const r=n.radius ?? 1, h=number(n.height ?? 1,'height',1e-6)/2
    profile=[[r,-h],[n.topRadius ?? r,h]]
  }
  budget(2*sides*(profile.length-1)+(n.caps===false ? 0 : 2*sides),6*sides*profile.length)
  const dirs=range(sides,i=>[Math.cos(i*tau/sides),0,Math.sin(i*tau/sides)])
  const point = ([r,y],d)=>[d[0]*r,y,d[2]*r]
  for (const p of profile) {
    vec(p,'[radius,y]',2)
    check(p[0]>0,'radius must be positive')
  }
  for (let j=1;j<profile.length;j++) {
    const a=profile[j-1],b=profile[j],h=b[1]-a[1],dr=b[0]-a[0]
    check(h>=0 && (h || dr),'Lathe profile must go bottom to top without duplicates')
    const start=tile.points.length
    for (const [i,d] of dirs.entries()) {
      const normal=unit([d[0]*h,-dr,d[2]*h])
      const v=tile.point(point(a,d),null,normal), w=start+2*((i+1)%sides)
      tile.point(point(b,d),null,normal)
      quad(tile,v,v+1,w+1,w)
    }
  }
  if (n.caps!==false) for (const side of [-1,1]) {
    const p=side<0 ? profile[0] : profile.at(-1), first=tile.points.length
    for (const [i,d] of dirs.entries()) {
      const v=tile.point(point(p,d),null,mul(Y,side))
      if (i>=2) tile.indices.push(first,side>0?v:v-1,side>0?v-1:v)
    }
  }
}

// Ear clipping supports concave, simple sections. Normalize winding before
// building side walls, so an authored clockwise outline works too.
const turn = (a,b,c)=>(b[0]-a[0])*(c[1]-a[1])-(b[1]-a[1])*(c[0]-a[0])
function polygon(points) {
  const p = list(points,'profile',3,512).map(v=>vec(v,'profile point',2))
  const count=p.length, next=i=>p[(i+1)%count]
  let area=0
  for (let i=0;i<count;i++) {
    const a=p[i],b=next(i)
    area+=turn([0,0],a,b)
    check(Math.abs(turn(a,b,next(i+1)))>1e-12,'Profile has a repeated point or collinear turn')
    for (let j=i+2;j<count;j++) {
      if (i===0 && j===count-1) continue
      const c=p[j],d=next(j)
      const overlap = [0,1].every(k=>Math.max(a[k],b[k])>=Math.min(c[k],d[k]) &&
        Math.min(a[k],b[k])<=Math.max(c[k],d[k]))
      check(!overlap || turn(a,b,c)*turn(a,b,d)>0 || turn(c,d,a)*turn(c,d,b)>0,
        'Self-intersecting profile')
    }
  }
  if (area<0) p.reverse()
  const left=range(count,i=>i), tris=[]
  while (left.length>3) {
    const ear=left.findIndex((b,i)=>{
      const a=left.at(i-1),c=left[(i+1)%left.length]
      if (turn(p[a],p[b],p[c])<=0) return false
      if (left.some(j=>j!==a && j!==b && j!==c && turn(p[a],p[b],p[j])>=0 &&
        turn(p[b],p[c],p[j])>=0 && turn(p[c],p[a],p[j])>=0)) return false
      tris.push([a,b,c])
      return true
    })
    check(ear>=0,'Cannot triangulate profile')
    left.splice(ear,1)
  }
  return {p,tris:[...tris,left]}
}

function sweep(tile,n) {
  let path,section
  if (n.type==='extrude') {
    const half=number(n.depth,'depth',1e-6)/2
    path=[[0,0,-half],[0,0,half]]
  } else path=list(n.path,'path',2,32767).map(v=>vec(v,'path point'))
  const tube=n.type==='tube'
  if (tube) {
    const sides=integer(n.segments ?? 12,'segments',3,512)
    const radius=number(n.radius,'radius',1e-6)
    section = {p:range(sides,i=>[radius*Math.cos(tau*i/sides),radius*Math.sin(tau*i/sides)]),
      tris:range(sides-2,i=>[0,i+1,i+2])}
  } else section=polygon(n.profile)
  const {p,tris}=section
  const count=p.length,stride=tube ? count : 2*count
  budget(path.length*stride+(n.caps===false ? 0 : 2*count),6*count*path.length)
  const edges=range(path.length-1,i=>unit(sub(path[i+1],path[i])))
  let up=unit(vec(n.up ?? Y,'up')), prev
  for (const [i,centre] of path.entries()) {
    const tangent=!i ? edges[0] : !edges[i] ? edges[i-1] : unit(add(edges[i-1],edges[i]))
    // Transport the section by the shortest rotation between tangents. A
    // fixed world up at every point would twist the pipe at vertical bends.
    if (prev) up=sub(up,mul(add(prev,tangent),dot(up,tangent)/(1+dot(prev,tangent))))
    else if (Math.abs(dot(up,tangent))>.999999) up=Math.abs(tangent[0])<.8 ? X : Z
    const right=unit(cross(up,tangent))
    up=unit(cross(tangent,right))
    prev=tangent
    const dir=([x,y])=>add(mul(right,x),mul(up,y))
    const ring=p.map(q=>add(centre,dir(q)))
    const start=tile.points.length
    for (let j=0;j<count;j++) {
      const k=(j+1)%count
      let a,b
      if (tube) {
        a=tile.point(ring[j],null,unit(dir(p[j])))
        b=start+k
      } else {
        const normal=unit(dir([p[k][1]-p[j][1],p[j][0]-p[k][0]]))
        a=tile.point(ring[j],null,normal)
        b=tile.point(ring[k],null,normal)
      }
      if (i) quad(tile,a-stride,b-stride,b,a)
    }
  }
  if (n.caps!==false) for (const end of [false,true]) {
    const first=tile.points.length, off=end ? stride*(path.length-1) : 0
    const normal=end ? edges.at(-1) : mul(edges[0],-1)
    for (let j=0;j<count;j++) tile.point(tile.points[off+(tube?j:j*2)].p,null,normal)
    for (const [a,b,c] of tris) tile.indices.push(first+a,first+(end?b:c),first+(end?c:b))
  }
}

function meshNormals(vertices,indices) {
  const normals=vertices.map(()=>[0,0,0])
  for (let i=0;i<indices.length;i+=3) {
    const a=indices[i],b=indices[i+1],c=indices[i+2]
    const face=cross(sub(vertices[b],vertices[a]),sub(vertices[c],vertices[a]))
    check(dot(face,face)>1e-24,'Collapsed mesh triangle '+(i/3))
    for (const k of [a,b,c]) normals[k]=add(normals[k],face)
  }
  return normals
}
// Joint pivots are in bind space. Composition is parent's delta times
// T(pivot) * TRS * T(-pivot), so a rest joint is identity at every depth.
function skinTrack(n,seconds){
  record(n.skin,'skin',['joints','weights'])
  const joints=list(n.skin.joints,'joints',1,128).map((joint,i)=>{
    record(joint,'joint',['parent','pivot','keyframes','curve','position','rotation','scale'])
    const parent=integer(joint.parent??-1,'parent',-1,i-1)
    const pivot=vec(joint.pivot??ZERO,'pivot')
    return {parent,pivot,track:keyTrack(joint,seconds,[])}
  })
  return time=>{
    const bones=[]
    for(const {parent,pivot,track} of joints)
      bones.push(matrix(parent<0?identity:bones[parent],track(time),pivot,baseCopy))
    return bones
  }
}
function mesh(tile,n) {
  const vertices=list(n.vertices,'vertices',3).map(v=>vec(v,'vertex')), count=vertices.length
  const indices=list(n.indices,'indices',3,MAX_INDICES)
  check(indices.length%3===0,'Expected triangle indices')
  for (const i of indices) integer(i,'vertex index',0,count-1)
  const rows=(rows,label)=>list(rows,label,count,count).map(v=>vec(v,label))
  const colors=n.colors===undefined ? null : list(n.colors,'colors',count,count).map(rgb)
  const computed=meshNormals(vertices,indices)
  const normals=(n.normals===undefined ? computed : rows(n.normals,'normal')).map(unit)
  vertices.forEach((p,i)=>tile.point(p,colors?.[i],normals[i]))
  tile.indices=indices
  if(n.skin){
    check(n.normals===undefined,'Omit explicit normals when using skin')
    tile.weights=list(n.skin.weights,'skin weights',count,count).map(row=>{
      const weights=list(row,'influences',1,4).map(pair=>{
        list(pair,'influence',2,2)
        return [integer(pair[0],'joint',0,n.skin.joints.length-1),number(pair[1],'weight',0,1)]
      })
      check(Math.abs(weights.reduce((sum,w)=>sum+w[1],0)-1)<.00001,'Joint weights must add to one')
      return weights
    })
  }
  if (n.poses!==undefined) {
    check(n.normals===undefined,'Omit explicit normals when using poses')
    const poses=Object.values(record(n.poses,'poses'))
    check(poses.length>=1 && poses.length<=32,'Expected 1–32 poses')
    const deltas=poses.map(p=>rows(p,'pose').map((v,i)=>sub(v,vertices[i])))
    tile.morph=weights=>{
      const result=vertices.map((base,i)=>deltas.reduce((p,d,j)=>add(p,mul(d[i],weights[j])),base))
      return {vertices:result,normals:meshNormals(result,indices).map(unit)}
    }
  }
}

function obj(tile,n) {
  check(typeof n.text==='string' && Buffer.byteLength(n.text)<=8388608,'Expected OBJ text up to 8 MiB')
  const positions=[],normals=[],shared=new Map()
  function index(raw,count) {
    check(/^-?[1-9][0-9]*$/.test(raw),'Invalid OBJ index')
    const k=Number(raw)
    return integer(k>0?k-1:count+k,'OBJ index',0,count-1)
  }
  for (const line of n.text.split(/\r?\n/)) {
    const [op,...args]=line.split('#',1)[0].trim().split(/\s+/)
    if (['','vt','g','o','s','mtllib','usemtl'].includes(op)) continue
    if (op==='v' || op==='vn') {
      const value=vec(args.map(Number),'OBJ '+op)
      if (op==='v') positions.push(value)
      else normals.push(unit(value))
      check(positions.length<=MAX_POINTS && normals.length<=MAX_POINTS,'OBJ source too large')
      continue
    }
    check(op==='f','Unsupported OBJ directive '+op)
    const refs=list(args,'OBJ face',3,4).map(ref=>{
      const parts=list(ref.split('/'),'OBJ reference',1,3)
      return [index(parts[0],positions.length),parts[2] ? index(parts[2],normals.length) : null]
    })
    const [a,b,c,d]=refs.map(([i])=>positions[i])
    const face=unit(cross(sub(b,a),sub(c,a)))
    if (d) check(dot(cross(sub(c,a),sub(d,a)),face)>0,'Invalid OBJ quad')
    const ids=refs.map(([i,j])=>{
      if (j===null) return tile.point(positions[i],null,face)
      const key=i+'/'+j
      if (!shared.has(key)) shared.set(key,tile.point(positions[i],null,normals[j]))
      return shared.get(key)
    })
    if (d) quad(tile,...ids)
    else tile.indices.push(...ids)
    budget(tile.points.length,tile.indices.length)
  }
  check(tile.indices.length,'OBJ has no faces')
}

// Split panes into local chunks so a tall facade cannot overflow an index
// buffer. Rail geometry is proportional to rows + columns, not pane count.
function facade(n,material,resolve,rng,emit) {
  const [w,h]=vec(n.size,'facade size',2,1e-6)
  const cols=integer(n.columns,'columns',1,4096),rows=integer(n.rows,'rows',1,4096)
  const [gx,gy]=vec(n.gap ?? [0,0],'gap',2,0)
  const dx=w/cols,dy=h/rows
  check(gx<dx && gy<dy,'gap must be smaller than a cell')
  const palette=n.lit===undefined ? [] : (Array.isArray(n.lit) ? list(n.lit,'lit',1,32) : [n.lit]).map(resolve)
  const chance=number(n.litChance ?? .35,'litChance',0,1)
  const panes=new Map()
  const flush=()=>{
    for (const [finish,tile] of panes) emit(tile,finish)
    panes.clear()
  }
  for (let r=0;r<rows;r++) for (let c=0;c<cols;c++) {
    const m=palette.length && rng()<chance ? palette[Math.floor(rng()*palette.length)] : material
    if (!panes.has(m)) panes.set(m,new Tile())
    const x=c*dx-w/2+gx/2, y=r*dy-h/2+gy/2, u=x+dx-gx, v=y+dy-gy
    panes.get(m).quad([x,y,0],[u,y,0],[u,v,0],[x,v,0],null,Z)
    if ((r*cols+c)%1024===1023) flush()
  }
  flush()
  if (n.frame!==undefined) {
    const m=resolve(n.frame)
    const width=number(n.frameWidth ?? .05,'frameWidth',1e-6,Math.min(dx,dy))
    const depth=number(n.frameDepth ?? .08,'frameDepth',1e-6)
    let tile=new Tile()
    for (let i=0;i<=cols+rows+1;i++) {
      if (i<=cols) tile.box([i*dx-w/2,0,depth/2],[width,h+width,depth])
      else tile.box([0,(i-cols-1)*dy-h/2,depth*.45],[w,width,depth*.9])
      if (tile.points.length>=12000) {
        emit(tile,m)
        tile=new Tile()
      }
    }
    if (tile.points.length) emit(tile,m)
  }
}

const shapeFields={
  group:[], box:['size','bevel','segments'], sphere:['radius','segments','rings'],
  cylinder:['radius','height','topRadius','segments','caps'], lathe:['profile','segments','caps'],
  extrude:['profile','depth','caps'], tube:['path','radius','segments','up','caps'],
  sweep:['path','profile','up','caps'],
  facade:['size','columns','rows','gap','lit','litChance','frame','frameWidth','frameDepth'],
  mesh:['vertices','indices','colors','normals','poses','weights','skin'], obj:['text']
}
const commonFields=['type','id','position','rotation','pivot','scale','material','children',
  'repeat','instances','scatter','curve','keyframes','fps','loopSeconds']
const generators={box,sphere,cylinder:lathe,lathe,extrude:sweep,tube:sweep,sweep,mesh,obj}
function sampleBranch(n,copy,parent,duration) {
  if (n.fps!==undefined) integer(n.fps,'fps',1,120)
  if (n.loopSeconds!==undefined) number(n.loopSeconds,'loopSeconds',.01,600)
  const period=n.loopSeconds ?? parent.period
  const rate=n.fps ?? parent.rate
  let clock=parent.clock
  if (clock) check((rate===undefined || clock.fps===rate) && period===parent.period,
    'Cannot change fps or loopSeconds inside a moving branch')
  else if (n.keyframes!==undefined||n.skin) clock=clockFor(duration,period,rate)
  const track=keyTrack(n,clock?.seconds ?? duration,Object.keys(n.poses ?? {}))
  const pivot=vec(n.pivot ?? ZERO,'pivot')
  const samples=range(clock?.frames ?? 1,i=>{
    const pose=track(clock ? Math.min(clock.seconds,i/clock.fps) : 0)
    const world=matrix((parent.samples[i] ?? parent.samples[0]).world,pose,pivot,copy)
    const [x,y,z]=world
    return {world,weights:pose.weights,normal:[cross(y,z),cross(z,x),cross(x,y)]}
  })
  // A skin may be repeated under unrelated parent clocks. Never share
  // track cursors between those instances or restarts.
  if(n.skin){
    const deform=skinTrack(n,clock.seconds)
    samples.forEach((s,i)=>s.bones=deform(Math.min(clock.seconds,i/clock.fps)))
  }
  return {samples,clock,period,rate}
}

// Store compact sampled positions and normals until the enclosing clip's
// bounds are known. Each packet can be moved between spatial batches without
// evaluating its animation a second time.
function samplePacket(tile,material,samples) {
  const points=tile.points.length
  const data=new Float32Array(samples.length*points*6)
  const low=[Infinity,Infinity,Infinity], high=low.map(v=>-v)
  let at=0
  for (const {world,normal,weights,bones} of samples) {
    let pose=tile.morph?.(weights)
    if(bones){
      // Shape keys precede skin deformation. Rebuild normals after blending.
      const vertices=tile.points.map((v,i)=>{
        const p=pose?.vertices[i]??v.p
        return tile.weights[i].reduce((sum,[joint,w])=>add(sum,mul(transform(bones[joint],p),w)),ZERO)
      })
      pose={vertices,normals:meshNormals(vertices,tile.indices).map(unit)}
    }
    for (let i=0;i<points;i++) {
      const v=tile.points[i]
      const p=transform(world,pose ? pose.vertices[i] : v.p)
      const dir=unit(linear(normal,pose ? pose.normals[i] : v.n))
      for (let k=0;k<3;k++) {
        const x=Math.fround(p[k])
        check(Number.isFinite(x),'Non-finite world coordinate')
        low[k]=Math.min(low[k],x)
        high[k]=Math.max(high[k],x)
        data[at+k]=x
        data[at+3+k]=dir[k]
      }
      at+=6
    }
  }
  return {tile,material,data,low,high,center:mul(add(low,high),.5)}
}

function partition(items,span,out) {
  let vertices=0,indices=0
  const low=[Infinity,Infinity,Infinity],high=low.map(v=>-v)
  for (const item of items) {
    vertices+=item.tile.points.length
    indices+=item.tile.indices.length
    for (let a=0;a<3;a++) {
      low[a]=Math.min(low[a],item.center[a])
      high[a]=Math.max(high[a],item.center[a])
    }
  }
  const spread=sub(high,low), width=Math.max(...spread)
  if (vertices<=MAX_POINTS && indices<=MAX_INDICES && width<=span) {
    out.push({items,vertices,indices})
    return
  }
  check(items.length>1,'Mesh cannot fit native clip')
  const axis=spread.indexOf(width)
  const sorted=[...items].sort((a,b)=>a.center[axis]-b.center[axis])
  const mid=sorted.length>>1
  partition(sorted.slice(0,mid),span,out)
  partition(sorted.slice(mid),span,out)
}

function encode(batch,clock,id,files) {
  const {items,vertices,indices}=batch
  const low=[Infinity,Infinity,Infinity], high=low.map(v=>-v)
  for (const item of items) for (let k=0;k<3;k++) {
    low[k]=Math.min(low[k],item.low[k])
    high[k]=Math.max(high[k],item.high[k])
  }
  const center=mul(add(low,high),.5)
  vec(center,id+' centre',3,-1000,1000)
  const scale=Math.max(.001,Math.max(...sub(high,low))*4096/32766)
  number(scale,id+' scale',.001,1000)
  const tile=new Tile(id,center,scale)
  for (const item of items) {
    const base=tile.points.length
    for (const i of item.tile.indices) tile.indices.push(base+i)
    item.tile.points.forEach((v,i)=>{
      const k=i*6,d=item.data
      tile.point([d[k],d[k+1],d[k+2]],v.c ?? item.material.color,[d[k+3],d[k+4],d[k+5]])
    })
  }
  // Tile owns the canonical static header, index, RGB and first pose layout.
  // Append frame-major poses, preserving the two reserved int16 words.
  const first=tile.encode()
  const frames=clock?.frames ?? 1
  const bytes=frames===1 ? first : Buffer.alloc(first.length+16*vertices*(frames-1))
  if (frames>1) {
    first.copy(bytes)
    bytes.writeUInt32LE(frames,8)
    bytes.writeUInt32LE(clock.fps,12)
  }
  let at=16+indices*4+vertices*4
  for (let f=0;f<frames;f++) for (const {tile:t,data,material} of items) {
    let k=6*f*t.points.length
    for (let i=0;i<t.points.length;i++,at+=16,k+=6) {
      bytes.writeInt16LE(material.surface,at+6)
      if (f>0) for (let a=0;a<3;a++) {
        bytes.writeInt16LE(Math.round((data[k+a]-center[a])*8192/scale),at+2*a)
        bytes.writeInt16LE(Math.round(data[k+3+a]*32766),at+8+2*a)
      }
    }
  }
  const hash=digest(bytes)
  files.set(hash+'.vclip',bytes)
  return {id,mesh:{vertexClip:{digest:hash,phase:0}},position:center,scale:[scale,scale,scale],
    rotation:[0,0,0],color:[1,1,1],...items[0].material.props}
}

export function buildGeometry({nodes,materials={},duration,seed=0,fps,maxObjects=128}) {
  number(duration,'duration',.01,600)
  integer(seed,'seed',-2147483648,2147483647)
  integer(maxObjects,'maxObjects',1,128)
  if (fps!==undefined) integer(fps,'fps',1,120)
  const palette=new Map()
  for (const [name,m] of Object.entries(record(materials,'materials'))) {
    check(name.length && !name.startsWith('#'),'Invalid material name '+name)
    try { palette.set(name,finish(m)) }
    catch (e) { throw RangeError('Material '+name+': '+e.message) }
  }
  const resolve=name=>{
    check(typeof name==='string','Expected a material name or #rrggbb')
    if (name.startsWith('#') && !palette.has(name)) palette.set(name,finish(name))
    check(palette.has(name),'Unknown material '+name)
    return palette.get(name)
  }
  const buckets=new Map(),cache=new WeakMap()
  let total=0,expanded=0
  function visit(n,parent,path,depth) {
    record(n,'node')
    check(depth<=32,'Hierarchy exceeds 32 levels')
    check(typeof n.type==='string' && Object.hasOwn(shapeFields,n.type),'Unknown geometry type '+n.type)
    record(n,n.type,[...commonFields,...shapeFields[n.type]])
    if (n.caps!==undefined) check(typeof n.caps==='boolean','caps must be boolean')
    if (n.type==='group' || n.children!==undefined) list(n.children,'children')
    const inherited=n.material===undefined ? parent.material : resolve(n.material)
    const all=copies(n,random(seed,path))
    for (const [i,copy] of all.entries()) {
      check(++expanded<=65535,'More than 65535 expanded nodes')
      const here=all.length>1 ? path+'['+i+']' : path
      const branch=sampleBranch(n,copy,parent,duration)
      branch.material=copy.material===undefined ? inherited : resolve(copy.material)
      const emit=(tile,material)=>{
        const v=tile.points.length,j=tile.indices.length
        budget(v,j)
        total+=j*4+v*(4+16*branch.samples.length)
        check(total+16<=MAX_BYTES,'64 MiB vertex clip budget exceeded. Reduce copies, tessellation, fps or loopSeconds')
        const key=JSON.stringify([material.props,branch.clock?.frames,branch.clock?.fps])
        if (!buckets.has(key)) buckets.set(key,{clock:branch.clock,items:[]})
        check(buckets.size<=maxObjects,'Too many material or animation batches for '+maxObjects+' objects')
        buckets.get(key).items.push(samplePacket(tile,material,branch.samples))
      }
      if (n.type==='facade') facade(n,branch.material,resolve,random(seed,here+'/panes'),emit)
      else if (n.type!=='group') {
        if (!cache.has(n)) {
          const tile=new Tile()
          generators[n.type](tile,n)
          cache.set(n,tile)
        }
        emit(cache.get(n),branch.material)
      }
      if (n.children) visitList(n.children,branch,here,depth+1)
    }
  }
  function visitList(children,parent,path,depth) {
    const used=new Set()
    for (const [i,n] of children.entries()) {
      const label=n?.id ?? i
      if (n?.id!==undefined) {
        check(typeof n.id==='string' && n.id.length>0 && n.id.length<=128 && !used.has(n.id),
          'Invalid or duplicate sibling id '+label)
        used.add(n.id)
      }
      const here=path+'/'+label
      try { visit(n,parent,here,depth) }
      catch (e) {
        if (e.message.startsWith('nodes/')) throw e
        throw RangeError(here+': '+e.message)
      }
    }
  }
  visitList(list(nodes,'nodes'),{samples:[{world:identity}],material:resolve('#ffffff'),rate:fps},'nodes',1)
  // Try local batches first. Relax spatial subdivision only when native
  // object slots would be exhausted. Material and clip limits stay fixed.
  let batches
  for (const span of [64,128,256,512,1024,Infinity]) {
    batches=[]
    for (const {items,clock} of buckets.values()) {
      const parts=[]
      partition(items,span,parts)
      for (const part of parts) batches.push({part,clock})
    }
    if (batches.length<=maxObjects) break
  }
  check(batches.length<=maxObjects,'Native object budget exceeded. Reduce geometry, distinct finishes or animation rates')
  check(total+16*batches.length<=MAX_BYTES,'64 MiB vertex clip budget exceeded')
  const files=new Map()
  const objects=batches.map(({part,clock},i)=>encode(part,clock,'geo-'+i,files))
  return {objects,files}
}
