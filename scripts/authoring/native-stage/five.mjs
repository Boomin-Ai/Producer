// A Show is a schedule of shots of one Set. Every block uses the same
// linked lens pair, physical camera, material inputs and graph instance.
export const segments = [
  ['opening-bell','Opening Bell'],
  ['q-and-a','Q&A'],
  ['guest','Guest'],
  ['brand-review','Brand Review'],
  ['the-rant','The Rant']
]
export const seconds = 12
const pose = (eye,target,fov)=>({eye,target,fov})
export const views = {
  0:pose([0,0,3],[0,0,0],40),
  1:pose([-1.43,.29,2.9],[-.035,.04,0],47),
  2:pose([1.48,-.065,2.92],[.035,.01,0],47),
  3:pose([.16,.79,3.1],[0,-.02,0],45),
  4:pose([-.74,-.31,2.99],[-.065,.035,0],43),
  5:pose([.83,.42,2.93],[.07,.04,0],44)
}
// Enter, reveal, settle, exit. Endpoints match across the five splices.
// The iris opens over 27 frames while the lens is settling.
const blocking = [
  [3,1,4,0,2],
  [2,5,0,1,4],
  [4,1,3,5,0],
  [0,2,5,1,3],
  [3,4,0,2,3]
]
const washes = [0,.23,.48,.79,1]
export function direct(index,fps,duration,layout) {
  if(fps!==30 || duration!==seconds*fps || !blocking[index])
    throw Error('Expected one 12-second, 30 fps AIC segment')
  const [enter,move,hero,exit,land]=blocking[index]
  const tint=washes[index], next=washes[(index+1)%washes.length]
  const card=index+1
  const cues={},schedule={}
  function key(frame,shot,keyLight,color,reveal) {
    if(frame>=duration || frame in schedule) throw Error('Invalid camera mark')
    const ms=Math.round(frame*1000/fps)
    schedule[frame]=ms
    cues[ms]={
      layout,camera:structuredClone(views[shot]),
      stageLook:[keyLight,color,reveal,card],
      fields:{},visible:{},zoom:[1,1],pan:[0,0]
    }
  }
  key(0,enter,.66,tint,0)
  key(48,move,1.15,tint,0)
  if(index===1) {
    // Read the invitation first. The individual seat then swings forward.
    key(75,move,1.78,tint,.61)
    key(120,move,1.35,tint,.61)
    key(149,hero,1.55,tint,1)
  } else {
    key(75,move,1.78,tint,1)
  }
  key(165,hero,1.13,tint,1)
  key(235,hero,1.32,tint,1)
  key(282,exit,1.65,tint,1)
  key(312,exit,.89,tint,0)
  key(354,land,.66,next,0)
  return {cues,schedule}
}
