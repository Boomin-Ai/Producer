import {randomUUID} from 'node:crypto'
import {validateGeometry} from './scene-graph.mjs'
import {validateWorld} from './world.mjs'
// Build a standalone native set through the same design compiler as the editor.
import {execFileSync} from 'node:child_process'
import {mkdirSync, renameSync, rmdirSync, writeFileSync, readFileSync} from 'node:fs'
import {join,isAbsolute,resolve} from 'node:path'
import {source} from '../producer-story.mjs'
import {resonance} from './library/resonance.mjs'
import {undertow} from './library/undertow.mjs'
import {stage} from './delivery.mjs'

const ink=(color,opacity=1)=>({color,opacity})
const short=(value,n)=>{
  const chars=[...value.replace(/\s+/g,' ').trim()]
  if(chars.length<=n)return chars.join('')
  const end=chars.slice(0,n+1).lastIndexOf(' ')
  return end>0?chars.slice(0,end).join(''):chars.slice(0,n-1).join('')+'…'
}
const solid=color=>({fill:{kind:'solid',ink:ink(color)}})
const layer=(id,landscape,vertical,style,content={kind:'group'})=>({id,landscape,vertical,content,style})
const label=(id,value,w,t,color,fontSize,align='left')=>
  layer(id,w,t,{text:{fontSize,weight:700,align,ink:ink(color)}},{kind:'text',value})
const all=[0,0,1,1]
const input=(id,source,w,t,edge)=>layer(id,w,t,
  {radius:22,border:{width:2,ink:ink(edge,.75)}},{kind:'source',source,fit:'cover'})

