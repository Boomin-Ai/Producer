// Authoring only. Bake every participating actor together, then discard
// the solver. Program, native preview and both views sample the same tracks.
const Hz=120
const dot=(a,b)=>a[0]*b[0]+a[1]*b[1]+a[2]*b[2]
const valid=(n,lo,hi)=>Number.isFinite(n)&&lo<=n&&n<=hi
const vector=(v,lo=-1000,hi=1000)=>Array.isArray(v)&&v.length===3&&v.every(x=>valid(x,lo,hi))
const zero=()=>[0,0,0]
const axis=(i,sign)=>{const n=zero();n[i]=sign;return n}
const norm=v=>Math.sqrt(dot(v,v))
const delta=(a,b)=>[a[0]-b[0],a[1]-b[1],a[2]-b[2]]
const scale=(a,s)=>[a[0]*s,a[1]*s,a[2]*s]
function offset(a,n,s){for(let j=0;j<3;j++)a[j]+=n[j]*s}

function body(actor,recipe,kinematic){
  const p=actor.physics
  const {shape,radius,size,normal,fixed=false,friction=.4,restitution=.35,
    mass=1,velocity=zero(),drag=.03,gravity=9.81}=p
  const fields=['shape','fixed','friction','restitution',shape==='sphere'?'radius':shape==='plane'?'normal':'size']
  if(!fixed)fields.push('mass','velocity','drag','gravity')
  const extra=Object.keys(p).find(k=>!fields.includes(k))
  if(extra)throw Error('Unexpected '+extra+' on '+actor.id+' contact body')
  const position=actor.position??zero()
  if(!vector(position)||!vector(velocity)||!valid(mass,.01,10000)||!valid(drag,0,20)
    ||!valid(gravity,0,250)||!valid(friction,0,2)||!valid(restitution,0,1)||typeof fixed!=='boolean')
    throw Error('Invalid contact body '+actor.id)
  if(shape==='plane'){
    if(!fixed||!vector(normal)||norm(normal)<1e-6)throw Error('Plane needs fixed:true and normal on '+actor.id)
  }else if(shape==='sphere'?!valid(radius,.01,1000):shape!=='box'||!vector(size,.02,2000)){
    throw Error('Use sphere with radius, box with size or fixed plane with normal on '+actor.id)
  }
  if(!fixed&&actor.move?.length)throw Error('Use impulses instead of move on '+actor.id)
  const half=shape==='box'?scale(size,.5):[radius,radius,radius]
  const sample=fixed?kinematic(actor):undefined
  const initial=sample?sample(0):position
  if(!vector(initial))throw Error('Invalid initial position on '+actor.id)
  const impulses=new Map()
  for(const event of recipe.events??[]){
    if(event.target!==actor.id||fixed)continue
    if(!vector(event.impulse)||event.by!==undefined||event.duration!==undefined
      ||!valid(event.time,0,recipe.duration)||event.time>=recipe.duration)
      throw Error('Use a timed impulse on '+actor.id)
    const tick=Math.min(Math.round(event.time*Hz),recipe.duration*Hz-1)
    if(!impulses.has(tick))impulses.set(tick,zero())
    offset(impulses.get(tick),event.impulse,1/mass)
  }
  return {id:actor.id,p:initial.slice(),v:velocity.slice(),inv:fixed?0:1/mass,half,radius,plane:normal&&scale(normal,1/norm(normal)),
    friction,restitution,gravity,drag,sample,impulses,frames:[],boundaries:new Set()}
}

