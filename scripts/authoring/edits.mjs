import {validItemId} from './ids.mjs'
// Positions and durations are integer timeline frames. Source offsets and
// transform keyframes are in source frames, even on a split or trimmed clip.
export const editExamples = [
  {op:'grade',id:'host',exposure:0.25,contrast:0.08,saturation:0.06,warmth:0,tint:0},
  {op:'select',id:'host',fromWord:0,untilWord:12,gap:15,pad:2},
  {op:'move',id:'host',start:60,lane:2},
  {op:'trim',id:'host',start:64,duration:48,sourceIn:4},
  {op:'split',id:'host',at:90,right:'host-tail'},
  {op:'reframe',id:'host',view:'portrait',crop:{x:0.2,y:0,w:0.6,h:1}},
  {op:'fade',id:'music',fadeIn:0,fadeOut:12},
  {op:'gain',id:'music',db:-8},
  {op:'duck',id:'music',voiceLane:-2,amountDb:10,ramp:6},
  {op:'captions',lane:-2,prefix:'speech',words:4},
]
function check(ok, msg) { if (!ok) throw new Error(msg) }
const frame = x => Number.isSafeInteger(x) && x >= 0
const lane = n => Number.isInteger(n) && n !== 0 && Math.abs(n) <= 8
const end = c => c.start + c.duration
const between = (x,a,b) => Number.isFinite(x) && x >= a && x <= b
function newId(e,id) {
  check(validItemId(id) &&
    ![...e.clips,...e.titles].some(c => c.id === id), 'Invalid or duplicate ID')
  return id
}
function speech(e,n) {
  check(lane(n),'Invalid speech lane')
  const solo = Object.values(e.lanes).some(l => l.solo)
  const l = e.lanes[n]
  check(!l?.muted && (!solo || l?.solo),'Voice lane is inaudible')
  const clips = e.clips.filter(c => c.lane === n && !c.muted && e.assets[c.asset].audio)
  check(clips.length,'No audible voice clips')
  return clips.sort((a,b) => a.start-b.start)
}
function captions(e,{lane:n,prefix='speech',words=4}) {
  check(typeof prefix === 'string' && Number.isInteger(words) && between(words,1,12),'Invalid caption options')
  let count = 0
  for (const c of speech(e,n)) {
    const offset = c.start-c.sourceIn
    const spans = (e.assets[c.asset].words ?? []).map(w => ({
      text:w.text,start:Math.max(c.start,w.start+offset),end:Math.min(end(c),w.end+offset)
    })).filter(w => w.end>w.start)
    for(let i=0;i<spans.length;) {
      const part = [spans[i++]]
      while(i<spans.length && part.length<words && spans[i].start-part.at(-1).end < e.fps/2)
        part.push(spans[i++])
      const start = part[0].start
      const text = part.map(w=>w.text).join(' ')
      check(text.trim() && Buffer.byteLength(text)<=512 && !/[\x00-\x1f]/u.test(text),'Invalid caption text')
      e.titles.push({id:newId(e,prefix+'-'+(++count)),kind:'caption',text,start,
        duration:Math.max(...part.map(w=>w.end))-start,x:0.5,y:0.8,size:0.05,
        background:true,color:'#FFFFFF',style:{font:'bold',align:'center'}})
    }
  }
  check(count,'No transcript in selected range')
}
function duck(e,c,{voiceLane,amountDb=10,ramp=6}) {
  check(voiceLane!==c.lane && frame(ramp) && ramp>0 && between(amountDb,0,96),'Invalid duck settings')
  const zones=[]
  for(const v of speech(e,voiceLane)) {
    const a=Math.max(v.start,c.start), b=Math.min(end(v),end(c))-1
    if(a>b) continue
    const prev=zones.at(-1)
    if(prev && a-prev[1]<=2*ramp) prev[1]=Math.max(prev[1],b)
    else zones.push([a,b])
  }
  check(zones.length,'Voice does not overlap music')
  const keys=(c.transform??={}).keys??=[]
  const low=Math.max(-96,c.gainDb-amountDb)
  for(const [a,b] of zones) {
    for(const [t,value] of [[a-ramp,c.gainDb],[a,low],[b,low],[b+ramp,c.gainDb]]) {
      if(t<c.start || t>=end(c)) continue
      const at=t-c.start+c.sourceIn
      if(keys.some(k=>k.property==='gainDb' && k.at===at)) continue
      keys.push({at,property:'gainDb',value,easing:'linear'})
    }
  }
  check(keys.length<=64,'Too many duck keys, split music first')
}
function validate(e) {
  const last=new Map()
  for(const c of [...e.clips].sort((a,b)=>a.start-b.start)) {
    const a=e.assets[c.asset],prev=last.get(c.lane)
    check(lane(c.lane) && (c.lane>0 || a.audio),'Incompatible lane')
    check([c.start,c.duration,c.sourceIn].every(frame) && c.duration>0 &&
      end(c)<=86400*e.fps && c.sourceIn+c.duration<=a.frames,'Invalid media range on '+c.id)
    check(c.fadeIn+c.fadeOut<=c.duration && c.videoIn+c.videoOut<=c.duration,'Shorten fades on '+c.id)
    check(!prev || end(prev)<=c.start,'Lane overlap on '+c.id)
    check(!prev || c.lane<0 || a.video===e.assets[prev.asset].video,'Incompatible lane media')
    last.set(c.lane,c)
  }
}
export function applyEdits(project,ops) {
  check(Array.isArray(ops),'Expected operations array')
  const e=structuredClone(project.edit)
  const unlocked=n=>check(lane(n) && !e.lanes[n]?.locked,'Invalid or locked lane '+n)
  for(const o of ops) {
    const example=editExamples.find(v=>v.op===o.op)
    check(example && Object.keys(o).every(k=>Object.hasOwn(example,k)),'Unknown operation or field')
    if(o.op==='captions'){captions(e,o); continue}
    const c=e.clips.find(v=>v.id===o.id)
    check(c,'Missing clip '+o.id)
    unlocked(c.lane)
    const a=e.assets[c.asset]
    if(o.op==='grade'){
      check(c.lane>0 && a.video,'Grade requires video')
      const {op,id,...values}=o
      check(Object.keys(values).length,'Empty grade')
      for(const [k,v] of Object.entries(values)){
        const limit=k==='exposure'?4:1
        check(between(v,-limit,limit),'Invalid grade '+k)
      }
      c.grade={...c.grade,...values}
    } else if(o.op==='select'){
      // First-pass A-roll only. Leave other lanes anchored and avoid tearing
      // synchronized groups, captions and transitions apart.
      check(!e.groups?.some(g=>g.includes(c.id)) && !e.clips.some(v=>v.lane===c.lane && v.transition)
        && !e.titles.some(t=>t.kind==='caption' && t.start<end(c) && end(t)>c.start),'Select takes before grouping or captioning')
      const words=(a.words??[]).filter(w=>w.end>c.sourceIn && w.start<c.sourceIn+c.duration)
      const {fromWord=0,untilWord=words.length,gap=e.fps,pad=2}=o
      check([fromWord,untilWord,gap,pad].every(frame) && fromWord<untilWord && untilWord<=words.length && gap>2*pad,'Invalid transcript range')
      const ranges=[]
      for(const w of words.slice(fromWord,untilWord)){
        const last=ranges.at(-1)
        if(last && w.start-last.end<gap) last.end=Math.max(w.end,last.end)
        else ranges.push({start:w.start,end:w.end})
      }
      check(ranges.length+e.clips.length<=4097,'Too many cuts')
      const cuts=ranges.map(({start,end},i)=>{
        const sourceIn=Math.max(c.sourceIn,start-pad)
        const duration=Math.min(c.sourceIn+c.duration,end+pad)-sourceIn
        return {...structuredClone(c),id:i?newId(e,c.id+'-take-'+i):c.id,sourceIn,duration,
          fadeIn:i?0:c.fadeIn,fadeOut:i===ranges.length-1?c.fadeOut:0,
          videoIn:i?0:c.videoIn,videoOut:i===ranges.length-1?c.videoOut:0}
      })
      let cursor=c.start
      for(const cut of cuts){cut.start=cursor;cursor+=cut.duration}
      e.clips.splice(e.clips.indexOf(c),1,...cuts)
    } else if(['trim','move','split'].includes(o.op)) {
      check(!e.clips.some(v=>v.transition && (v.lane===c.lane || v.lane===o.lane)),'Remove transitions before retiming')
      if(o.op==='split') {
        check(frame(o.at) && o.at>c.start && o.at<end(c),'Split outside clip')
        const right=structuredClone(c)
        right.id=newId(e,o.right)
        right.start=o.at
        right.duration=end(c)-o.at
        right.sourceIn+=o.at-c.start
        right.fadeIn=right.videoIn=c.fadeOut=c.videoOut=0
        c.duration=o.at-c.start
        if(right.transform?.animation) {
          delete right.transform.animation.enter
          delete c.transform.animation.exit
        }
        e.clips.push(right)
        e.groups?.find(g=>g.includes(c.id))?.push(right.id)
      } else {
        check(frame(o.start),'Invalid start')
        if(o.op==='trim') {
          c.sourceIn=o.sourceIn===undefined ? c.sourceIn+o.start-c.start : o.sourceIn
          c.duration=o.duration
        } else if(o.lane!==undefined) {
          unlocked(o.lane)
          check((o.lane>0)===(c.lane>0),'Cannot switch lane type')
          c.lane=o.lane
        }
        c.start=o.start
      }
    } else if(o.op==='fade'){
      check(a.audio && frame(o.fadeIn) && frame(o.fadeOut),'Invalid fades')
      c.fadeIn=o.fadeIn; c.fadeOut=o.fadeOut
    } else if(o.op==='reframe') {
      const {x,y,w,h}=o.crop
      check(c.lane>0 && a.video && ['portrait','landscape'].includes(o.view) &&
        between(x,0,0.99) && between(y,0,0.99) && between(w,0.01,1) &&
        between(h,0.01,1) && x+w<=1 && y+h<=1,'Invalid crop')
      c[o.view==='portrait'?'portrait':'crop']={x,y,w,h}
    } else {
      check(a.audio && !c.transform?.keys?.some(k=>k.property==='gainDb'),'Needs audio without existing automation')
      if(o.op==='gain'){
        check(between(o.db,-96,24),'Invalid gain')
        c.gainDb=o.db
      } else duck(e,c,o)
    }
  }
  validate(e)
  project.edit=e
  return project
}
