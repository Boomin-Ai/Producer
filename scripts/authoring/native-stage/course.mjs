// The flume and the motion graph use the same vertical section. Distances
// are metres, s runs down the track towards negative Z. The graph loops
// every 20 seconds and requires no integration or previous frame at runtime.
const start = 22, valley = 955, lip = 1065, length = 20
const radius = 12.5, speed0 = 60, gravity = 9.81
const bull = -650, landing = 61.5
const toDegrees = 180/Math.PI

function section(s,k) {
  const down = Math.max(0,1-s/valley)
  const up = Math.max(0,s-valley)
  const y = 70 + 230*down*down + .5*k*up*up/(lip-valley)
  const slope = -460*down/valley + k*up/(lip-valley)
  // The rolling centre follows the surface normal, including the lip.
  const lift = radius/Math.hypot(1,slope)
  return {s,deck:y,slope,y:y+lift,z:720-s+slope*lift}
}

const first = section(start,0)
// A solid sphere stores 2/7 of its rolling kinetic energy in spin.
const speed = y=>Math.sqrt(speed0**2 + 2*gravity*(first.y-y)/1.4)
function flight(k) {
  const edge = section(lip,k)
  const v = speed(edge.y)
  const forward = v/Math.hypot(1,k)
  const rising = k*forward
  const duration = (edge.z-bull)/forward
  const impact = edge.y+rising*duration-.5*gravity*duration**2
  return {k,edge,v,forward,rising,duration,miss:impact-landing-radius}
}

// Solve for a tangent launch. A change to the deck height or ball radius
// moves the end of the ramp as well as the projectile's centre.
function aim() {
  let low=0,high=.5
  for(let i=0;i<40;i++) {
    const mid=(low+high)/2
    if(flight(mid).miss<0)low=mid
    else high=mid
  }
  return flight((low+high)/2)
}
const launch=aim()
const deck=s=>section(s,launch.k).deck
const point=(s,x,h=0)=>[x,deck(s)+h,720-s]
const lerp=(a,b,t)=>a+(b-a)*t

function bake() {
  const path=[]
  // The rotation range in the native graph is ±3600 degrees. Nine whole
  // initial revolutions leave room for the complete no-slip descent.
  const save=(time,y,z,distance,sy,sz,angle,shadow)=>{
    path.push({seconds:+time.toFixed(6),y,z,angle:3240-distance*toDegrees/radius,
      sy:sy+.17,sz,tilt:Math.atan(angle)*toDegrees,shadow})
  }
  let time=0,arc=0,prev=first
  function roll(s) {
    const p=section(s,launch.k)
    const ds=Math.hypot(p.y-prev.y,p.z-prev.z)
    time+=2*ds/(speed(p.y)+speed(prev.y))
    arc+=ds
    save(time,p.y,p.z,arc,p.deck,720-s,p.slope,Math.min(1,(lip-s)/10))
    prev=p
  }
  for(let i=0;i<=74;i++)roll(lerp(start,valley,i/74))
  for(let i=1;i<=14;i++)roll(lerp(valley,lip,i/14))

  const {edge,v,forward,rising,duration}=launch
  for(let i=1;i<=20;i++) {
    const t=duration*i/20
    const y=edge.y+rising*t-.5*gravity*t*t
    const z=edge.z-forward*t
    save(time+t,y,z,arc+v*t,landing,z,0,Math.max(0,(i-18)/2))
  }

  // Two damped contacts on the padded landing mat, with a short runout.
  // Keep a key at each collision to preserve the change in velocity.
  time+=duration
  arc+=v*duration
  const rebound=.21*(gravity*duration-rising)
  const runTime=1.58
  function settle(t,height) {
    const u=Math.min(runTime,t)
    const run=11*u*(1-.5*u/runTime)
    save(time+t,landing+radius+height,bull-run,arc+run,landing,bull-run,0,1)
  }
  let elapsed=0
  for(const bounce of [rebound,.24*rebound]) {
    const span=2*bounce/gravity
    for(let i=1;i<=7;i++) {
      const t=span*i/7
      settle(elapsed+t, t*(bounce-.5*gravity*t))
    }
    elapsed+=span
  }
  settle(runTime,0)
  settle(length-time,0)
  return path
}
const motion=bake()

// Use the same linear interpolant as the native graph for follow cameras.
export function ballAt(seconds) {
  const t=Math.max(0,seconds)%length
  const i=motion.findIndex(p=>p.seconds>t)
  const a=motion[i-1],b=motion[i]
  const u=(t-a.seconds)/(b.seconds-a.seconds)
  return [0,lerp(a.y,b.y,u),lerp(a.z,b.z,u)]
}

