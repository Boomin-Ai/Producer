// Source recipes expand into existing geometry and vector layers. Neither the
// set runtime nor playback needs JavaScript, a font renderer or another clock.
import {checkTree,fields,int,label,color} from '../producer-story.mjs'
import {validItemId} from './ids.mjs'
import {lettering,support} from './geometry-outline.mjs'
import {applyMotion} from './motion.mjs'

const numeric=(minimum,maximum)=>({type:'number',minimum,maximum})
const hex={type:'string',pattern:'^#[A-Fa-f0-9]{6}$'}
export const geometrySchema={
  type:'object',additionalProperties:false,oneOf:[{required:['text']},{required:['path']}],
  properties:{
    text:{type:'string',maxLength:64},path:{type:'string',maxLength:8192,description:'Filled SVG path data only'},
    font:{type:'string',maxLength:80},id:{type:'string'},input:{type:'string',description:'Existing video asset ID'},
    color:hex,accent:hex,finish:{enum:['gloss','glass','chrome','']},
    environment:{type:'array',items:hex,minItems:16,maxItems:256},
    fps:{type:'integer',minimum:24,maximum:120},bpm:numeric(30,300),
    beats:{type:'array',items:numeric(0,256),minItems:2,maxItems:17,description:'One offset per contact and a final loop end in beats. First offset 0.'},
    baseline:numeric(.21,.34),width:numeric(.16,.94),radius:numeric(.009,.05),lift:numeric(.03,.22),
    layout:{enum:['wave','halo','none']},count:{type:'integer',minimum:1,maximum:48},
    twist:numeric(-2,2),spread:numeric(.1,1),strength:numeric(0,1),
    contacts:{type:'integer',minimum:1,maximum:16,description:'Override number of landing points'}
  }
}
const ensure=(ok,message)=>{if(!ok)throw Error('Geometry: '+message)}
const defaults={id:'kinetic',color:'#E4F4FF',accent:'#16DCC6',finish:'gloss',fps:30,bpm:120,
  baseline:.28,width:.84,radius:.024,lift:.098,layout:'halo',count:28,twist:.32,spread:1,strength:.85}
