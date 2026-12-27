// Summit is a portable authored set, including its motion graph and camera
// mapping. No process, simulation state or network is required to play it.
import {execFileSync} from 'node:child_process'
import {mkdir,mkdtemp,readFile,rename,rm,writeFile} from 'node:fs/promises'
import {dirname,isAbsolute,join,resolve} from 'node:path'
import {Tile,terrain,digest,cloudMap,alpineProbe} from './landscape.mjs'
import {course,ballAt} from './course.mjs'

const layout={landscape:'ridge-landscape',vertical:'ridge-vertical'}
export const cameraHotkeys={
  up:'lookUp',down:'lookDown',left:'lookLeft',right:'lookRight',
  w:'flyForward',s:'flyBack',a:'truckLeft',d:'truckRight',q:'lower',e:'raise',
  j:'orbitLeft',l:'orbitRight',i:'orbitUp',k:'orbitDown',r:'reset'
}
const lens=(eye,target,fov=54)=>({eye,target,fov})
const home=lens([0,348,808],[0,266,596])
const views={
  0:home,1:lens([200,586,828],[0,150,119],64),
  2:lens([70,264,674],[86,264,545],43),3:lens([-140,195,166],[0,123,58]),
  4:lens([66,93,-239],[0,83,-394],59),5:lens([0,134,-506],[0,61,-650],48)
}
export function descent(){
  const cues={},schedule={}
  // Track the centre with a trailing jib. Pass over the arches and lose
  // altitude on approach, then run around the landing bowl on the rebound.
  const keys=[
    [0,home],[2,[-5,64,128]],[4,[-42,72,124]],[6.5,[-53,63,110]],
    [8.5,[0,58,120]],[10,[43,64,104]],[12,[50,68,115]],[13.5,[11,76,126]],
    [14.3,[0,63,135]],[15.75,[-51,33,114]],[17,[-92,39,100]],
    [18.1667,[-100,47,75]],[18.7,[-81,46,101]],[19.9667,[-35,42,116]]
  ]
  for(const [t,offset] of keys){
    const frame=Math.round(t*30),ms=Math.round(frame*1000/30),p=ballAt(frame/30)
    const camera=frame===0?home:lens(p.map((x,i)=>x+offset[i]),[0,p[1],p[2]-(t>=17?0:17)],t>17?45:54)
    schedule[frame]=ms
    cues[ms]={layout,camera,fields:{},visible:{},zoom:[1,1],pan:[0,0]}
  }
  return {cues,schedule,views}
}
// Replayable 1080p stress route. Cross the gates, bank around the pontoon,
// return uphill and sweep the valley from above. The points guide a continuous dolly.
export function fastFlight(){
  const keys=[
    home,
    lens([0,254,520],[0,163,260],74),
    lens([0,156,239],[0,102,-35],78),
    lens([0,95,-30],[0,85,-294],76),
    lens([-7,94,-261],[0,100,-391],72),
    lens([-46,105,-487],[7,65,-650],76),
    lens([-123,87,-634],[0,64,-678],78),
    lens([0,78,-812],[0,65,-650],79),
    lens([127,88,-636],[12,64,-576],78),
    lens([61,122,-432],[0,120,-146],79),
    lens([0,129,-125],[0,175,163],74),
    lens([0,178,197],[0,248,511],76),
    lens([-23,275,452],[23,302,739],74),
    lens([-145,389,691],[59,269,657],76),
    lens([30,535,795],[0,200,287],80),
    lens([181,479,395],[0,128,111],78),
    lens([114,299,14],[0,96,-283],74),
    lens([-106,215,-322],[0,69,-650],75),
    lens([-190,144,-619],[0,63,-674],73),
    lens([-67,162,-864],[0,62,-650],70),
    lens([161,236,-795],[0,66,-640],65)
  ]
  // Interpolate heading separately from position so a turn cannot collapse
  // the aim distance. Unwrap yaw before smoothing across the +/- pi seam.
  let yaw=0
  const path=keys.map(({eye,target,fov})=>{
    const [x,y,z]=target.map((v,i)=>v-eye[i])
    const turn=Math.atan2(x,-z)-yaw
    yaw+=Math.atan2(Math.sin(turn),Math.cos(turn))
    return [...eye,yaw,Math.atan2(y,Math.hypot(x,z)),Math.hypot(x,y,z),fov]
  })
  function sample(frame){
    const t=frame*(path.length-1)/599
    const n=Math.floor(t),u=t-n
    // Uniform cubic B-spline. Extrapolate the entry and exit handles to
    // meet the authored endpoints, then ease only the final second.
    const at=i=>i<0?path[0].map((v,k)=>2*v-path[1][k]):
      i>=path.length?path.at(-1).map((v,k)=>2*v-path.at(-2)[k]):path[i]
    const a=at(n-1),b=at(n),c=at(n+1),d=at(n+2)
    const [x,y,z,heading,pitch,radius,fov]=a.map((v,k)=>(
      v*(1-u)**3+b[k]*(4-6*u*u+3*u**3)+c[k]*(1+3*u+3*u*u-3*u**3)+d[k]*u**3
    )/6)
    const horizontal=radius*Math.cos(pitch)
    return lens([x,y,z],[x+horizontal*Math.sin(heading),y+radius*Math.sin(pitch),
      z-horizontal*Math.cos(heading)],fov)
  }
  const schedule={},cues={}
  // The installed player eases every pair of cues. With a two-frame
  // interval the only in-between frame samples the exact midpoint.
  for(let frame=0;frame<=600;frame+=2){
    const f=Math.min(599,frame),ms=Math.round(f*1000/30)
    const end=Math.max(0,(f-569)/30)
    const camera=f===0?home:sample(f+30*end*end*(1-end))
    schedule[f]=ms
    cues[ms]={layout,camera,fields:{},visible:{},zoom:[1,1],pan:[0,0]}
  }
  return {schedule,cues,views}
}
function board(add){
  const t=add('gatehouse',[86,180,545],56)
  const steel=[52,61,66],edge=[245,103,18]
  for(const x of [54,118]){
    t.box([x,145,542],[4,236,6],steel)
    t.box([x,219,542],[6,12,8],edge)
    t.box([x,201,544],[1,75,3],[190,198,192])
  }
  t.box([86,264,542],[91,53,5],steel)
  for(const y of [238,290])t.box([86,y,545],[92,1.1,3],edge)
  for(const x of [42,130])t.box([x,264,545],[1.25,51,2],[201,213,205])
  return {id:'host-screen',mesh:'panel',input:0,position:[86,264,545.2],
    scale:[43,24.1875,1],rotation:[0,0,0],color:[.05,.07,.07],roughness:.32,metallic:.1}
}
export async function summitSource({detailed=false,forest={}}={}){
  const tiles=[]
  function add(...args){const t=new Tile(...args);tiles.push(t);return t}
  const trees=terrain(add,{...forest,detailed})
  const {track:graph,balls}=course(add,{detailed})
  const screen=board(add)
  const water={id:'glacier-lake',mesh:'panel',input:1,textureAspect:826/735,
    position:[0,55,-582.5],rotation:[-90,0,0],scale:[413,367.5,1],
    color:[.035,.31,.35],roughness:.16,metallic:.15}
  const files=new Map(),geometry={}
  const objects=tiles.map(t=>{
    const bytes=t.encode(),hash=digest(bytes),file=hash+'.vclip'
    files.set(file,bytes);geometry[t.id]=file
    return {id:t.id,mesh:{vertexClip:{digest:hash,phase:0}},position:t.center,
      scale:[t.scale,t.scale,t.scale],rotation:[0,0,0],color:[1,1,1],
      roughness:t.id==='course-ball'?.115:.87,metallic:t.id==='course-ball'?.87:0}
  })
  const probe=alpineProbe(),environment=digest(probe)
  files.set(environment+'.png',probe)
  // Submit the flume before the valley, then work downhill from the near ridge.
  // Opaque mesh depth rejects the terrain obscured by the course.
  if(!detailed)objects.reverse()
  const scene={cinematic:true,environment,objects:[...objects,water,screen,...balls],graph,camera:[{seconds:0,...home},{seconds:20,...home}],
    lightDirection:[-.8,.66,-.45],lightColor:[1.88,1.58,1.19],ambient:[.174,.234,.319],
    haze:.00048,farClip:4000}
  return studioEnvelope(scene,files,{geometry,trees,detailed})
}
export async function studioEnvelope(scene,files,{geometry,trees,detailed,night=false}){
  const lakeShader=await readFile(new URL('lake.wgsl',import.meta.url),'utf8')
  const environment=scene.environment
  const png=cloudMap(),clouds=digest(png)
  files.set(clouds+'.png',png)
  const shader=await readFile(new URL(night?'nocturne.wgsl':detailed?'highland-detail.wgsl':'highland.wgsl',import.meta.url),'utf8')
  const full=[0,0,1,1],start={ticks:'0',rate:1},duration={ticks:'20',rate:1}
  const document={format:'producer.studio/1',id:'summit-run',title:'Summit · The Descent',hd:false,
    images:{clouds,environment},geometry,design:{op:'authorSet',id:'summit',layoutTransitionMs:0,cameraHotkeys,
      cameraRoles:{host:{label:'Ridge display',paths:['stage/host'],followCamera:true}},
      looks:[{id:'ridge',layers:[{id:'host',landscape:full,vertical:full,
        content:{kind:'source',source:'camera',fit:'cover'}}]}],
      scene:{version:1,clock:'timeline',objects:{
        water:{render:{kind:'surface',shader:lakeShader},inputs:[{kind:'image',asset:'clouds'}]},
        terrain:{render:{kind:'geometry',scene},inputs:[{kind:'source',id:'camera'},{kind:'pass',id:'water'}]},
        sky:{properties:{zenith:night?[.02,.04,.115]:[.045,.296,.592]},render:{kind:'surface',shader},
          inputs:[{kind:'pass',id:'terrain'},{kind:'image',asset:'clouds'}]}
      },views:{ridge:{output:'sky'}}}},
    show:{set:'summit',authority:'local',segments:[{id:'descent',title:'The Descent',...layout,sequence:'run'}]},
    sequences:{run:{duration,placements:[{id:'host-camera',source:'camera',range:{start,duration},
      sourceIn:start,speed:{numerator:1,denominator:1},looping:false}]}}}
  return {document,files,trees}
}
export async function valley(destination,options={}){
  return installStudio(destination,await summitSource(options),options.fastFlight?fastFlight():descent(),options)
}