function animate() {
  const nodes=[],bindings=[]
  function signal(name,target,property,range) {
    const id='run-'+name
    const values=motion.map(p=>p[name])
    const [lo,hi]=[Math.min(...values),Math.max(...values)]
    const [from,to]=range??[lo,hi]
    const keys=motion.map(({seconds},i)=>({seconds,value:+((values[i]-lo)/(hi-lo)).toFixed(8)}))
    nodes.push({id,op:'keys',curve:'linear',keys})
    bindings.push({signal:id,target,property,from,to})
    return id
  }
  signal('y','course-ball','y')
  signal('z','course-ball','z')
  signal('angle','course-ball','rotateX')
  signal('sy','course-contact','y')
  signal('sz','course-contact','z')
  signal('tilt','course-contact','rotateX')
  const scale=signal('shadow','course-contact','scaleX',[.001,5])
  bindings.push({signal:scale,target:'course-contact',property:'scaleZ',from:.001,to:5})
  return {version:1,duration:length,looping:true,nodes,bindings}
}

// Reinforced concrete channel with a level running surface, banked shoulders,
// high-visibility kerbs and tubular guard rails. Colour values are sRGB bytes.
const concrete=[137,134,126], chalk=[245,244,226], steel=[116,131,138]
const iron=[55,66,74], carbon=[32,45,55], silver=[207,215,213]
const amber=[220,155,60], orange=[166,62,26], red=[227,37,24]
const shade=(c,f)=>c.map(x=>Math.min(255,x*f))

// A section runs from the inner lip of the running surface around the
// outside to the underside. Reversing the left half keeps its normals out.
const shoulder=[
  [11.8,0,[155,164,165]], [13.2,0,chalk], [13.75,0,concrete],
  [16.5,.37,[145,158,159]], [19,1.15,concrete], [21.2,2.16,iron],
  [21.55,2.36,amber], [22.85,3.18,[163,169,166]],
  [25.6,6.1,steel], [27.4,9.5,orange], [27.65,10.5,amber],
  [30.4,10.5,orange], [30.75,9.9,iron], [30.75,7.5,steel],
  [30.75,2,carbon], [28.5,-2.3,iron], [23.2,-4.2,iron]
]
const guard=[
  [28.15,13.7,silver],[28.37,14.12,chalk],[29.19,14.12,steel],
  [29.45,13.7,iron],[29.2,13.24,carbon],[28.4,13.24,steel],[28.15,13.7]
]

const arches=[151,446,727,914]
// Project the arch ring onto the curved deck along the scene sun direction.
function exposure(x,s){
  let light=1
  for(const gate of arches){
    const d=(gate-s)/.45
    if(d<0||d>76)continue
    const r=Math.hypot(x-.8*d,deck(s)+.66*d-deck(gate)-7)
    light*=1-.52*Math.max(0,Math.min(1,(4.4-Math.abs(r-30))/2.2))
  }
  return light
}

function paving(m,from,to,detailed) {
  const cols=detailed?29:18,rows=detailed?478:250
  for(let i=0;i<=rows;i++){
    const s=lerp(from,to,i/rows),slope=section(s,launch.k).slope
    for(let j=0;j<=cols;j++){
      const x=lerp(-11.8,11.8,j/cols)
      const grit=Math.sin((i+1)*42.09+j*151.91)*4812.74
      const wear=.92+.16*(grit-Math.floor(grit))+.055*Math.sin(s*.23+x*2)
      const rut=Math.exp(-((Math.abs(x)-5.3)**2)/1.6)
      const occlusion=.97-.28*(x/12)**6-.12*rut-.21*Math.max(0,-x/12)
      const color=shade(concrete,exposure(x,s)*wear*occlusion)
      const k=m.point(point(s,x),color,[0,1,slope])
      if(i*j)m.indices.push(k-cols-2,k-cols-1,k,k-cols-2,k,k-1)
    }
  }
}

