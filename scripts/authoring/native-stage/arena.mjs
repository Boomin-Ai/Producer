// An authored field keeps collision and visible padding in the same coordinates.
// These are half extents in X/Z, full height in Y. All scripts emit intent only.
export function switchyardRules() {
  const half = [
    [0,15,.95,.65,2.25],[-6,16,1.7,.65,1.17],[6,16,1.7,.65,1.17],
    [-11,12,1.1,.85,2.15],[10,10,1.6,.68,1.2],[-3.7,10,.85,1.45,2.4],
    [4,9,.95,.95,2.4],[-8,4,.8,1.75,2],[1.5,3.8,1.7,.75,1.15],[11.6,2.8,.85,1.3,2.25]
  ]
  const cover = [...half,...half.map(([x,z,...tail])=>[-x,-z,...tail]),[0,0,1.05,1.05,2.55]]
    .map(([x,z,hx,hz,height])=>({x,z,hx,hz,height}))
  const jobs = [
    [.34,.55,2,.040],[.48,.18,-6,.028],[.39,.62,6,.043],
    [.31,.90,-9,.055],[.42,.82,12,.048]
  ]
  const roster = ['Kai','Ray','Lux','Finn','Mira','Cleo','Ash','Max','Jin','Beck'].map((name,i)=>{
    const [reaction,aggression,lane,spread]=jobs[i%5]
    return {name,reaction,aggression,lane:i<5?lane:-lane,spread}
  })
  return {format:'producer.arena/1',seed:27555,cover,roster}
}

export function arenaActors(){
  const names=['hands']
  for(const [prefix,count] of Object.entries({body:10,left:10,right:10,ball:36,spot:24}))
    for(let i=0;i<count;i++)names.push(prefix+i)
  return names
}
const inRange=(v,lo,hi)=>Number.isFinite(v)&&v>=lo&&v<=hi
export function validateArena(a){
  if(a?.format!=='producer.arena/1'||!Number.isInteger(a.seed)||!inRange(a.seed,1,2147483647))
    throw Error('Expected producer.arena/1 with a positive 31-bit seed')
  if(!Array.isArray(a.roster)||a.roster.length!==10||a.roster.some(p=>
    !p||typeof p.name!=='string'||!p.name.trim()||p.name.length>16||
    !inRange(p.reaction,.05,1.5)||!inRange(p.aggression,0,1)||
    !inRange(p.lane,-13,13)||!inRange(p.spread,0,.2)))
    throw Error('Use ten named player scripts with valid reaction, aggression, lane and spread')
  if(!Array.isArray(a.cover)||!a.cover.length||a.cover.length>48||a.cover.some(c=>
    !c||!inRange(c.x,-14,14)||!inRange(c.z,-20,20)||!inRange(c.hx,.08,8)||
    !inRange(c.hz,.08,8)||!inRange(c.height,.1,6)||Math.abs(c.x)+c.hx>14||Math.abs(c.z)+c.hz>20))
    throw Error('Place 1 to 48 valid cover boxes inside the play area, clear of the spawns')
}
export async function switchyard(match=switchyardRules()){
  validateArena(match)
  const {arenaWorld}=await import('./arena-art.mjs')
  const recipe=arenaWorld(match.cover)
  // The regular studio also needs a sensible staging position when no session
  // is attached. Local pivots are recovered by the player at binding time.
  for(const actor of recipe.actors){
    const id=/^(?:body|left|right)([0-9])$/.exec(actor.id)
    if(id){
      const i=Number(id[1]),sign=i<5?1:-1
      actor.position=[sign*[0,-6,6,-11,11][i%5],0,21*sign]
    }else actor.position=[0,-18,0]
  }
  recipe.camera=[
    {time:0,eye:[-9,5,24],target:[-1,1,11],fov:60},
    {time:6,eye:[8,8,20],target:[0,1,1],fov:58},
    {time:13,eye:[12,10,1],target:[0,1,0],fov:66},
    {time:20,eye:[1,3,-15],target:[0,1,-21],fov:67}]
  return {...recipe,id:'switchyard',title:'Switchyard',arena:match}
}