const rgb=hex=>hex.slice(1).match(/../g).map(v=>(parseInt(v,16)/255)**2.2)
function normalize(input){
  checkTree(input)
  fields(input,Object.keys(geometrySchema.properties),'geometry recipe')
  const r={...defaults,...input}
  ensure(('text' in r)!==('path' in r),'supply either text or path')
  if('text' in r){
    label(r.text,256,'text')
    r.text=r.text.normalize('NFC').trim()
    ensure(r.text.length<=64,'text too long')
  }else label(r.path,8192,'path')
  ensure(validItemId(r.id),'invalid cue ID')
  if('font' in r)ensure(typeof r.font==='string'&&/^[\p{L}\p{M}\p{N} ._-]{1,80}$/u.test(r.font),'invalid font family')
  if('input' in r)ensure(validItemId(r.input),'invalid video input ID')
  for(const [name,p] of Object.entries(geometrySchema.properties)){
    if(!(name in r))continue
    const v=r[name]
    if(p.type==='number')ensure(Number.isFinite(v)&&v>=p.minimum&&v<=p.maximum,name+' outside range')
    if(p.type==='integer')int(v,p.minimum,p.maximum,name)
    if(p.enum)ensure(p.enum.includes(v),'unsupported '+name)
  }
  color(r.color,'color');color(r.accent,'accent')
  if('environment' in r){
    ensure(Array.isArray(r.environment)&&r.environment.length%16===0&&r.environment.length>=16&&r.environment.length<=256,'expected complete 4×4 lighting probes')
    for(const swatch of r.environment)color(swatch,'environment sample')
  }else r.environment=['#132B58','#476CBF','#D0ECFF','#3657B4','#F2FFFF',r.accent,'#FFFFFF','#BDEBFF',
    '#385184','#06112B','#294D88','#223A6F','#08183C','#364483',r.accent,'#0E2B4D']
  return r
}
function contactsFor(r,shape){
  // Keep distinct visual glyph targets when possible. Joined scripts and marks
  // may have a different number of contours, so fall back to visual columns.
  const clusters=r.text?[...new Intl.Segmenter('und',{granularity:'grapheme'}).segment(r.text)].filter(p=>p.segment.trim()).length:4
  const n=r.contacts??clusters
  int(n,1,16,'contact count')
  const beats=r.beats??Array.from({length:n+1},(_,i)=>i)
  ensure(Array.isArray(beats)&&beats.length===n+1&&beats[0]===0,'beats need one entry per contact plus loop end, starting at zero')
  const frames=beats.map(beat=>{
    ensure(Number.isFinite(beat)&&beat>=0&&beat<=256,'invalid beat')
    return Math.round(beat*60*r.fps/r.bpm)
  })
  ensure(frames.every((frame,i)=>!i||frame-frames[i-1]>=3),'contacts need at least three frames apart')
  const rtl=/^[\s\p{P}]*[\p{Script=Arabic}\p{Script=Hebrew}]/u.test(r.text??'')
  const contacts=Array.from({length:n},(_,i)=>{
    const j=rtl?n-1-i:i
    let x=shape.centers.length===n?shape.centers[j]:shape.width*((j+.5)/n-.5)
    let contact=support(shape.edges,x,r.radius)
    if(!contact){
      // Snap empty columns such as spaces and open bowls onto the closest ink.
      x=shape.edges.reduce((best,e)=>Math.abs(e.a.x-x)<Math.abs(best-x)?e.a.x:best,Infinity)
      contact=support(shape.edges,x,r.radius)
    }
    ensure(contact,'no surface at landing '+(i+1))
    return {...contact,beat:beats[i],frame:frames[i]}
  })
  return {contacts,duration:frames.at(-1)}
}
function geometry(r,shape,contacts,duration){
  const seconds=duration/r.fps
  // At z=0 one short side is four world units in the two output formats.
  // Native projection uses vertical FOV. Keep the optical axis fixed.
  const distance=7,span=4
  const camera=aspect=>[0,seconds].map(seconds=>({seconds,eye:[0,0,distance],target:[0,0,0],
    fov:360/Math.PI*Math.atan(span/(2*distance*aspect))}))
  const nodes=[{id:'time',op:'time'}],bindings=[],objects=[]
  const add=(id,mesh,x,y,z,w,h,d,color,extra={})=>{
    const unit=span*(distance-z)/distance
    objects.push({id,mesh,color,scale:[w*unit,h*unit,d*unit],position:[x*unit,-y*unit,z],
      rotation:[0,0,0],metallic:.76,roughness:.19,emission:.05,...extra})
  }
  const bind=(target,property,signal,from,to)=>bindings.push({target,property,signal,from,to})
  const signal=(id,points)=>nodes.push({id,op:'keys',curve:'linear',keys:points.map(([frame,value])=>({seconds:frame/r.fps,value}))})
  const accent=rgb(r.accent),base=rgb(r.color)
  const reflected=r.input?{reflection:{input:0,strength:.55}}:{}
  const y=-.145
  // The host stays upright. The beveled bezel samples the same live source.
  if(r.input){
    add('host','disc',0,y,-.4,.224,.224,.01,[1,1,1],{input:0,metallic:0,roughness:.5})
    add('bezel','torus',0,y,-.35,.227,.227,.227,accent,{tube:.021,...reflected})
    bind('bezel','emission','pulse',.12,.72)
  }else if(r.layout==='halo'){
    add('core','sphere',0,y,-.4,.157,.157,.157,[.06,.13,.27],{engraving:[92,8]})
    bind('core','rotateY','time',0,360)
  }
  if(r.layout==='halo'){
    for(let i=0;i<3;i++){
      const radius=.246+i*.026,id='orbit-'+i
      add(id,'torus',0,y,-.6,radius,radius,radius,i===1?base:accent,
        {tube:[.007,.013,.004][i],engraving:[i===1?92:0,0],...reflected})
      bind(id,'rotateZ','time',0,i===1?-360:360)
      bind(id,'emission','pulse',.08,.46)
    }
  }
  if(r.layout!=='none')for(let i=0;i<r.count;i++){
    const id='fin-'+(i+1),wave=r.layout==='wave',u=wave?(i+.5)/r.count:i/r.count
    const angle=(u-.5)*r.spread,theta=2*Math.PI*angle
    const phase=(angle*r.twist)%1
    const falloff=wave ? .3+.7*Math.sin(Math.PI*u):.7+.3*Math.cos(theta*3)
    const height=(wave ? .031:.022)*falloff
    const width=Math.min(.012,(wave ? .34:.44)*r.spread/r.count)
    add(id,'panel',wave?angle*.88:.33*Math.sin(theta),wave ? .39:y-.33*Math.cos(theta),
      -.8,width,height,.005,i%4?accent:base,{rotation:[0,0,wave?0:-360*angle],roughness:.26})
    const osc='phase-'+i,field='field-'+i
    nodes.push({id:osc,op:'sine',cycles:Math.max(1,Math.floor(contacts.length/2)),phase},
      {id:field,op:'multiply',a:osc,b:'pulse'})
    bind(id,'scaleY',osc,height*2.4,height*(2.4+5.8*r.strength))
    bind(id,'emission',field,.14,.14+1.51*r.strength)
  }
  add('mark','sphere',0,0,0,r.radius,r.radius,r.radius,accent,{...reflected,metallic:.5,roughness:.13})
  const xs=[],ys=[],energy=[]
  const steps=Math.min(12,Math.floor(127/contacts.length))
  contacts.forEach((a,i)=>{
    const b=contacts[(i+1)%contacts.length]
    const end=b.frame||duration
    const height=r.lift*(1+.45*Math.abs(b.cx-a.cx))
    for(let j=0;j<steps;j++){
      const u=j/steps,frame=a.frame+u*(end-a.frame),x=a.cx+(b.cx-a.cx)*u
      const top=support(shape.edges,x,r.radius)?.cy??Infinity
      const y=Math.min(top,a.cy+(b.cy-a.cy)*u-4*height*u*(1-u))
      xs.push([frame,.5+x]);ys.push([frame,.5-y])
    }
    energy.push([a.frame,1],[a.frame+(end-a.frame)*.32,.14],[a.frame+(end-a.frame)*.87,0])
  })
  xs.push([duration,xs[0][1]]);ys.push([duration,ys[0][1]]);energy.push([duration,1])
  // Signals are a DAG. Define pulse before dependent instance fields.
  signal('pulse',energy);nodes.unshift(nodes.pop())
  signal('travel',xs);signal('arc',ys)
  bind('mark','x','travel',-span/2,span/2)
  bind('mark','y','arc',-span/2,span/2)
  bind('mark','emission','pulse',.18,.87)
  return {objects,camera:camera(1),portraitCamera:camera(9/16),lightDirection:[-.52,.75,.55],
    lightColor:[1.38,1.62,1.94],ambient:[.12,.17,.29],graph:{version:1,duration:seconds,looping:true,nodes,bindings}}
}
export function compileGeometry(input){
  const recipe=normalize(input)
  const {id,input:asset,fps}=recipe
  const shape=lettering(recipe)
  const {contacts,duration}=contactsFor(recipe,shape)
  const world=geometry(recipe,shape,contacts,duration)
  const motion=[{id,start:0,duration,world,...(asset?{inputs:[asset]}:{}),composition:{seed:23,layers:shape.layers}}]
  applyMotion({edit:{titles:[],clips:[],assets:asset?{[asset]:{video:true}}:{}}},motion)
  return {fps,cuts:[],motion,contacts,recipe,simplified:shape.simplified.map(i=>shape.layers[i].id)}
}
export function geometryPlan(input,inspection){
  fields(input,Object.keys(geometrySchema.properties),'geometry recipe')
  const {fps,sha256:expected,media}=inspection
  ensure(input.fps===undefined||input.fps===fps,'match source fps')
  ensure(!input.input||media.some(m=>m.id===input.input&&m.video),'input must be an existing video asset ID')
  const {motion}=compileGeometry({...input,fps})
  return {version:'producer.author/1',expected,name:input.text??'Vector geometry',motion}
}