function channel(m) {
  const stations=Array.from({length:97},(_,i)=>valley*i/96)
  for(let i=1;i<=16;i++)stations.push(lerp(valley,lip,i/16))
  for(let i=0;i<stations.length-1;i++) {
    const a=stations[i],b=stations[i+1]
    const cast=.975+.025*Math.cos(i*1.81)
    const strip=(x,h,u,v,c)=>m.quad(point(a,x,h),point(a,u,v),point(b,u,v),point(b,x,h),c)

    strip(23.2,-4.2,-23.2,-4.2,carbon)
    for(const side of [-1,1]) {
      for(const profile of [shoulder,guard]) {
        for(let j=1;j<profile.length;j++) {
          const [x,h,paint]=profile[j-1],[u,v]=profile[j]
          const c=shade(paint,cast*(side<0?.64:.85)*(.79+.16*Math.sin(j*1.6)+.05*Math.sin(17*i+j)))
          if(side>0)strip(x,h,u,v,c)
          else strip(-u,v,-x,h,c)
        }
      }
      if(i%2===0 || i>=96) {
        m.box(point(a,side*28.82,12.05),[.81,3.8,.94],steel)
        m.box(point(a,side*28.82,10.72),[1.7,.58,1.62],iron)
      }
      if(i%4===0) {
        // Recessed expansion ribs follow the outside wall down to the frame.
        m.box(point(a,side*30.82,5.12),[1.02,8.8,1.08],silver)
        m.box(point(a,side*30.82,8.58),[1.08,1.25,1.18],orange)
      }
    }

    // Flush expansion joints and a staggered approach marking on each slab.
    if(i%3===0) {
      m.quad(point(a,-11.8,.06),point(a,11.8,.06),point(a+.19,11.8,.06),point(a+.19,-11.8,.06),steel)
    }
    if(i%4===3 || i>=96) {
      const x=10.75
      for(const side of [-1,1]) {
        const left=side*x-.31,right=side*x+.31
        m.quad(point(a,left,.07),point(a,right,.07),point(a+3.7,right,.07),point(a+3.7,left,.07),chalk)
      }
    }
  }

  // The running deck is solid at both ends. Split the left and right
  // extensions into lower panels and upper wedges to avoid concave faces.
  for(const s of [0,lip]) {
    const face=(...p)=>m.quad(...(s===0?p:p.reverse()),steel)
    face(point(s,-23.2,-4.2),point(s,23.2,-4.2),point(s,23.2,0),point(s,-23.2,0))
    for(const side of [-1,1]) {
      const rim=shoulder.map(([x,h])=>point(s,side*x,h))
      rim.push(point(s,side*23.2,0))
      const pivot=point(s,side*27.9,0)
      for(let j=2;j<rim.length-1;j++) {
        const pair=[rim[j],rim[j+1]]
        if((side>0)===(s===0))pair.reverse()
        m.tri(pivot,...pair,j===9||j===10?orange:steel)
      }
    }
  }

  // Broad downhill chevrons repeat in pairs, tightening towards the lip.
  for(const s of [54,224,407,589,770,900,979,1011,1042]) {
    for(const offset of [0]) {
      const f=s+offset,ink=s>950?amber:steel
      for(const x of [-8,8]) {
        const points=[point(f,x,.12),point(f+3,x,.12),point(f+7.3,0,.12),point(f+4.3,0,.12)]
        m.quad(...(x>0?points:points.reverse()),ink)
      }
    }
  }
}

// Box girders between two endpoints with a chosen width perpendicular
// to their span. These are actual braces, visible underneath the course.
function beam(m,a,b,w,d,c) {
  const [x,y,z]=b.map((v,i)=>v-a[i])
  const len=Math.hypot(x,y,z)
  const horiz=Math.hypot(x,z)
  const u=[z/horiz,0,-x/horiz]
  const v=[-x*y/(len*horiz),horiz/len,-z*y/(len*horiz)]
  const p=(e,k,l)=>e.map((q,i)=>q+.5*(w*k*u[i]+d*l*v[i]))
  const corners=[[1,1],[-1,1],[-1,-1],[1,-1]]
  for(let i=0;i<4;i++) {
    const j=(i+1)%4
    m.quad(p(a,...corners[i]),p(a,...corners[j]),p(b,...corners[j]),p(b,...corners[i]),c)
  }
}

