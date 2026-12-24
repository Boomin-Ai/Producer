import {gimbal} from './library/gimbal.mjs'
import {worldExample} from './world.mjs'
// Only load reviewed examples shipped with Producer. Never resolve user paths.
import {readFileSync} from 'node:fs'
import {resonance} from './library/resonance.mjs'
import {undertow} from './library/undertow.mjs'
import {applyMotion} from './motion.mjs'
import {pressure,pressureLive,firstLight} from './library/pressure.mjs'
import {setDesign} from './set.mjs'
const timelines=['pressure','first-light','hot-wax','pulse','undertow','in-flow','the-machine','stop-scrolling','observatory','gimbal']
const sets=new Map([['pressure-live',pressureLive],['world',worldExample],['resonance',resonance],['undertow-live',undertow]])
for(const name of ['frequency','after-hours','bloom','monolith','liquid-gold']){
  sets.set(name,()=>JSON.parse(readFileSync(new URL('./library/worlds/'+name+'.json',import.meta.url))))
}
sets.set('gimbal-live',()=>{
  const {fps,motion}=gimbal('host')
  const {edit}=applyMotion({edit:{name:'Gimbal',fps,titles:[],clips:[],assets:{host:{video:true}}}},motion)
  return setDesign(edit,'gimbal-live',{timed:true,sources:['camera']})
})
function load(name){
  if(name==='gimbal')return gimbal()
  if(name==='pressure')return pressure()
  if(name==='first-light')return firstLight()
  if(!timelines.includes(name))throw Error('Unknown timeline reference')
  return JSON.parse(readFileSync(new URL('./library/references/'+name+'.json',import.meta.url)))
}
for(const name of ['in-flow','the-machine','stop-scrolling']){
  sets.set(name+'-live',()=>{
    const {fps,motion}=load(name)
    const {edit}=applyMotion({edit:{name:name.replaceAll('-',' ').toUpperCase(),fps,titles:[],clips:[]}},motion)
    return setDesign(edit,name+'-live')
  })
}
export function reference(name='list',cue){
  if(cue!==undefined&&!timelines.includes(name))throw Error('Select a timeline before choosing a cue')
  if(name==='list')return {timelines:timelines.map(id=>{
    const {fps,cuts,motion}=load(id)
    return {id,fps,cuts:cuts.length,cues:motion.map(c=>c.id)}
  }),sets:[...sets.keys()]}
  if(sets.has(name))return sets.get(name)()
  const r=load(name)
  if(cue!==undefined){
    r.motion=r.motion.filter(c=>c.id===cue)
    if(!r.motion.length)throw Error('Unknown reference cue')
  }
  return r
}
