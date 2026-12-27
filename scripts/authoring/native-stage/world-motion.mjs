// All authored clocks use seconds. Only the show boundary converts to frames.
// User scripts never run on the render thread. Native physics opts in explicitly.
export {installRigidBody} from './world-physics.mjs'
import {bakeContacts} from './world-physics.mjs'
const v3=(v,limit=1000)=>Array.isArray(v)&&v.length===3&&v.every(x=>Number.isFinite(x)&&Math.abs(x)<=limit)
const add=(a,b)=>a.map((v,i)=>v+b[i])
const validId=s=>typeof s==='string'&&/^[a-z][a-z0-9-]{0,39}$/.test(s)
const bounded=(v,a,b)=>Number.isFinite(v)&&v>=a&&v<=b
function checkKeys(keys,duration){
  if(!Array.isArray(keys)||!keys.length||keys.length>128||keys.some((k,i)=>
    !bounded(k.time,0,duration)||(i&&k.time-keys[i-1].time<.001)))throw Error('Use 1–128 strictly increasing key times in seconds within the run')
}
// Shape-preserving, nonuniform Hermite path. The weighted harmonic derivative
// keeps stationary keys still and eliminates overshoot at changes in direction.
export function path(keys,duration){
  checkKeys(keys,duration)
  const secants=keys.slice(1).map(({time,v},i)=>v.map((x,j)=>(x-keys[i].v[j])/(time-keys[i].time)))
  const slopes=keys.map(({time,v},i)=>v.map((_,j)=>{
    const a=secants[i-1]?.[j],b=secants[i]?.[j]
    if(a===undefined||b===undefined)return a??b??0
    if(a*b<=0)return 0
    const h=time-keys[i-1].time,k=keys[i+1].time-time
    return 3*(h+k)/((h+2*k)/a+(k+2*h)/b)
  }))
  return t=>{
    if(t<=keys[0].time)return keys[0].v
    const i=keys.findIndex(k=>k.time>=t)
    if(i<0)return keys.at(-1).v
    const a=keys[i-1],b=keys[i],dt=b.time-a.time,u=(t-a.time)/dt
    if(t===b.time)return b.v
    return a.v.map((x,j)=>x+(b.v[j]-x)*u*u*(3-2*u)+dt*u*(1-u)*((1-u)*slopes[i-1][j]-u*slopes[i][j]))
  }
}
export function cameraRun(camera,duration){
  checkKeys(camera,duration)
  let yaw=0
  const sample=path(camera.map(({time,eye,target,fov=56})=>{
    if(!v3(eye)||!v3(target)||!bounded(fov,12,110))throw Error('Invalid lens at '+time)
    const [x,y,z]=target.map((v,i)=>v-eye[i]),r=Math.hypot(x,y,z)
    if(r<.01||Math.hypot(x,z)<.001)throw Error('Degenerate camera heading at '+time)
    const a=Math.atan2(x,-z)-yaw
    const delta=Math.atan2(Math.sin(a),Math.cos(a))
    if(Math.abs(delta)>1e-12)yaw+=delta
    return {time,v:[...eye,yaw,Math.atan2(y,Math.hypot(x,z)),r,fov]}
  }),duration)
  const schedule={},cues={},views={}
  const lens=t=>{
    const [x,y,z,a,b,r,fov]=sample(t),h=Math.cos(b)*r
    const target=[x+h*Math.sin(a),y+r*Math.sin(b),z-h*Math.cos(a)]
    if(!v3(target))throw Error('Camera aim leaves the 2km stage at '+t)
    return {eye:[x,y,z],target,fov}
  }
  // The desktop has six manual recall buttons. They are a subset of
  // the route and do not limit the number of automation cues.
  const slots=Math.min(6,camera.length)
  for(let i=0;i<slots;i++){
    const index=Math.round(i*(camera.length-1)/Math.max(1,slots-1))
    views[i]=lens(camera[index].time)
  }
  // On a hard cut hold the previous camera right through the last frame.
  const holds=new Set()
  for(const key of camera){
    if(key.cut===undefined||key.cut===false)continue
    const frame=Math.round(key.time*30)
    if(key.cut!==true||frame<2||frame%2||frame>=duration*30||Math.abs(key.time*30-frame)>.0001)
      throw Error('A cut must land on a positive even frame inside the run')
    holds.add(frame)
  }
  for(let f=0;f<=duration*30;f+=2){
    if(holds.has(f)){
      const ms=Math.round((f-1)*1000/30)
      schedule[f-1]=ms
      cues[ms]=structuredClone(cues[schedule[f-2]])
    }
    const frame=Math.min(f,duration*30-1),ms=Math.round(frame*1000/30)
    schedule[frame]=ms
    cues[ms]={layout:{landscape:'ridge-landscape',vertical:'ridge-vertical'},camera:lens(frame/30),fields:{},visible:{},zoom:[1,1],pan:[0,0]}
  }
  return {schedule,cues,views}
}
// Construct this once per world compilation or ray query. A fixed collider
// follows its authored path and can push bodies without receiving impulses.
export function contactTracks(recipe,onImpact){
  return bakeContacts(recipe,actor=>authoredPosition({...actor,physics:undefined},recipe),onImpact)
}
export function positionSampler(actor,recipe,tracks){
  if(actor.physics?.shape===undefined)return authoredPosition(actor,recipe)
  if(actor.physics.fixed)return authoredPosition({...actor,physics:undefined},recipe)
  const track=(tracks??contactTracks(recipe)).get(actor.id)
  if(!track)throw Error('Missing contact actor '+actor.id)
  return track.sample
}
function authoredPosition(actor,recipe){
  const {position=[0,0,0],move=[],physics}=actor
  if(!v3(position)||!validId(actor.id))throw Error('Invalid actor id or position')
  if(!Array.isArray(move)||!move.every(k=>v3(k.position)))throw Error('Invalid move '+actor.id)
  if(move.length)checkKeys(move,recipe.duration)
  const base=path([...(move[0]?.time===0?[]:[{time:0,position}]),...move].map(k=>({time:k.time,v:k.position})),recipe.duration)
  const events=(recipe.events??[]).filter(e=>e.target===actor.id)
  if(events.length>256)throw Error('Too many events')
  for(const e of events)if(!bounded(e.time,0,recipe.duration)||!bounded(e.duration,.05,600)||!v3(e.by))throw Error('Invalid translation event')
  // Bake a ballistic body on a 120 Hz grid. Contacts are resolved before
  // sampling keys. Revisit a frame in any order and the result is identical.
  const fall=[]
  if(physics){
    const {velocity=[0,0,0],gravity=9.81,floor=0,restitution=.62,drag=.03}=physics
    if(!v3(velocity)||!bounded(gravity,0,250)||!bounded(floor,-1000,1000)||!bounded(restitution,0,1)||!bounded(drag,0,20)||move.length)
      throw Error('Invalid ballistic parameters, use either physics or move')
    const p=position.slice(),v=velocity.slice()
    for(let f=0;f<=recipe.duration*120;f++){
      fall.push(p.slice())
      v[1]-=gravity/120
      for(let j=0;j<3;j++){v[j]*=Math.exp(-drag/120);p[j]+=v[j]/120}
      if(p[1]<floor){p[1]=floor;v[1]=-v[1]*restitution}
    }
  }
  return t=>events.reduce((p,e)=>{
    const u=Math.max(0,Math.min(1,(t-e.time)/e.duration))
    return add(p,e.by.map(x=>x*u*u*(3-2*u)))
  },physics?fall[Math.round(t*120)]:base(t))
}
export function checkBehaviors(recipe){
  const ids=new Set(),dynamic=new Set()
  for(const a of recipe.actors??[]){
    if(!validId(a.id)||ids.has(a.id))throw Error('Actor ids must be distinct lowercase slugs')
    ids.add(a.id)
    if(a.physics?.shape!==undefined&&!a.physics.fixed)dynamic.add(a.id)
  }
  const validAction=b=>dynamic.has(b.target)
    ?v3(b.impulse)&&(b.point===undefined||(recipe.livePhysics&&v3(b.point)))&&b.duration===undefined&&b.by===undefined
    :b.impulse===undefined&&v3(b.by)&&bounded(b.duration,.05,600)
  for(const e of recipe.events??[]){
    if(!ids.has(e.target))throw Error('Unknown event actor '+e.target)
    if(!validAction(e))throw Error('Use impulse for dynamic bodies and by + duration for authored motion')
  }
  const triggers=new Set()
  for(const b of recipe.behaviors??[]){
    if(!ids.has(b.target)||!validId(b.id)||triggers.has(b.id)||!validAction(b))
      throw Error('Invalid trigger. Use a unique id, known actor and matching action')
    triggers.add(b.id)
  }
}
// Only explicitly declared actions are invokable. The caller maps the
// operator shortcut, accepted audience command or pick to a named action.
export function trigger(recipe,id,time){
  checkBehaviors(recipe)
  const b=recipe.behaviors?.find(b=>b.id===id)
  if(!b||!bounded(time,0,recipe.duration)||time>=recipe.duration)throw Error('Unknown trigger or invalid time')
  const event=b.impulse?{target:b.target,time,impulse:b.impulse,...(b.point?{point:b.point}:{})}:{target:b.target,time,duration:b.duration,by:b.by}
  const events=[...(recipe.events??[]),event].sort((a,b)=>a.time-b.time)
  if(events.length>256)throw Error('Too many recorded actions')
  return {...recipe,events}
}
// Spend the 128 native keys where the path bends. A long stationary hold
// needs just two keys. Contact and trigger boundaries take priority.
function knots(actor,recipe,tracks){
  const at=positionSampler(actor,recipe,tracks),end=recipe.duration
  const times=new Set([0,end,...(tracks.get(actor.id)?.boundaries??[])])
  for(const k of actor.move??[])times.add(k.time)
  if(actor.heading!==undefined){
    if(!Array.isArray(actor.heading))throw Error('Invalid heading')
    for(const k of actor.heading){
      if(!Array.isArray(k)||!bounded(k[0],0,end))throw Error('Invalid heading time')
      times.add(k[0])
    }
  }
  for(const e of recipe.events??[])if(e.target===actor.id&&!e.impulse){
    times.add(e.time);times.add(Math.min(end,e.time+e.duration))
  }
  if(times.size>128)throw Error('More than 128 timing boundaries on '+actor.id)
  const keys=[...times].sort((a,b)=>a-b).map(t=>({t,p:at(t)}))
  const candidates=[]
  function segment(a,b){
    let best=.000005,split
    for(let tick=Math.floor(a.t*120)+1;tick<b.t*120;tick++){
      const t=tick/120,u=(t-a.t)/(b.t-a.t),p=at(t)
      if(t-a.t<.0001||b.t-t<.0001)continue
      let error=0
      for(let j=0;j<3;j++)error+=(p[j]-a.p[j]-(b.p[j]-a.p[j])*u)**2
      if(error>best){best=error;split={t,p}}
    }
    if(split)candidates.push({a,b,split,best})
  }
  for(let i=1;i<keys.length;i++)segment(keys[i-1],keys[i])
  while(candidates.length&&keys.length<128){
    let max=0
    for(let i=1;i<candidates.length;i++)if(candidates[i].best>candidates[max].best)max=i
    const [{a,b,split}]=candidates.splice(max,1)
    keys.push(split);segment(a,split);segment(split,b)
  }
  if(actor.physics?.shape&&candidates.some(c=>c.best>.05**2))
    throw Error('Cannot fit '+actor.id+' contact path within 5 cm using 128 keys. Shorten the run')
  return keys.sort((a,b)=>a.t-b.t)
}
export function pickActor(recipe,{time,origin,direction}){
  if(recipe.livePhysics)throw Error('Offline picking is unavailable with native livePhysics')
  if(!Number.isInteger(recipe.duration)||!bounded(recipe.duration,1,60)||(recipe.events??[]).length>256)
    throw Error('Invalid pick duration or event budget')
  if(!v3(origin)||!v3(direction)||!bounded(time,0,recipe.duration)||Math.hypot(...direction)<.001)throw Error('Invalid pick ray')
  const d=direction.map(x=>x/Math.hypot(...direction))
  checkBehaviors(recipe)
  const tracks=contactTracks(recipe)
  let hit=null
  for(const actor of recipe.actors??[]){
    const radius=!actor.pickSize&&actor.physics?.shape==='sphere'?actor.physics.radius:0
    const size=actor.pickSize??(actor.physics?.shape==='box'?actor.physics.size:null)
    if(!size&&!radius)continue
    if(size&&(!v3(size,2000)||size.some(x=>x<=0)))throw Error('Invalid pickSize')
    const keys=knots(actor,recipe,tracks)
    const next=keys.findIndex((k,i)=>i&&k.t>=time),a=keys[next-1],b=keys[next]
    const center=a.p.map((v,j)=>v+(b.p[j]-v)*(time-a.t)/(b.t-a.t))
    let near=0,far=Infinity
    if(radius){
      const delta=center.map((v,j)=>v-origin[j])
      const projection=delta.reduce((sum,x,j)=>sum+x*d[j],0)
      const discriminant=radius*radius+projection*projection-delta.reduce((sum,x)=>sum+x*x,0)
      if(discriminant<0)continue
      near=Math.max(0,projection-Math.sqrt(discriminant))
      far=projection+Math.sqrt(discriminant)
    }else{
      let dir=d,delta=center.map((v,i)=>v-origin[i])
      if(actor.heading!==undefined){
        const yaw=path(scalarTrack(actor,'heading',-3600,3600,recipe.duration),recipe.duration)
        const h=yaw(a.t)[0],end=yaw(b.t)[0],angle=(h+(end-h)*(time-a.t)/(b.t-a.t))*Math.PI/180
        const c=Math.cos(angle),s=Math.sin(angle)
        const local=([x,y,z])=>[x*c-z*s,y,x*s+z*c]
        dir=local(dir)
        delta=local(delta)
      }
      for(let i=0;i<3;i++){
        const low=delta[i]-size[i]/2,high=low+size[i]
        if(Math.abs(dir[i])<1e-9){if(low>0||high<0)far=-1;continue}
        near=Math.max(near,Math.min(low/dir[i],high/dir[i]))
        far=Math.min(far,Math.max(low/dir[i],high/dir[i]))
      }
    }
    if(near<=far&&(!hit||near<hit.distance))hit={id:actor.id,distance:near,point:add(origin,d.map(v=>v*near))}
  }
  return hit
}
function scalarTrack(actor,field,min,max,duration){
  const data=actor[field]
  if(!Array.isArray(data)||!data.length||data.some(k=>!Array.isArray(k)||k.length!==2||!bounded(k[1],min,max)))
    throw Error('Invalid '+field+' on '+actor.id)
  const values=data.map(([time,v])=>({time,v:[v]}))
  checkKeys(values,duration)
  return values
}
// Reduce only piecewise-linear transform keys, after adaptive sampling.
// Measure maximum residual at every original boundary. Between boundaries
// the error is linear too. Keep the 120 Hz sampling clock within 5 us.
function transformKeys(seconds,values,low,high,property) {
  const last=values.length-1,keep=new Set([0,last])
  const tolerance=property==='rotateY'?.035:property==='emission'?0:.0015
  function split(a,b){
    let best=tolerance,at
    for(let i=a+1;i<b;i++){
      const t=(seconds[i]-seconds[a])/(seconds[b]-seconds[a])
      const err=Math.abs(values[i]-values[a]-(values[b]-values[a])*t)
      if(err>best){best=err;at=i}
    }
    if(at!==undefined){keep.add(at);split(a,at);split(at,b)}
  }
  split(0,last)
  return [...keep].sort((a,b)=>a-b).map(i=>({
    seconds:+seconds[i].toFixed(5),value:+((values[i]-low)/(high-low)).toFixed(7)
  }))
}
export function animateActor(scene,objects,actor,recipe,tracks=contactTracks(recipe)){
  const keys=knots(actor,recipe,tracks),poses=keys.map(k=>k.p)
  // Each material batch has its own local bounding centre. Rotate those
  // offsets about the actor pivot, never about separate batch centres.
  function bind(suffix,targets,property,values,offsets,seconds=keys.map(k=>k.t)){
    const low=Math.min(...values),high=Math.max(...values)
    if(high-low<1e-7)return
    const id=actor.id+'-'+suffix
    const graph=scene.graph??={version:1,duration:recipe.duration,looping:true,nodes:[],bindings:[]}
    graph.nodes.push({op:'keys',id,curve:'linear',keys:actor.heading===undefined?values.map((v,i)=>({seconds:seconds[i],value:(v-low)/(high-low)})):transformKeys(seconds,values,low,high,property)})
    targets.forEach((o,i)=>graph.bindings.push({target:o.id,signal:id,property,from:offsets[i]+low,to:offsets[i]+high}))
  }
  const origin=objects.map(o=>o.position)
  if(actor.emissionTrack!==undefined){
    const track=scalarTrack(actor,'emissionTrack',0,2,recipe.duration)
    for(const o of objects)o.emission=track[0].v[0]
    bind('glow',objects,'emission',track.map(k=>k.v[0]),objects.map(()=>0),track.map(k=>k.time))
  }
  for(const [i,o] of objects.entries())o.position=add(origin[i],poses[0])
  const axes=actor.heading===undefined?[0,1,2]:[1]
  for(const axis of axes)bind(axis,objects,'xyz'[axis],poses.map(p=>p[axis]),origin.map(p=>p[axis]))
  if(actor.heading===undefined)return
  const headings=scalarTrack(actor,'heading',-3600,3600,recipe.duration)
  // Unwrapped degrees. Preserve every heading boundary, even on static actors.
  const times=[...new Set([...keys.map(k=>k.t),...headings.map(k=>k.time)])].sort((a,b)=>a-b)
  if(times.length>128)throw Error('Use matching move and heading times or reduce the keys on '+actor.id)
  const at=positionSampler(actor,recipe,tracks),angle=path(headings,recipe.duration)
  const yaw=times.map(t=>angle(t)[0]),centers=times.map(at)
  const rest=objects.map(o=>o.rotation?.[1]??0)
  bind('yaw',objects,'rotateY',yaw,rest,times)
  for(const [i,o] of objects.entries()){
    const [x,,z]=origin[i],offsets=centers.map(([a,,b],j)=>{
      const r=yaw[j]*Math.PI/180,c=Math.cos(r),s=Math.sin(r)
      return [a+c*x+s*z,b-s*x+c*z]
    })
    o.rotation=[o.rotation?.[0]??0,rest[i]+yaw[0],o.rotation?.[2]??0]
    for(const [k,axis] of [0,2].entries()){
      o.position[axis]=offsets[0][k]
      bind(i+'-'+axis,[o],'xyz'[axis],offsets.map(p=>p[k]),[0],times)
    }
  }
}