function structure(m) {
  // Paired piers with battered feet, cross-bracing and an orange bearing.
  for(let s=12;s<=lip;s+=68) {
    const y=deck(s)-4.1,z=720-s
    m.box([0,y-1.3,z],[51,4.4,6],iron)
    m.box([0,y-3.54,z],[45,1.14,6.45],steel)
    for(const side of [-1,1]) {
      const x=side*16.4
      m.box([x,(32+y-6)/2,z],[5.2,y-38,5.8],concrete)
      m.box([x,y-7.1,z],[6.4,6,7.3],steel)
      m.box([x,y-5.2,z],[7.8,1.75,8],orange)
      m.box([x,35,z],[10,6,11],iron)
      beam(m,[x,Math.max(34,y-26),z],[side*27,y+3,z],3.24,3.48,steel)
      if(y>65)beam(m,[x,y-11,z],[-x,Math.max(38,y-49),z],2.94,2.8,iron)
    }
    for(let level=y-54;level>43;level-=46)
      m.box([0,level,z],[35,3.3,5.3],iron)
  }

  for(const s of arches) {
    const base=deck(s)+7
    const l=(i,r,d)=>{
      const a=i*Math.PI/28
      return [r*Math.cos(a),base+r*Math.sin(a),720-s+d]
    }
    for(let i=0;i<28;i++) {
      const j=i+1,paint=i%7===3?steel:iron
      m.quad(l(i,28,1.86),l(i,32,1.86),l(j,32,1.86),l(j,28,1.86),paint)
      m.quad(l(i,32,-1.86),l(i,28,-1.86),l(j,28,-1.86),l(j,32,-1.86),steel)
      m.quad(l(i,28,-1.86),l(i,28,1.86),l(j,28,1.86),l(j,28,-1.86),carbon)
      m.quad(l(i,32,1.86),l(i,32,-1.86),l(j,32,-1.86),l(j,32,1.86),silver)
      m.quad(l(i,28.25,1.97),l(i,28.81,1.97),l(j,28.81,1.97),l(j,28.25,1.97),chalk)
    }
    for(const side of [-1,1]) {
      m.box(point(s,side*30,6),[5.2,14,6.5],iron)
      m.box(point(s,side*30,12),[5.6,2.28,6.9],amber)
    }
  }
}

// Floating pontoon. The top is one connected surface with annular colour
// bands, so the white and vermilion rings never fight the depth buffer.
function target(m) {
  const n=80
  const radial=(i,r,y=landing)=>[r*Math.cos(i*2*Math.PI/n),y,bull+r*Math.sin(i*2*Math.PI/n)]
  const profile=[
    [12,landing,chalk],[19,landing,red],[26,landing,chalk],[33,landing,red],
    [40,landing,chalk],[42,landing,iron],[44,landing,silver],[45,landing,steel],
    [45.8,60.73,carbon],[45.8,59.5,amber],[46.3,59.34,orange],
    [46.3,58.08,iron],[45.5,57.62,carbon],[45.5,53.2]
  ]
  for(let i=0;i<n;i++) {
    const j=i+1
    m.tri([0,landing,bull],radial(j,12),radial(i,12),red)
    for(let b=1;b<profile.length;b++) {
      const [r,y,paint]=profile[b-1],[end,h]=profile[b]
      m.quad(radial(i,r,y),radial(j,r,y),radial(j,end,h),radial(i,end,h),paint)
    }
    if(i%2===0) {
      m.quad(radial(i,42.2,61.62),radial(i+.56,42.2,61.62),
        radial(i+.56,43.8,61.62),radial(i,43.8,61.62),i%10===0?amber:chalk)
    }
  }
  for(const i of [6,14,26,34,46,54,66,74]) {
    m.box(radial(i,44,61.84),[2,1.22,2],iron)
    m.box(radial(i,44,63.9),[1.32,3.68,1.32],orange)
    m.box(radial(i,44,65.75),[1.38,.96,1.38],chalk)
  }
}

function contact(m) {
  const at=(i,r)=>[r*Math.cos(i*Math.PI/16),0,.82*r*Math.sin(i*Math.PI/16)]
  for(let i=0;i<32;i++) {
    m.tri([0,0,0],at(i+1,4.1),at(i,4.1),carbon)
    for(const [r,t,c] of [[4.1,5.84,iron],[5.84,7.2,[89,97,99]],[7.2,8.4,[140,146,148]]])
      m.quad(at(i,r),at(i+1,r),at(i+1,t),at(i,t),c)
  }
}

export function course(add,{detailed=false}={}) {
  for(let i=0;i<2;i++)paving(add('paving-'+i,[0,170,187.5],140),lip*i/2,lip*(i+1)/2,detailed)
  channel(add('course-bed',[0,170,187.5],140))
  structure(add('course-frame',[0,170,187.5],140))
  target(add('course-target',[0,60,bull],13))
  contact(add('course-contact',[0,0,0],5))
  // Indexed metal shell with two recessed circumferential seams.
  const shell=add('course-ball',[0,0,0],radius)
  const n=detailed?112:64
  for(let j=0;j<=n;j++){
    const lat=Math.PI*j/n
    const seam=detailed?(j===43||j===69):(j===25||j===39)
    for(let i=0;i<n;i++){
      const a=2*Math.PI*i/n
      const dir=[Math.cos(lat),Math.sin(lat)*Math.cos(a),Math.sin(lat)*Math.sin(a)]
      const color=seam?[48,35,24]:[229,105,45]
      const k=shell.point(dir.map(v=>v*radius*(seam?.996:1)),color,dir)
      if(j){
        const next=i===n-1?k+1-n:k+1
        shell.indices.push(k-n,k,next,next,next-n,k-n)
      }
    }
  }
  return {track:animate(),balls:[]}
}
