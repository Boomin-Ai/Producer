// Six physical positions recalled from the desk, plus travelling marks
// that keep a grazing lens clear of the glass and the front of the die.
import {views} from './five.mjs'
const camera=(eye,target,fov)=>({eye,target,fov})
const marks={
  ribs:camera([-.98,.942,.066],[-.48,1.006,-.44],27),
  slide:camera([-.754,1.04,.05],[-.133,.968,-.43],32),
  edge:camera([-.34,1.196,.32],[.14,.964,0],31),
  corner:camera([-.46,1.12,.48],[-.246,.94,0],33),
  lift:camera([-.52,1.42,1.16],[.035,.65,0],40),
  front:views[0],east:views[2],west:views[1],bridge:views[3],low:views[4],high:views[5],
  far:camera([.09,.25,3.86],[0,-.07,0],41),
  bank:camera([1.86,.42,2.73],[.1,0,0],52),
  cove:camera([.62,1.015,.092],[.01,1.013,-.46],33),
  rail:camera([.51,1.13,.51],[.04,.982,0],38)
}
export const musicViews=[marks.front,marks.ribs,marks.edge,marks.corner,marks.west,marks.far]
const cuts=[
  // Camera, intensity, hue (one full turn), iris. Times are local frame
  // numbers of the reference edit. Rebuilding scales them to the new cut.
  [[0,'ribs',.55,.01,0],[24,'slide',1.04,.16,0],[39,'edge',.92,.29,0],
   [53,'lift',.72,.23,0],[66,'front',1.06,.065,1],[81,'front',.86,.065,1],[89,'front',.45,.09,0]],
  [[0,'far',1.38,.35,0],[18,'west',.93,.25,.61],[44,'west',.89,.24,.61],
   [57,'front',1.1,.345,1],[87,'front',.76,.38,1],[110,'low',1.12,.5,1],
   [139,'high',.81,.63,1],[163,'east',.99,.66,.1],[177,'bank',.72,.69,0]],
  [[0,'low',1.18,.69,0],[22,'front',.95,.756,1],[48,'front',.75,.756,1],
   [66,'bank',1.17,.827,1],[88,'bridge',.89,.96,.76],[109,'lift',.83,.81,0],
   [128,'rail',.89,.64,0],[148,'cove',.99,.48,0],[166,'slide',1.04,.36,0],[177,'corner',.69,.18,0]],
  [[0,'corner',1.28,.16,0],[21,'lift',.75,.14,.2],[40,'east',.97,.086,1],
   [67,'front',1.02,.033,1],[96,'front',.78,.024,1],[119,'west',1.22,.19,1],
   [141,'low',.78,.37,1],[165,'east',1.19,.6,1],[177,'high',.63,.68,0]],
  [[0,'west',1.2,.74,0],[14,'front',1,.87,1],[41,'front',.97,.96,1],
   [59,'bridge',.85,.79,.87],[72,'front',1.23,.55,0],[86,'far',.67,.32,0]]
]
export function lightRun(i,duration,layout){
  if(!cuts[i]||duration<30)throw Error('Invalid concert section')
  const cues={},schedule={}
  // Hold each exit for the last six frames. A last-frame layout update
  // would compete with the next segment take on the render queue.
  const last=duration-6
  for(const [at,shot,key,color,reveal] of cuts[i]) {
    const frame=Math.round(at*last/cuts[i].at(-1)[0])
    const ms=Math.round(frame*1000/30)
    schedule[frame]=ms
    cues[ms]={layout,camera:structuredClone(marks[shot]),stageLook:[key,color,reveal,i+1],
      fields:{},visible:{},zoom:[1,1],pan:[0,0]}
  }
  return {cues,schedule}
}