export function setDesign(edit,id='motion-live',{timed=false,sources=[]}={}){
  if(!/^[a-z][a-z0-9-]{0,63}$/.test(id)||['constructor','prototype'].includes(id))throw Error('Invalid set ID')
  const titles=[...edit.titles??[]].sort((a,b)=>a.start-b.start)
  let frame=0,scene,geometryCue
  const concurrent=[]
  const layers=titles.filter(t=>t.style?.motion?.composition)
  const cues=layers.map(t=>{
    const cue=structuredClone(t),m=cue.style.motion
    if(!timed && (m.world||m.inputs?.length))throw Error('Set badges need shapes without world or media bindings. Use --timed for a single geometry scene.')
    if(timed){
      for(let i=concurrent.length-1;i>=0;i--)if(concurrent[i].end<=t.start)concurrent.splice(i,1)
      concurrent.push({end:t.start+t.duration,count:m.composition.layers.length})
      if(concurrent.reduce((sum,v)=>sum+v.count,0)>16)throw Error('Timed set exceeds 16 simultaneous layers at frame '+t.start)
    }
    if(m.world){
      if(scene)throw Error('Use one geometry cue per set with optional 2D layers')
      geometryCue=t.id
      if(sources.length!==(m.inputs??[]).length||sources.some(s=>!['camera','rtc-guest','screen'].includes(s)))
        throw Error('Use --sources= with one live role per video input, in slot order')
      scene=m.world
      validateGeometry(scene,sources.length)
      if(sources.some((_,i)=>!scene.objects.some(o=>o.input===i||o.reflection?.input===i)))
        throw Error('Remove unused geometry video inputs')
      // Only portable geometry and role names cross the package boundary.
      delete m.world
      delete m.inputs
    }else if(m.inputs?.length)throw Error('Media bindings require a geometry scene')
    if(!timed)cue.start=frame
    frame=cue.start+cue.duration
    return cue
  })
  if(!scene&&sources.length)throw Error('Live roles require a geometry scene')
  if(!cues.length||cues.length>64)throw Error('Choose 1–64 native Motion compositions for the set')
  const duration=[...titles,...edit.clips??[]].reduce((n,t)=>Math.max(n,t.start+t.duration),
    edit.showRun?.segments.reduce((n,b)=>n+b.duration,0)??0)
  const palette=cues.flatMap(t=>t.style.motion.composition.layers.flatMap(l=>[l.color,l.accent]))
  const accent=palette.find(c=>{
    if(!/^#[0-9a-f]{6}$/i.test(c))return false
    const v=c.slice(1).match(/../g).map(x=>parseInt(x,16))
    return Math.max(...v)>180&&Math.max(...v)-Math.min(...v)>70
  })??'#AFFF51'
  const title=short(edit.name,24)
  const copy=titles.filter(t=>!t.style?.motion&&t.kind==='title')
  // Keep opening titles together without leaking the start of the next scene.
  const opening=copy.filter(t=>t.start<copy[0].start+(copy[0].duration??1)).map(t=>t.text)
  let topic=short(opening[0]||title,36)
  for(const line of opening.slice(1)){
    const joined=topic+' · '+line.replace(/\s+/g,' ').trim()
    if([...joined].length>36)break
    topic=joined
  }
  const look=(id,mode,cameras)=>({id,layers:[
    layer('floor',all,all,{fill:{kind:'linear',from:ink('#0A0A11'),to:ink('#20212B'),angle:118},grain:.025}),
    layer('echo',all,all,{fill:{kind:'contours',ink:ink(accent,.14),width:1.4,period:12}}),
    layer('mark',[0,0,1/6,1/6],[0,0,1/6,1/6],solid('#101016')),
    layer('rail',[1/6,0,.003,1/6],[1/6,0,.006,1/6],solid(accent)),
    label('title',title,[.192,.02,.56,.123],[.21,.019,.76,.085],'#F7F7FF',44),
    label('mode',mode,[.75,.02,.214,.123],[.21,.09,.74,.045],accent,24,'right'),
    ...cameras,
    layer('rule',[.035,.897,.93,.003],[.035,.902,.93,.002],solid(accent)),
    label('topic',topic,[.035,.906,.93,.081],[.035,.91,.93,.068],'#F7F7FF',32)
  ]})
  const host=input('host','camera',[.035,.194,.93,.67],[.035,.19,.93,.69],accent)
  const looks=[
    look('conversation','01   /   CONVERSATION',[
      input('host','camera',[.035,.194,.457,.67],[.035,.19,.93,.337],accent),
      input('guest','rtc-guest',[.508,.194,.457,.67],[.035,.543,.93,.337],'#D4D3DF')
    ]),
    look('host','02   /   SOLO',[host]),
    {id:'headline',layers:[
      layer('floor',all,all,{fill:{kind:'linear',from:ink('#181823'),to:ink('#0C0C13'),angle:118},grain:.025}),
      layer('mark',[0,0,.5,.5],[0,0,.5,.5],solid('#101016')),
      layer('line',[0,.50,.50,.007],[0,.50,.50,.004],solid(accent)),
      input('host','camera',[.518,.03,.465,.94],[.52,.015,.46,.493],accent),
      label('mode','04   /   IN FOCUS',[.032,.57,.43,.05],[.04,.555,.92,.062],accent,24),
      label('title',title,[.032,.623,.437,.164],[.04,.625,.92,.12],'#F7F7FF',42),
      label('topic',topic,[.032,.80,.44,.14],[.04,.762,.92,.11],'#C4C5D6',28)
    ]},
    look('showcase','03   /   SCREEN',[
      input('share','screen',[.035,.194,.68,.67],[.035,.19,.93,.38],'#D4D3DF'),
      input('host','camera',[.73,.194,.235,.67],[.035,.585,.93,.295],accent)
    ])
  ]
  if(scene)looks.unshift({id:'stage',material:'display',layers:[]})
  // Source values must agree in every look for a single shared text field.
  const field=(label,path,value)=>({label,input:{kind:'text',default:value},bindings:[{path,property:'text'}]})
  return {op:'authorSet',id,looks,
    ...(scene?{materials:{display:{kind:'dimensionalDisplay',clock:'timeline',sources:[...sources],scene}}}:{}),
    motionBadge:{fps:edit.fps,cues,heroLook:'headline',...(timed?{timed:true,duration}:{}),...(scene?{fullLook:'stage',geometryCue}:{})},
    controller:{fields:{title:field('Show title','title',title),topic:field('Topic','topic',topic)},
      sections:[{id:'copy',label:'Show copy',controls:['title','topic']}]}}
}

function native(room,...args) {
  const app=process.env.PRODUCER_DEV_BINARY
  if(!app||!isAbsolute(app))throw Error('Set PRODUCER_DEV_BINARY to the absolute path of the new Dev executable')
  const env={...process.env,PRODUCER_NATIVE_ROOM_HOME:room,PRODUCER_NO_AUTO_CAPTURE:'1',PRODUCER_NO_AUTO_MICROPHONE:'1'}
  for(const key of ['PRODUCER_AGENT_ROOM','PRODUCER_DEV_MOTION_BENCH','PRODUCER_DEV_CHECK_CAMERAS'])delete env[key]
  return execFileSync(app,args,{env,timeout:args[0]==='--benchmark-motion-set'&&['--live','--live-record'].includes(args[3])?180000:90000,encoding:'utf8'}).trim()
}
const save=(file,value)=>writeFileSync(file,JSON.stringify(value,null,2)+'\n',{flag:'wx',mode:0o600})
export function compileScene(design,id){
    if(design?.op!=='authorSet'||!(design.motionScene||design.resonance||design.motionBadge))throw Error('Expected authorSet with a motionScene or resonance')
    if(design.resonance?.world!==undefined)validateWorld(design.resonance.world)
    const out=resolve(id), room=join(out,'room'), pkg=join(out,'set'), file=join(out,'design.json')
    mkdirSync(out,{mode:0o700})
    save(file,design)
    native(room,'--rehearse-authored-set',file,'-',room)
    native(room,'--export-authored-set',design.id,pkg)
    const geometryLook=design.looks.find(l=>design.materials?.[l.material]?.kind==='dimensionalDisplay')?.id
    const result={id:design.id,room,package:pkg,design:file,layouts:design.looks.map(l=>l.id),
      ...(geometryLook?{stage:'geometry',geometryLook}:{}),
      ...(design.resonance?{stage:'resonance'}:design.motionScene?{instances:design.motionScene.instances.map(i=>i.id)}:{})}
    save(join(out,'conversion.json'),result)
    return result
}
export function makeSet(path,target,id,...options){
  if(path==='--scene'){
    if(!target||!id||options.length) throw Error('Use set --scene undertow|resonance|DESIGN.json NEW_FOLDER')
    const design=target==='undertow'?undertow():target==='resonance'?resonance():JSON.parse(readFileSync(target,'utf8'))
    return compileScene(design,id)
  }
  if(id?.startsWith('--')){options.unshift(id);id=undefined}
  const linked=options.includes('--with-timeline'),timed=options.includes('--timed')
  const withShow=options.includes('--show')
  const roles=options.filter(s=>s.startsWith('--sources='))
  if(options.length!==Number(linked)+Number(timed)+Number(roles.length>0)+Number(withShow))
    throw Error('Use set SOURCE NEW_FOLDER [SET_ID] [--with-timeline] [--timed] [--sources=camera,rtc-guest] [--show]')
  const sources=roles.length?roles[0].slice(10).split(','):[]
  if(!target)throw Error('Use set SOURCE.produceredit NEW_FOLDER [SET_ID]')
  const {edit,sha256,project}=source(path)
  if(linked&&!project)throw Error('A linked Set needs a producer.project/2 timeline')
  const design=setDesign(edit,id,{timed,sources})
  const geometry=!!design.materials?.display
  if(linked&&geometry)design.materials.display.clock='timeline'
  if(withShow&&(!linked||!geometry||!timed||edit.fps!==30))throw Error('Use --show on a 30 fps geometry edit with --timed --with-timeline')
  let show
  const out=resolve(target), room=join(out,'room'), pkg=join(out,'set'), file=join(out,'design.json')
  mkdirSync(out,{mode:0o700})
  save(file,design)
  native(room,'--rehearse-authored-set',file,'-',room,...(linked?[project.id,project.active]:[]))
  native(room,'--export-authored-set',design.id,pkg)
  if(linked){
    // Only the local room references source media. The portable Set stays independent.
    stage(path,join(out,'timeline'))
    renameSync(join(out,'timeline','Editorial'),join(room,'Editorial'))
    rmdirSync(join(out,'timeline'))
    if(withShow)show=attachShow(room,design)
    save(join(room,'last-studio.json'),'')
  }
  const result={id:design.id,sha256,show,room,package:pkg,design:file,layouts:design.looks.map(l=>l.id),
    ...(geometry?{stage:'geometry',geometryLook:'stage'}:{}),
    timeline:linked?join(room,'Editorial','current.json'):null,
    linkedTimeline:linked?{project:project.id,tab:project.active}:null,
    motion:design.motionBadge.cues.map(t=>t.id),fps:edit.fps,
    note:timed?'Timed native layers preserve frame gaps. No audio, capture or broadcast.':'Badge loops native compositions in sequence. Camera, guest and screen slots replace recorded media. No audio, capture or broadcast.'}
  save(join(out,'conversion.json'),result)
  return result
}

// Both documents are new and private. Never modify the source project or portable set.
function attachShow(room,design){
  const roomFile=join(room,'room.json'), timeline=join(room,'Editorial','current.json')
  const studio=JSON.parse(readFileSync(roomFile)),doc=JSON.parse(readFileSync(timeline))
  const set=design.id,show='rehearsal',tab=randomUUID()
  const pair=look=>({landscape:look+'-landscape',vertical:look+'-vertical'})
  const frames=design.motionBadge.duration
  const shots=[['open','Stage','stage',frames],['solo','Host','host',150],
    ['feature','Feature','stage',frames],['headline','Headline','headline',150],['close','Finale','stage',frames]]
  studio.production.shows??={}
  if(studio.production.shows[show])throw Error('Rehearsal already exists')
  studio.production.shows[show]={set,authority:'local',segments:shots.map(([id,title,look])=>({
    id,title,sequence:'main',...pair(look)}))}
  studio.mountedLayout=pair('stage')
  Object.assign(studio.roomScenes[studio.activeScene],{mountedShow:show,mountedLayout:studio.mountedLayout})
  studio.lastShowSegments={...studio.lastShowSegments,[show]:'open'}
  studio.workspace.desks.active=studio.workspace.desks.entries.find(d=>d.editing).id
  studio.workspace.panels.timeline.visible=true
  studio.workspace.docks.bottom.active='timeline'
  const edit={name:'Show run',fps:30,revision:0,assets:{},clips:[],titles:[],
    showRun:{set,show,segments:shots.map(([segment,,,duration])=>({segment,duration,cues:{}}))}}
  doc.project.tabs.push({id:tab,closed:false,view:{},edit})
  writeFileSync(timeline,JSON.stringify(doc))
  writeFileSync(roomFile,JSON.stringify(studio))
  return {id:show,tab,segments:edit.showRun.segments}
}

export function checkSet(path,target,...args) {
  if(!target)throw Error('Use set-check CONVERSION_FOLDER NEW_DIR')
  const folder=resolve(path),out=resolve(target),room=join(folder,'room')
  const {id,linkedTimeline,instances,layouts,stage,geometryLook}=JSON.parse(readFileSync(join(folder,'conversion.json'),'utf8'))
  if(args.length){
    const [flag,look,duration]=args
    if(args.length!==3||!['--live','--live-record'].includes(flag)||typeof look!=='string'||!layouts.includes(look)||
      !/^[1-9][0-9]{0,2}$/.test(duration)||Number(duration)<3||Number(duration)>120)
      throw Error('Use set-check FOLDER NEW_DIR --live LOOK SECONDS (3–120)')
    native(room,'--benchmark-motion-set',join(folder,'set'),id,flag,look+'-landscape',out,duration)
    return JSON.parse(readFileSync(join(out,'report.json'),'utf8'))
  }
  mkdirSync(out,{mode:0o700})
  const cues=join(out,'cues.json')
  save(cues,geometryLook?{set:id,start:geometryLook+'-landscape',
    cues:[{at:0,host:true,guest:true},{at:1,host:true,guest:true},
      ...layouts.filter(name=>name!==geometryLook).map((name,i)=>({at:2+i,host:true,guest:true,layout:name+'-landscape'})),
      {at:2+layouts.length,host:true,guest:true,layout:geometryLook+'-landscape'}]
  }:instances||stage?{set:id,start:layouts[0]+'-landscape',
    cues:[{at:0,host:true,guest:false,voice:0},
      ...layouts.map((name,i)=>({at:i*.8,host:true,guest:stage==='resonance'&&name==='duet',voice:1,layout:name+'-landscape'}))]
  }:{set:id,start:'conversation-landscape',cues:[
    {at:0,host:true,guest:true},{at:.4,host:true,guest:true},
    {at:1,host:true,guest:false,layout:'host-landscape'},
    {at:1.4,host:true,guest:false,layout:'headline-landscape'},
    {at:1.8,host:true,guest:false},
    {at:2.2,host:true,guest:false,layout:'showcase-landscape'}
  ]})
  native(room,'--rehearse-layout-cues',cues,join(out,'frames'))
  // A linked room may have changed since conversion. Time the current design.
  const pkg=linkedTimeline?join(out,'set'):join(folder,'set')
  if(linkedTimeline)native(room,'--export-authored-set',id,pkg)
  const report=JSON.parse(native(room,'--benchmark-motion-set',pkg,id))
  report.sustained=[report.landscape,report.portrait].every(v=>v.fps>=30&&v.gaps===0&&v.drawn===180&&v.missedDeadlines===0)
  save(join(out,'timing.json'),report)
  return report
}
