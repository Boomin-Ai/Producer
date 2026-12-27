import {validateGeometry} from './scene-graph.mjs'
import {validItemId} from './ids.mjs'
import {composition,fields,list,motionKinds} from '../producer-story.mjs'
import {compileKeys,recipe,pathShape} from './kit.mjs'
// Compile choreography to native titles and source-time clip keys. No web cache.
const enters = {rise:'rise', slide:'left', pop:'pop', fade:'fade', none:null,
  left:'left', right:'right', up:'up', down:'down', zoomIn:'zoomIn', zoomOut:'zoomOut'}
export const motionExamples = [
  {id:'hook',text:'STOP',effect:'rise',start:0,duration:30,portrait:{x:.5,y:.4,size:.1}},
  {id:'ping',shape:'ring',effect:'pop',shutter:180,start:12,duration:16,size:.2,exit:'fade'},
  {clip:'host',effect:'punch',scale:1.14,attack:6},
  {id:'logo',text:'Signal',start:24,duration:36,composition:{layers:[
    {id:'pulse',kind:'ring',width:.07,detail:1,keyframes:[{offset:0,size:0,opacity:1},{offset:1,size:.32,opacity:0}]},
    {id:'pin',kind:'disc',width:1,size:.03,color:'#F8FF55'}
  ]}},
]
function check(ok, field) {
  if (!ok) throw Error('Invalid motion ' + field)
}
function range(value, min, max, field) {
  check(Number.isFinite(value) && value >= min && value <= max, field)
  return value
}
function frames(value, min, max, field) {
  check(Number.isSafeInteger(value), field)
  return range(value,min,max,field)
}
function position({x=.5,y=.5,size=.09}) {
  return {x:range(x,0,1,'x'),y:range(y,0,1,'y'),size:range(size,.01,.3,'size')}
}
const key = (property,at,value) => ({property,at,value,easing:'ease'})
function punch(edit,cue) {
  const clip = edit.clips.find(c=>c.id===cue.clip)
  check(clip && clip.lane>0 && edit.assets?.[clip.asset]?.video !== false && !edit.lanes?.[clip.lane]?.locked,'punch clip or locked lane')
  const transform = clip.transform ??= {}
  const keys = transform.keys ??= []
  check(keys.length<=62,'punch exceeds 64 key limit')
  check(!keys.some(k=>k.property==='scale'),'punch would replace scale keyframes')
  const at = clip.sourceIn ?? 0
  const attack = frames(cue.attack ?? Math.min(6,clip.duration-1),1,clip.duration-1,'attack')
  const scale = range(cue.scale ?? 1.12,.1,3,'scale')
  keys.push(key('scale',at,transform.scale ?? 1),key('scale',at+attack,scale))
}
function title(c,profile) {
  const {id,start,duration,shape,text=shape,font=profile.font ?? 'bold',
    color=profile.accent ?? '#FFFFFF',background=false,effect='rise',exit='none'} = c
  check(validItemId(id),'id')
  frames(start,0,Number.MAX_SAFE_INTEGER,'start')
  frames(duration,1,Number.MAX_SAFE_INTEGER-start,'duration')
  check(typeof text==='string' && text.trim() && text.length<=256,'text')
  check(typeof color==='string' && /^#[a-f0-9]{6}$/i.test(color),'color')
  check(['bold','mono','serif','sans','italic'].includes(font),'font')
  check(typeof background==='boolean','background')
  check(Object.hasOwn(enters,effect) && Object.hasOwn(enters,exit),'effect')
  const p=position(c)
  const style={font,align:'center',shadow:false,portrait:position({...p,...c.portrait})}
  const attack=enters[effect] ? frames(c.attack ?? Math.min(5,duration),1,Math.min(3600,duration),'attack') : 0
  const release=enters[exit] ? frames(c.release ?? Math.min(4,duration-attack),1,Math.min(3600,duration-attack),'release') : 0
  if (shape!==undefined) {
    check(effect!=='zoomIn' && effect!=='zoomOut','use pop to scale a shape')
    check(shape!=='mask' && motionKinds.includes(shape),'shape')
    check(c.portrait===undefined,'shape uses shared normalized coordinates')
    const layer={id:'art',kind:shape,...p,color,accent:color,width:range(c.width??.08,0,1,'width'),keys:[]}
    // The renderer also offsets the whole composition by the title position.
    p.x=p.y=style.portrait.x=style.portrait.y=.5
    // A 0.1 parent is unit scale in the native composition sampler.
    p.size=style.portrait.size=.1
    if(c.shutter!==undefined) layer.shutter=c.shutter
    layer.width=c.width??(shape==='disc'?1:.08)
    if (['speaker','filaments','embers','horizon'].includes(shape)) {
      for (const prop of ['accent','detail','angle','speed']) if (c[prop]!==undefined) layer[prop]=c[prop]
    }
    if (['solid','clouds','flock','skyline','rain','lens'].includes(shape)) {
      layer.width=c.width??.5
      layer.speed=c.speed??(shape==='solid'?0:1)
      for (const prop of ['accent','detail','angle','blur','form','finish','lockSpacing']) {
        if (c[prop]!==undefined) layer[prop]=c[prop]
      }
    }
    if(shape==='path') Object.assign(layer,pathShape({...c,color}))
    if(shape==='ring'||shape==='disc') layer.detail=shape==='ring'?1:0
    if (attack && duration>1) {
      const property=effect==='pop'?'size':effect==='fade'?'opacity':['slide','left','right'].includes(effect)?'x':'y'
      const end=layer[property]??1
      const from=property==='size'?end*.15:property==='opacity'?0:end+(['slide','left','down'].includes(effect)?-.1:.1)
      layer.keys.push(key(property,0,from),key(property,Math.min(attack,duration-1),end))
    }
    if (release) {
      check(exit==='fade' && duration-release>attack,'shape exit requires fade and a hold')
      layer.keys.push(key('opacity',duration-release-1,1),key('opacity',duration-1,0))
    }
    style.motion={design:'composition',composition:composition({seed:0,layers:[layer],duration})}
  } else {
    style.animation={}
    if (attack) style.animation.enter={kind:enters[effect],frames:attack}
    if (release) style.animation.exit={kind:enters[exit],frames:release}
  }
  return {id,text,kind:'title',start,duration,...p,color,background,style}
}
function layered(c,profile) {
  check(!c.clip&&!c.shape&&!c.recipe&&!c.effect&&!c.exit,'ambiguous composition')
  fields(c.composition,['seed','layers'],'composition')
  const t=title({size:.1,text:c.id,...c,effect:'none'},profile)
  const layers=list(c.composition.layers,1,16,'layers').map(({keyframes,...l})=>{
    if(keyframes!==undefined){
      check(!('keys' in l),'choose keys or keyframes')
      l.keys=compileKeys(keyframes,'shape',c.duration)
    }
    return {color:t.color,accent:l.color??t.color,...l}
  })
  t.style.motion={design:'composition',composition:composition({seed:c.composition.seed??0,layers,duration:c.duration})}
  if(c.world!==undefined){
    check(!layers.some(l=>['lightWheel','evolution'].includes(l.kind)),'choose one of Light Wheel or a mesh world')
    const inputs=c.inputs??[]
    check(Array.isArray(inputs)&&inputs.length<=2,'world inputs')
    validateGeometry(c.world,inputs.length)
    t.style.motion.world=structuredClone(c.world)
    t.style.motion.inputs=[...inputs]
  }
  if(c.keyframes!==undefined) t.style.keys=compileKeys(c.keyframes,'text',c.duration)
  return t
}
export function applyMotion(project,cues,profile={}) {
  check(Array.isArray(cues),'cues')
  const edit={...project.edit,clips:structuredClone(project.edit.clips),titles:[...project.edit.titles]}
  const ids=new Set([...edit.clips,...edit.titles].map(item=>item.id))
  for (const source of cues) {
    check(source && !Object.hasOwn(source,'layers'),'unexpected layers')
    check(source.blend===undefined,'blend belongs on a composition layer')
    check(source.shutter===undefined || (source.shape && !source.recipe && !source.clip),
      'shutter belongs on a shape or composition layer')
    check(source.inputs===undefined||source.world!==undefined,'inputs require geometry')
    check(source.world===undefined||source.composition!==undefined,'geometry requires a composition')
    if(source.world!==undefined&&source.inputs!==undefined){
      check(Array.isArray(source.inputs)&&source.inputs.every(id=>typeof id==='string'
        &&Object.hasOwn(edit.assets??{},id)&&edit.assets[id].video),'missing geometry video input')
    }
    if(source.composition!==undefined){
      check(!ids.has(source.id),'duplicate id '+source.id)
      edit.titles.push(layered(source,profile))
      ids.add(source.id)
      continue
    }
    if(source.clip && source.keyframes!==undefined){
      const clip=edit.clips.find(x=>x.id===source.clip)
      check(clip && clip.lane>0 && !edit.lanes?.[clip.lane]?.locked && !source.effect && !source.recipe && !source.exit,'keyframe clip or locked lane')
      const transform=clip.transform??={}
      const prev=transform.keys??[]
      const keys=compileKeys(source.keyframes,'clip',clip.duration,clip.sourceIn??0)
      check(prev.length+keys.length<=64&&!prev.some(k=>keys.some(n=>n.property===k.property)),'would replace keys or exceed limit')
      transform.keys=[...prev,...keys].sort((a,b)=>a.at-b.at)
      continue
    }
    if(source.recipe) check(validItemId(source.id),'recipe id')
    const expanded=source.recipe?recipe(source):[source]
    for (const cue of expanded) {
      if (cue.effect==='punch') punch(edit,cue)
      else {
        check(!ids.has(cue.id),'duplicate id '+cue.id)
        const item=title(cue.keyframes===undefined?cue:{effect:'none',...cue},profile)
        if(source.recipe&&cue.layers){
          const comp=item.style.motion.composition
          comp.layers=cue.layers.map(({shape,id,keys})=>({...comp.layers[0],id,kind:shape,keys}))
        }else if(cue.keyframes!==undefined){
          check(!cue.effect&&!cue.exit,'keyframes with effect')
          const target=cue.shape?item.style.motion.composition.layers[0]:item.style
          target.keys=compileKeys(cue.keyframes,cue.shape?'shape':'text',cue.duration)
        }
        edit.titles.push(item)
        ids.add(cue.id)
      }
    }
  }
  Object.assign(project.edit,{clips:edit.clips,titles:edit.titles})
  return project
}