// Commit the complete studio + matching editable room together. Only a fresh
// destination is accepted, so a failed bake cannot alter a running project.
export async function installStudio(destination,{document,files,trees},run,options={}){
  const set=document.design.id,show=document.id,segment=document.show.segments[0].id
  const exe=process.env.PRODUCER_DEV_BINARY
  if(!exe||!isAbsolute(exe))throw Error('Set PRODUCER_DEV_BINARY to the absolute Producer Dev executable path')
  const dest=resolve(destination)
  await mkdir(dirname(dest),{recursive:true})
  const stage=await mkdtemp(join(dirname(dest),'.stage-'))
  const source=join(stage,'Studio'),room=join(stage,'Project','room')
  const save=(path,data)=>writeFile(path,JSON.stringify(data,null,2)+'\n')
  try{
    await mkdir(join(source,'assets'),{recursive:true})
    await mkdir(dirname(room))
    for(const [file,bytes] of files)await writeFile(join(source,'assets',file),bytes,{flag:'wx'})
    // Keep graph key arrays compact within the native wire byte budget.
    await writeFile(join(source,'studio.json'),JSON.stringify(document)+'\n')
    const env={...process.env,PRODUCER_NATIVE_ROOM_HOME:room,PRODUCER_NO_AUTO_CAPTURE:'1',PRODUCER_NO_AUTO_MICROPHONE:'1'}
    execFileSync(exe,['--build-studio',source,room],{env,stdio:['ignore','pipe','inherit']})
    const file=join(room,'room.json'),edit=join(room,'Editorial','current.json')
    const config=JSON.parse(await readFile(file,'utf8')),project=JSON.parse(await readFile(edit,'utf8'))
    const {cues,schedule,views}=run
    if(project.edit.fps!==30||project.edit.showRun.segments[0].duration!==(options.frames??600)||
       !config.authoredDesigns?.[set]?.source?.scene)throw Error('Missing native 30 fps studio revision')
    if(options.width!==undefined){
      const width=options.width,height=width*9/16
      if(!Number.isInteger(width)||width<128||width>3840||width%32)throw RangeError('Expected a 16:9 output width divisible by 32')
      config.canvas.landscape={width,height}
      config.canvas.vertical={width:height,height:width}
    }
    config.setCameras={[set]:{[layout.landscape]:{views,active:cues[0].camera}}}
    config.showCues={[show]:{[segment]:cues}}
    project.edit.showRun.segments[0].cues=schedule
    await save(file,config);await save(edit,project);await save(join(source,'camera-run.json'),{views,cues,schedule})
    if(options.finalize)await options.finalize(stage,source)
    await mkdir(dest)
    await rename(stage,dest)
    return {room:join(dest,'Project','room'),studio:join(dest,'Studio'),set,show,trees}
  }finally{await rm(stage,{force:true,recursive:true})}
}
