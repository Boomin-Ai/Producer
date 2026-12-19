// Compile a design into ordinary author/1 cues. The project stores its own
// editable layers and never calls the library during playback or export.
import {json,fields,list,color,int,label} from '../producer-story.mjs'
import {validItemId} from './ids.mjs'
import {applyMotion} from './motion.mjs'
import {designs} from './library/designs.mjs'

const unit = v => {
  if(!Number.isFinite(v)||v<0||v>1) throw Error('Expected normalized position')
  return v
}
const clip = v => Math.max(0,Math.min(1,v))

// Resolve staggered choreography on the output grid, including very short cuts.
// When two stops land on one frame the later stop wins for that property.
function track(stops,duration) {
  const frames=new Map()
  for(const [time,props,easing='ease'] of stops){
    const frame=Math.round(unit(time)*(duration-1))
    frames.set(frame,{...frames.get(frame),offset:frame/(duration-1),...props,easing})
  }
  return [...frames.entries()].sort(([a],[b])=>a-b).map(([,value])=>value)
}

function instantiate(cue) {
  fields(cue,['name','id','text','color','accent','start','duration','x','y','portrait','seed'],'library')
  const design=designs.find(d=>d.name===cue.name)
  if(!design) throw Error('Unknown library design '+cue.name)
  const {name,id=name,start=0,duration=design.duration,color:ink=design.ink,accent=design.accent,
    seed=31,portrait={},x=0.5,y=design.y,text=design.text}=cue
  if(!validItemId(id)||!validItemId(id+'-type')) throw Error('Use a lowercase ID of at most 59 characters')
  if(text!==undefined){
    label(text,180,'text')
    if([...text].length>28) throw Error('Use up to 28 characters for a display title')
  }
  int(seed,0,0xffffffff,'seed')
  int(start,0,Number.MAX_SAFE_INTEGER,'start')
  int(duration,12,3600,'duration')
  color(ink,'color')
  color(accent,'accent')
  fields(portrait,['x','y'],'portrait')
  unit(x);unit(y)
  const px=unit(portrait.x??x),py=unit(portrait.y??y)
  const layers=[]
  function layer(kind,id,size,width,paint,opts={},stops=[]){
    const [color,accent=color]=Array.isArray(paint)?paint:[paint]
    layers.push({kind,id,size,width,color,accent,x:.5,y:.5,angle:0,detail:0,opacity:1,speed:0,...opts,
      ...(stops.length?{keyframes:track(stops,duration)}:{})})
  }
  const shape=kind=>(...args)=>layer(kind,...args)
  const dot=(id,size,c,opts,keys)=>layer('disc',id,size,1,c,opts,keys)
  const arc=(id,size,w,c,opts,keys)=>layer('ring',id,size,w,c,{detail:1,...opts},keys)
  const plate=(a,b=a,opts,keys)=>layer('fill','paper',1,1,[a,b],opts,keys)
  const bar=shape('box'),pill=shape('capsule')
  const line=(id,r,c,opts,keys)=>bar(id,r,.008,c,opts,keys)
  const repeat=(n,fn)=>{for(let i=0;i<n;i++) fn(i,i/(n-1))}
  const ease=(p,q)=>[[0,p],[1,q]]
  const grow=(s,delay=0)=>[[delay,{size:0}],[delay+.22,{size:s*1.06}],[delay+.35,{size:s}],[.84,{size:s}],[1,{size:0}]]
  const breathe=(a,b)=>[[0,{size:a}],[.5,{size:b}],[1,{size:a}]]
  const spin=(angle,turn)=>[[0,{angle},'linear'],[1,{angle:angle+turn}]]
  const reveal=(detail=1)=>[[0,{detail:0}],[.52,{detail}],[.83,{detail}],[1,{detail:0}]]
  const type = design.draw({ink,accent,layer,dot,arc,plate,bar,pill,line,repeat,ease,grow,breathe,spin,reveal})??{}
  const art={id,text:name,start,duration,x,y,size:.1,portrait:{x:px,y:py,size:.1},composition:{seed,layers}}
  if(!text) return [art]
  const {font='bold',dy=0,fill=ink,max=.085,move=.045,zoom=.98}=type
  // Type scales with output height. Art uses the short dimension.
  const n=[...text].length
  const size=Math.max(.018,Math.min(max,1.19/n))
  const tall=Math.max(.012,Math.min(size*.5625,.38/n))
  const lineY=clip(y+dy)
  const title={id:id+'-type',text,start,duration,x,y:lineY,size,font,color:fill,
    portrait:{x:px,y:clip(py+dy*.5625),size:tall},
    keyframes:track([[0,{opacity:0,y:clip(lineY+move),size:Math.max(.01,size*zoom)}],
      [.24,{opacity:1,y:lineY,size}],[.83,{opacity:1}],[1,{opacity:0}]],duration)}
  return [art,title]
}

export function buildLibrary(cues){
  const motion=list(cues,1,128,'library cues').flatMap(instantiate)
  // Validate the complete batch, including title collisions and key budgets.
  applyMotion({edit:{clips:[],titles:[]}},motion)
  return {motion}
}
export function catalog(search=''){
  return designs.filter(d=>d.name.includes(search.toLowerCase())).map(({draw,...d})=>({
    ...d,example:{name:d.name,start:0,duration:d.duration,text:d.text}
  }))
}
export async function library(args){
  const [action='list',name,path]=args
  let out
  if(action==='list'&&args.length<=2) out=catalog(name)
  else if(action==='get'&&name&&args.length<=3){
    const options=path?json(path).value:{}
    if(!options||typeof options!=='object'||Array.isArray(options)||'name' in options) throw Error('Use a single options object without name')
    out=buildLibrary([{...options,name}])
  } else if(action==='build'&&args.length===2) out=buildLibrary(json(name).value)
  else throw Error('Use library list [SEARCH], library get NAME [OPTIONS.json] or library build CUES.json')
  console.log(JSON.stringify(out,null,2))
}