// Axis-aligned boxes, spheres, and exact closest-point sphere/box tests.
// The normal points from A toward B. Ties always prefer the same axis.
function contact(a,b){
  if(a.plane||b.plane){
    const plane=a.plane?a:b,other=a.plane?b:a,n=plane.plane
    // A box supports the slope at the corner furthest along -normal.
    const extent=other.radius??dot(other.half,n.map(Math.abs))
    const depth=extent-dot(delta(other.p,plane.p),n)
    if(depth < -1e-9)return
    return {n:a.plane?n:scale(n,-1),depth}
  }
  let depth=Infinity,side=0
  for(let i=0;i<3;i++){
    const overlap=a.half[i]+b.half[i]-Math.abs(b.p[i]-a.p[i])
    if(overlap < -1e-9)return
    if(overlap<depth){depth=overlap;side=i}
  }
  if(a.radius&&b.radius){
    const d=delta(b.p,a.p),length=norm(d),distance=a.radius+b.radius
    if(length>distance+1e-9)return
    return {n:length>1e-10?scale(d,1/length):[1,0,0],depth:distance-length}
  }
  if(a.radius||b.radius){
    const sphere=a.radius?a:b,box=a.radius?b:a,d=delta(box.p,sphere.p)
    for(let j=0;j<3;j++)d[j]-=Math.max(-box.half[j],Math.min(box.half[j],d[j]))
    const length=norm(d)
    if(length>sphere.radius+1e-9)return
    if(length>1e-10)return {n:scale(d,(a.radius?1:-1)/length),depth:sphere.radius-length}
  }
  return {n:axis(side,b.p[side]>=a.p[side]?1:-1),depth}
}

function resolve(a,b,{n,depth},tick,onImpact){
  const inverse=a.inv+b.inv
  if(depth>1e-9){
    offset(a.p,n,-depth*a.inv/inverse)
    offset(b.p,n, depth*b.inv/inverse)
  }
  const dv=delta(b.v,a.v),speed=dot(dv,n)
  if(speed>=-1e-9)return depth>1e-9
  // Suppress micro-bounces for supported bodies. Gravity can move a body
  // by up to g/Hz in velocity between two consecutive floor contacts.
  const hit=-speed>Math.max(.20,1.25*Math.max(a.inv?a.gravity:0,b.inv?b.gravity:0)/Hz)
  const bounce=hit?Math.min(a.restitution,b.restitution):0
  const impulse=-speed*(1+bounce)/inverse
  offset(a.v,n,-impulse*a.inv)
  offset(b.v,n, impulse*b.inv)
  offset(dv,n,-speed)
  const slip=norm(dv)
  if(slip>1e-10){
    const friction=Math.min(1/inverse,Math.sqrt(a.friction*b.friction)*impulse/slip)
    offset(a.v,dv, friction*a.inv)
    offset(b.v,dv,-friction*b.inv)
  }
  if(hit){
    if(a.inv)a.boundaries.add(tick/Hz)
    if(b.inv)b.boundaries.add(tick/Hz)
    onImpact?.(a.id,b.id,tick/Hz,-speed)
  }
  return true
}

