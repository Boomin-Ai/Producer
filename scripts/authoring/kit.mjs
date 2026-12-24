// Data-only Web Animations style offsets. Native storage uses integer frames.
const unit=[0,1], xy={x:unit,y:unit,opacity:unit}
const props={
  text:{...xy,size:[.01,.3]},
  clip:{...xy,scale:[.1,3],width:[.1,2],height:[.1,2],rotation:[-360,360],contrast:[-1,1],saturation:[-1,1]},
  shape:{x:[-1,2],y:[-1,2],opacity:unit,width:unit,size:[0,4],angle:[-3600,3600],speed:[-10,10],detail:unit,blur:unit}
}
function requireValue(ok,field){
  if(!ok) throw Error('Invalid motion '+field)
}
// Resolve high-level choreography once, on authoring. The editable native keys
// become the only source of truth on playback, export, live and backwards seeks.
function cubic(points,t){
  requireValue(Array.isArray(points)&&points.length===4&&
    points.every(pair=>Array.isArray(pair)&&pair.length===2&&pair.every(Number.isFinite)),'cubic path')
  const u=1-t
  return [0,1].map(i=>points[0][i]*u*u*u+3*points[1][i]*u*u*t+
    3*points[2][i]*u*t*t+points[3][i]*t*t*t)
}
function choreography(spec,duration){
  requireValue(spec&&typeof spec==='object'&&Object.keys(spec).every(k=>k==='path'||k==='spring'),
    'expected keyframes or path/spring')
  requireValue(Number.isSafeInteger(duration)&&duration>=2,'choreography duration')
  const samples=new Map()
  function sample(count,fn){
    // Space samples on distinct integral frames and always hit the two endpoints.
    const n=Math.min(count-1,duration-1)
    for(let i=0;i<=n;i++){
      const at=Math.round(i*(duration-1)/n)
      const offset=at/(duration-1)
      samples.set(at,{...samples.get(at),offset,...fn(offset)})
    }
  }
  if(spec.path!==undefined){
    sample(spec.spring===undefined?32:18,t=>{
      const [x,y]=cubic(spec.path,t)
      return {x,y}
    })
  }
  if(spec.spring!==undefined){
    const s=spec.spring
    requireValue(s&&typeof s==='object'&&Object.keys(s).every(k=>['property','from','to','cycles','damping'].includes(k)),'spring')
    const {property,from,to,cycles=2,damping=6}=s
    requireValue(typeof property==='string'&&property!=='offset'&&property!=='easing'&&
      !(spec.path&&['x','y'].includes(property)),'spring property')
    requireValue([from,to,cycles,damping].every(Number.isFinite)&&cycles>=.25&&cycles<=4&&
      damping>=2&&damping<=16&&duration>=Math.ceil(cycles*4)+1,'spring timing')
    const w=2*Math.PI*cycles
    // Underdamped unit step with zero initial velocity. Remove residual
    // displacement smoothly to land on the exact target at the last key.
    const step=t=>1-Math.exp(-damping*t)*(Math.cos(w*t)+damping/w*Math.sin(w*t))
    const residual=1-step(1)
    sample(spec.path?28:48,t=>({
      [property]:t===1?to:from+(to-from)*(step(t)+residual*t*t*(3-2*t))
    }))
  }
  return [...samples.values()].sort((a,b)=>a.offset-b.offset)
}
export function compileKeys(points,target,duration,base=0){
  if(!Array.isArray(points)) points=choreography(points,duration)
  requireValue(points.length>0&&points.length<=64,'keyframes')
  const keys=[]
  let previous=-1
  for(const {offset,easing='linear',...values} of points){
    requireValue(Number.isFinite(offset)&&offset>=0&&offset<=1,'offset')
    const at=base+Math.round(offset*(duration-1))
    requireValue(Number.isSafeInteger(at)&&at>previous,'offsets must resolve to increasing frames')
    previous=at
    requireValue(typeof easing==='string'&&/^(linear|hold|ease|bezier-\d{3}-\d{3})$/.test(easing),'easing')
    requireValue(Object.keys(values).length,'empty keyframe')
    for(const [property,value] of Object.entries(values)){
      const domain=props[target]
      requireValue(Object.hasOwn(domain,property)&&Number.isFinite(value)&&value>=domain[property][0]&&value<=domain[property][1],property)
      keys.push({at,property,value,easing})
      requireValue(keys.length<=64,'too many keys')
    }
  }
  return keys
}

