import {validItemId} from './ids.mjs'
import {fields} from '../producer-story.mjs'
import properties from './native-properties.mjs'

const {graphBounds: limits, sceneProperties} = properties
const ops={time:[],sine:['cycles','phase'],keys:['keys','curve'],multiply:['a','b'],add:['a','b'],invert:['a']}
const curves=['linear','smooth','hold']
export const sceneGraphSchema={version:1,ops,curves,limits,sceneProperties,maxObjects:64,maxNodes:128,maxBindings:512,
  reflection:{input:'Video slot 0 or 1, exclusive with unlit object.input',strength:[0,1],spill:[0,1],
    usage:'strength controls projected reflection. Optional spill adds diffuse light from that same frame, default 0. Set strength to 0 for light alone.'},
  usage:'Use world on a composition cue. Bind earlier signals to object IDs, omit target for ambient and light. Time is seconds. Use set --timed to preserve a single full-length scene.'}
const check=(ok,field)=>{if(!ok)throw Error('Invalid geometry '+field)}
const range=(n,min,max)=>Number.isFinite(n)&&n>=min&&n<=max
const list=(v,min,max)=>Array.isArray(v)&&range(v.length,min,max)
const vec=(v,min,max,count=3)=>list(v,count,count)&&v.every(n=>range(n,min,max))
const slot=(i,count)=>Number.isInteger(i)&&i>=0&&i<count
function validateGraph(g,objects){
  fields(g,['version','duration','looping','nodes','bindings'],'graph')
  check(g.version===1&&range(g.duration,.01,600)&&[undefined,true,false].includes(g.looping),'graph version, duration or looping')
  check(list(g.nodes,1,128)&&list(g.bindings,1,512),'node or binding count')
  const seen=new Set(),writers=new Set()
  for(const n of g.nodes){
    check(validItemId(n.id)&&!seen.has(n.id)&&Object.hasOwn(ops,n.op),'node '+n.id)
    fields(n,['id','op',...ops[n.op]],'node '+n.id)
    for(const ref of ['a','b'])if(ops[n.op].includes(ref))
      check(seen.has(n[ref]),n.id+' needs an earlier node for '+ref)
    if(n.op==='sine')check(range(n.cycles,0,4096)&&(n.phase===undefined||range(n.phase,-1,1)),n.id+' sine')
    if(n.op==='keys'){
      check(list(n.keys,2,128)&&curves.includes(n.curve??'linear'),n.id+' curve')
      let last=-1
      for(const k of n.keys){
        fields(k,['seconds','value'],'graph key')
        check(range(k.seconds,0,g.duration)&&Math.fround(k.seconds)>last&&range(k.value,0,1),n.id+' key order or value')
        last=Math.fround(k.seconds)
      }
    }
    seen.add(n.id)
  }
  for(const b of g.bindings){
    fields(b,['signal','target','property','from','to'],'graph binding')
    check(seen.has(b.signal)&&Object.hasOwn(limits,b.property),'signal or property '+b.property)
    const scene=sceneProperties.includes(b.property)
    check(scene?b.target==null:objects.has(b.target),'target for '+b.property)
    const path=(b.target??'')+'.'+b.property
    check(!writers.has(path),'duplicate writer for '+path)
    writers.add(path)
    check(range(b.from,...limits[b.property])&&range(b.to,...limits[b.property]),path+' range')
  }
}
export function validateGeometry(w,count=0){
  fields(w,['objects','camera','portraitCamera','lightDirection','lightColor','ambient','cinematic','graph','environment'],'geometry')
  check(w.environment==null&&[undefined,true,false].includes(w.cinematic),'timeline profile')
  check(list(w.objects,1,64)&&range(count,0,2),'object or input count')
  const ids=new Set()
  for(const o of w.objects){
    fields(o,['id','mesh','position','rotation','scale','color','metallic','roughness','emission','engraving','tube','input','textureAspect','reflection'],'object')
    check(validItemId(o.id)&&!ids.has(o.id)&&['sphere','panel','torus','disc'].includes(o.mesh),'object '+o.id)
    ids.add(o.id)
    check(vec(o.position,-1000,1000)&&vec(o.rotation,-3600,3600)&&vec(o.scale,.001,1000),o.id+' transform')
    check(vec(o.color,0,1)&&range(o.metallic,0,1)&&range(o.roughness,.02,1)&&range(o.emission??0,0,2)
      &&range(o.tube??.04,.001,.8)&&vec(o.engraving??[0,0],0,256,2),o.id+' material')
    check((o.input==null||slot(o.input,count))&&(o.textureAspect==null||range(o.textureAspect,.05,20)),o.id+' source')
    if(o.reflection!=null){
      fields(o.reflection,['input','strength','spill'],'reflection')
      check(o.input==null&&slot(o.reflection.input,count)&&range(o.reflection.strength,0,1)
        &&(o.reflection.spill===undefined||range(o.reflection.spill,0,1)),o.id+' reflection')
    }
  }
  for(const path of [w.camera,...(w.portraitCamera==null?[]:[w.portraitCamera])]){
    check(list(path,2,32)&&path[0].seconds===0,'camera')
    let last=-1
    for(const key of path){
      fields(key,['seconds','eye','target','fov'],'camera key')
      check(range(key.seconds,0,600)&&Math.fround(key.seconds)-last>=Math.fround(.01)&&range(key.fov,12,110)
        &&vec(key.eye,-1000,1000)&&vec(key.target,-1000,1000)&&key.eye.some((v,i)=>Math.abs(v-key.target[i])>.001),'camera key')
      last=Math.fround(key.seconds)
    }
  }
  check(vec(w.lightColor,0,4)&&vec(w.ambient,0,1)&&vec(w.lightDirection,-1,1)&&w.lightDirection.some(v=>Math.abs(v)>.001),'lighting')
  if(w.graph!=null)validateGraph(w.graph,ids)
}
