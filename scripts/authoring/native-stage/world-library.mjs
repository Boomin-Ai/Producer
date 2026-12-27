// The library ships source geometry and animation, never native scripts,
// recorded cameras, user credentials or a compiled Studio directory.
import {readFile,writeFile} from 'node:fs/promises'
import {gunzipSync} from 'node:zlib'
export const examples=['new-york-elevated','summit','manhattan-after-dark','break-shot','break-shot-live','wheelhouse','switchyard']
export async function loadExample(id){
  if(!examples.includes(id))throw Error('Expected one of '+examples.join(', '))
  if(id==='switchyard')return (await import('./arena.mjs')).switchyard()
  if(id==='wheelhouse'){
    const {rideCourse,rideRows}=await import('./ride-course.mjs')
    return {...rideCourse(),ride:{rider:'rider',wheel:'wheel',rows:rideRows(),tunnel:{radius:5.52,centerHeight:1.48,clearance:.58}}}
  }
  const archive=await readFile(new URL('./worlds/'+id+'.world.json.gz',import.meta.url))
  const recipe=JSON.parse(gunzipSync(archive,{maxOutputLength:8*1024*1024}))
  if(recipe.id!==id||recipe.format!=='producer.world/1')throw Error('Invalid world reference')
  return recipe
}
export async function example(id,file){
  if(!id&&!file)return {examples}
  const value=await loadExample(id)
  if(file!==undefined)await writeFile(file,JSON.stringify(value)+'\n',{flag:'wx'})
  return {id,title:value.title,duration:value.duration,actors:(value.actors??[]).map(a=>a.id),
    materials:Object.keys(value.materials??{}),nodes:value.nodes.length,camera:value.camera,file}
}