export function recipe(c){
  const {recipe:name,duration:d,x=.5,y=.5,count=nDefault(name),size=.18}=c
  requireValue(!c.clip&&!c.shape&&!c.keyframes&&!c.effect&&!c.exit,'recipe with conflicting fields')
  requireValue(Number.isSafeInteger(d)&&d>=8,'recipe duration')
  if(name==='lettering'){
    requireValue(typeof c.text==='string'&&c.text.trim()&&!/[\r\n]/.test(c.text),'lettering text')
    const glyphs=Array.from(new Intl.Segmenter('en',{granularity:'grapheme'}).segment(c.text.trim()),g=>g.segment)
    const step=c.stagger??2
    requireValue(glyphs.length<=24&&Number.isSafeInteger(step)&&step>=0&&d>=step*(glyphs.length-1)+4,'lettering length')
    const place=(view,t)=>{
      const cx=view.x??x,cy=view.y??y
      const [px,py]=view.baseline!==undefined?cubic(view.baseline,t):
        [cx+(t-.5)*(view.span??c.span??.65),cy]
      return {x:px,y:py,size:view.size??c.size??.06}
    }
    return glyphs.flatMap((text,i)=>{
      if(!text.trim())return []
      const t=glyphs.length===1?.5:i/(glyphs.length-1)
      const wide=place(c,t)
      return [{...c,id:c.id+'-'+i,text,start:c.start+i*step,duration:d-i*step,...wide,
        portrait:c.portrait?place(c.portrait,t):wide,effect:'rise',attack:4}]
    })
  }
  if(name==='cascade'){
    requireValue(typeof c.text==='string'&&c.text.trim(),'cascade text')
    const words=c.text.trim().split(/\s+/u)
    requireValue(words.length<=12&&d>=4*words.length,'cascade length')
    return words.map((text,i)=>({...c,id:c.id+'-'+i,text,start:c.start+4*i,duration:d-4*i,
      y:y+(i-(words.length-1)/2)*(c.size??.065)*1.22,size:c.size??.065,
      portrait:{...c.portrait,y:(c.portrait?.y??y)+(i-(words.length-1)/2)*(c.portrait?.size??.05)*1.22,size:c.portrait?.size??.05},
      effect:'rise',attack:4}))
  }
  requireValue(['burst','orbit','ripple','shutter'].includes(name)&&!c.portrait,'recipe')
  requireValue(Number.isInteger(count)&&count>=1&&count<=16,'count')
  const layers=Array.from({length:count},(_,i)=>{
    const a=2*Math.PI*i/count
    const point=(offset,r,s,turn=0)=>({offset,x:x+r*Math.cos(a+turn),y:y+r*Math.sin(a+turn),size:s,easing:'ease'})
    let shape='disc',points
    switch(name){
      case 'burst':
        points=[point(0,0,0),point(.3,size*.65,.016),point(1,size,0)]
        break
      case 'orbit':
        points=Array.from({length:7},(_,j)=>({...point(j/6,size,j===0||j===6?0:.012,j*Math.PI/6),easing:'linear'}))
        break
      case 'ripple':
        shape='ring'
        points=[{offset:0,size:0,opacity:0},{offset:.16+.48*i/count,size:.015,opacity:1,easing:'ease'},{offset:1,size,opacity:0}]
        break
      case 'shutter':
        shape='box'
        points=[{offset:0,x:i%2?-1:2,size:.01,easing:'ease'},{offset:.5,x:.5,size:1.3,easing:'ease'},{offset:1,x:i%2?2:-1,size:0}]
        break
    }
    return {shape,id:name+'-'+i,keys:compileKeys(points,'shape',d)}
  })
  return [{...c,text:c.text??name,shape:layers[0].shape,effect:'none',layers}]
}
function nDefault(name){return name==='ripple'?3:name==='shutter'?2:10}

// Direct shape cues have a single layer, so a mask needs a composition.
export function pathShape(cue) {
  requireValue(cue.invert === undefined, 'use a mask layer to invert')
  return {nodes: structuredClone(cue.nodes), detail: cue.detail ?? 0,
    ...('pose' in cue ? {pose: structuredClone(cue.pose)} : {}),
    ...('brush' in cue ? {brush: cue.brush} : {}),
    ...('finish' in cue ? {finish: cue.finish} : {}),
    ...('environment' in cue ? {environment: structuredClone(cue.environment)} : {}),
    accent: cue.accent ?? cue.color ?? '#FFFFFF', strokeOnly: cue.strokeOnly ?? false}
}