export function bakeContacts(recipe,kinematic,onImpact){
  const actors=(recipe.actors??[]).filter(a=>a.physics?.shape!==undefined)
  const tracks=new Map()
  if(!actors.length)return tracks
  if(!Number.isInteger(recipe.duration)||!valid(recipe.duration,1,60)||actors.length>32
    ||(recipe.events??[]).length>256)throw Error('Contact budget is 32 bodies, 256 events and 60 seconds')
  // Keep pair and constraint order independent of the draw list.
  const bodies=actors.map(a=>body(a,recipe,kinematic)).sort((a,b)=>a.id<b.id?-1:a.id>b.id?1:0)
  const pairs=[]
  for(const [i,a] of bodies.entries())for(const b of bodies.slice(i+1)){
    if(!a.inv&&!b.inv)continue
    if(contact(a,b)?.depth>1e-5)throw Error('Contact bodies start overlapped: '+a.id+' and '+b.id)
    pairs.push([a,b])
  }
  const movers=bodies.filter(b=>b.inv)
  if(!movers.length)return tracks
  const travel=Math.min(...movers.flatMap(b=>b.half))*.4
  let budget=16000000
  for(const b of movers)b.frames.push(b.p.slice())
  for(let tick=0;tick<recipe.duration*Hz;tick++){
    let steps=1
    for(const b of bodies){
      if(b.sample){
        b.goal=b.sample((tick+1)/Hz)
        if(!vector(b.goal))throw Error('Obstacle left stage: '+b.id)
        b.v=scale(delta(b.goal,b.p),Hz)
      }else if(b.impulses.has(tick)){
        offset(b.v,b.impulses.get(tick),1)
        b.boundaries.add(tick/Hz)
      }
      steps=Math.max(steps,Math.ceil((norm(b.v)+b.gravity/Hz)/(Hz*travel)))
    }
    if(steps>24)throw Error('Contact speed exceeds substep budget. Use larger bodies or a lower speed')
    const dt=1/(Hz*steps)
    for(let step=0;step<steps;step++){
      for(const b of bodies){
        if(b.inv){
          b.v[1]-=b.gravity*dt
          const damping=Math.exp(-b.drag*dt)
          for(let j=0;j<3;j++)b.v[j]*=damping
        }
        offset(b.p,b.v,dt)
      }
      for(let pass=0;pass<8;pass++){
        budget-=pairs.length
        if(budget<0)throw Error('Contact work budget exceeded. Simplify bodies or shorten the run')
        let active=false
        for(const [a,b] of pairs){
          const c=contact(a,b)
          if(c&&resolve(a,b,c,tick+1,onImpact))active=true
        }
        if(!active)break
      }
    }
    for(const b of bodies){
      if(b.sample){b.p=b.goal.slice();continue}
      if(!vector(b.p)||!vector(b.v))throw Error('Contact trajectory out of range on '+b.id)
      b.frames.push(b.p.slice())
    }
  }
  for(const {id,frames,boundaries} of movers){
    const sample=time=>{
      const tick=Math.max(0,Math.min(frames.length-1,time*Hz)),i=Math.floor(tick)
      if(tick===i)return frames[i].slice()
      return frames[i].map((v,j)=>v+(tick-i)*(frames[i+1][j]-v))
    }
    tracks.set(id,{sample,boundaries})
  }
  return tracks
}

// Serialize the authored bodies, never sampled tracks. The Metal renderer
// runs the fixed-step solver when the timeline asks for a particular frame.
export function installRigidBody(scene,objects,actor,recipe){
  const dynamics=scene.dynamics??={version:1,duration:recipe.duration,bodies:[],impulses:[]}
  if(dynamics.bodies.length>=32)throw Error('Native contact body budget is 32')
  const {angularVelocity=zero(),...physics}=actor.physics
  if(actor.move?.length||(!physics.fixed&&physics.shape!=='sphere')||
     (physics.fixed&&((recipe.events??[]).some(e=>e.target===actor.id)||actor.physics.angularVelocity!==undefined)))
    throw Error('Use movable spheres or stationary boxes, spheres and planes in livePhysics')
  const b=body({...actor,physics},recipe,()=>undefined)
  if(!vector(angularVelocity)||b.gravity>100||b.friction>1)
    throw Error('Use angular velocity in rad/s, gravity 0–100 and friction 0–1 in livePhysics')
  const position=b.p
  const offsets=objects.map(o=>o.position.map((v,i)=>v+position[i]))
  if(!offsets.every(p=>vector(p)))throw Error('Body leaves stage at rest '+actor.id)
  objects.forEach((o,i)=>o.position=offsets[i])
  dynamics.bodies.push({id:actor.id,shape:physics.shape,position,dimensions:b.plane??b.half,
    velocity:b.v,angularVelocity,mass:b.inv?physics.mass??1:0,friction:b.friction,
    restitution:b.restitution,drag:b.drag,gravity:b.inv?b.gravity:0,objects:objects.map(o=>o.id)})
  for(const e of recipe.events??[])if(e.target===actor.id){
    const point=e.point??zero()
    if(!vector(point))throw Error('Invalid impulse point on '+actor.id)
    dynamics.impulses.push({time:e.time,target:actor.id,impulse:e.impulse,point})
  }
}
