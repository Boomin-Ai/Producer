// Inspect recipes in portable authoring tests. Only the native compiler writes
// output graphs. Keep preview substitution independent for parity assertions.
import {makeScene} from './graph.mjs'
export {shots,defaults} from './graph.mjs'

export default function preview({portrait=false,segment='mint',...recipe}={}){
  const scene=makeScene({...recipe,looks:[segment]})
  const view=scene.views[segment]
  const value=path=>{
    const [id,key]=path.split('.')
    const v=view.overrides[path]??scene.objects[id].properties[key]
    return v[portrait?'vertical':'landscape']??v
  }
  const stages=new Map()
  function add(id){
    if(stages.has(id))return
    const {inputs,render}=scene.objects[id]
    const wires=view.inputs[id]??inputs
    for(const wire of wires)if(wire.kind==='pass')add(wire.id)
    const body=render.shader.replace(/\{\{([^}]+)\}\}/g,(_,path)=>{
      const item=value(path)
      if(Array.isArray(item))return 'vec'+item.length+'<f32>('+item.map(n=>n.toFixed(6)).join(',')+')'
      return typeof item==='number'?'('+item.toFixed(6)+')':String(item)
    })
    stages.set(id,{id,body,inputs:wires.map(i=>i.id??i.asset??i),params:Array.from({length:4},(_,i)=>render.params[i]?value(render.params[i]):0)})
  }
  add(view.output)
  return Array.from(stages.values())
}
