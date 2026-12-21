import {resonance} from './library/resonance.mjs'
import {fields,list} from '../producer-story.mjs'

const layerBounds={
  kind:[1,7,true], count:[1,800,true], seed:[0,999,true],
  x:[-6,6], y:[-6,6], z:[-6,3], scale:[.02,5], roughness:[0,1],
  spread:[0,6], twist:[-10,10], speed:[-5,5], glow:[0,4],
  signal:[0,7,true], amount:[0,4], target:[0,9,true]
}
const keyBounds={time:[0,600],x:[-3,3],y:[-2,2],z:[3,9],fov:[35,80]}
function range(path,value,[min,max,integer]){
  if(!(integer?Number.isInteger(value):Number.isFinite(value))||value<min||value>max)
    throw Error(path+' requires '+(integer?'an integer':'a number')+' in '+min+'…'+max)
}
function rgb(path,value){
  list(value,3,3,path).forEach(channel=>range(path,channel,[0,1]))
}
export function validateWorld(world){
  fields(world,['background','layers','path','clock'],'world')
  if('clock' in world && !['live','timeline'].includes(world.clock))throw Error('Expected live or timeline clock')
  rgb('world.background',world.background)
  for(const [i,layer] of list(world.layers,1,7,'world.layers').entries()){
    const path='world.layers['+i+']'
    fields(layer,[...Object.keys(layerBounds),'color'],path)
    rgb(path+'.color',layer.color)
    for(const [k,b] of Object.entries(layerBounds))
      if(k!=='target'||k in layer) range(path+'.'+k,layer[k],b)
  }
  if(world.path!==undefined){
    let previous=0
    for(const [i,key] of list(world.path,2,16,'world.path').entries()){
      const path='world.path['+i+']'
      fields(key,Object.keys(keyBounds),path)
      for(const [k,b] of Object.entries(keyBounds))range(path+'.'+k,key[k],b)
      if(i===0?key.time!==0:key.time<=previous)throw Error('Start at zero and increase camera key times')
      previous=key.time
    }
  }
}

export function worldExample(){
  const design=resonance()
  design.id='sample-world'
  design.looks=[design.looks[0]]
  design.looks[0].id='host'
  design.controller.fields.title.input.default=design.looks[0].layers[1].content.value='ON STAGE'
  design.resonance.world={
    background:[.04,.05,.08],
    layers:[{kind:7,count:180,seed:71,x:0,y:0,z:0,scale:1,color:[.36,.75,1],
      roughness:.2,spread:1,twist:.4,speed:.7,glow:.6,signal:1,amount:1.3,target:8}],
    path:[{time:0,x:0,y:0,z:5,fov:50},{time:8,x:.35,y:.1,z:4.8,fov:50},{time:16,x:0,y:0,z:5,fov:50}]
  }
  return design
}
