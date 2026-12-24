// Sparse director's marks. Each interval is one eased orbit in Producer,
// including the lens change. Positions are physical viewpoints shared by
// both outputs. Keep the first two marks outside the host's left edge.
const shot = (eye,target,fov) => ({eye,target,fov})
const glass = shot([-1.22,.752,.084],[-.84,.925,-.44],26)
const crest = shot([-.805,1.111,.072],[-.235,.975,-.43],36)
const shoulder = shot([-.646,1.30,.58],[-.245,.979,-.045],45)
const loft = shot([-.946,1.18,2.39],[-.08,.23,.05],47)
const home = shot([0,0,3],[0,0,0],40)
const left = shot([-1.14,.43,3.1],[-.06,.045,.04],43)
const foot = shot([-.85,-.40,3.04],[-.03,.026,0],43)
const rail = shot([1.19,-.29,3.02],[.075,.035,0],42)
const right = shot([1.33,.61,3.15],[.06,.022,0],42)
const host = shot([.35,.23,2.98],[.044,.026,0],40.75)
const rise = shot([.79,1.48,1.86],[.07,.53,0],48)
const cove = shot([1.07,1.187,.32],[.52,1.047,-.145],39)
const descend = shot([1.14,1.19,2.35],[.02,.311,0],47)
const floor = shot([.11,-.455,3.08],[.021,-.045,0],42)
const dial = shot([-.64,.16,2.96],[-.067,-.015,.04],41)
const sweep = shot([1.41,.215,3.01],[.056,.015,0],45)
const crane = shot([.49,1.025,3.31],[.018,-.025,0],43)
const wide = shot([0,.145,3.74],[0,-.04,0],40)
export const walkViews = [home,glass,crest,shoulder,host,wide]

// Pose, key, spectral hue and iris. Share each boundary object so only the
// hidden plate changes when the show advances. Hue is continuous, never
// interpolated straight across the 1 → 0 wrap.
const boundaries = [
  [glass,.91,.022,0], [left,.98,.186,0], [rail,1.04,.36,0],
  [cove,1.02,.596,0], [sweep,.99,.825,0], [wide,1.03,.065,0]
]
// Beat positions within the five phrases of the 32-bar arrangement.
// The arrival of the lens and the musical accent share a frame.
const phrases = [
  [[8,crest,1.10,.103,0],[12,shoulder,.97,.145,0],[16,loft,1.02,.184,0],[20,left,1.11,.199,1]],
  [[4,foot,1.13,.243,1],[16,home,1.02,.304,1]],
  [[4,right,1.08,.403,1],[16,host,1.01,.487,1],[24,rise,1.11,.547,0]],
  [[4,descend,1.08,.63,0],[8,dial,1.08,.666,1],[16,floor,1.015,.75,1]],
  [[4,crane,1.11,.886,1],[12,home,1.05,.64,1],[20,host,.98,.27,0]]
]
const beats = [24,24,32,24,24]

export function walkRun(index,duration,layout,music) {
  const {breaks,bpm,phase=0} = music
  if(!phrases[index] || duration!==breaks[index+1]-breaks[index] || duration<30)
    throw Error('Invalid walkthrough phrase')
  const start = breaks[index], last=duration-6
  const beat = 1800/bpm
  const first = Math.round((start-30*phase)/beat)
  const schedule={}, cues={}
  function add(frame,[camera,key,hue,iris]){
    if(frame<0||frame>last||frame in schedule)throw Error('Overlapping walkthrough marks')
    const ms=Math.round(frame*1000/30)
    schedule[frame]=ms
    cues[ms]={layout,camera:structuredClone(camera),stageLook:[key,hue,iris,index+1],
      fields:{},visible:{},zoom:[1,1],pan:[0,0]}
  }
  add(0,boundaries[index])
  for(const [where,...mark] of phrases[index]){
    const beatIndex = first+where
    const snapped = Math.round(phase*30+beatIndex*beat)-start
    // Preserve a usable edit if the supplied section is shorter than the phrase.
    const desired = Math.round(where/beats[index]*last)
    add(Math.abs(duration-beats[index]*beat)<beat/2 ? snapped : desired,mark)
  }
  add(last,boundaries[index+1])
  return {cues,schedule}
}
