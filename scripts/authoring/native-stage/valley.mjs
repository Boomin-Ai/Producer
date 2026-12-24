// Summit is a portable authored set, including its motion graph and camera
// mapping. No process, simulation state or network is required to play it.
import {execFileSync} from 'node:child_process'
import {mkdir,mkdtemp,readFile,rename,rm,writeFile} from 'node:fs/promises'
import {dirname,isAbsolute,join,resolve} from 'node:path'
import {Tile,terrain,digest,cloudMap} from './landscape.mjs'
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
export async function summitSource(){
  const tiles=[]
  function add(...args){const t=new Tile(...args);tiles.push(t);return t}
  const trees=terrain(add)
  const {track:graph,balls}=course(add)
  const screen=board(add)
  const water={id:'glacier-lake',mesh:'panel',input:1,textureAspect:826/735,
    position:[0,55,-582.5],rotation:[-90,0,0],scale:[413,367.5,1],
    color:[.035,.31,.35],roughness:.16,metallic:.15}
  const lakeShader=await readFile(new URL('lake.wgsl',import.meta.url),'utf8')
  const files=new Map(),geometry={}
  const objects=tiles.map(t=>{
    const bytes=t.encode(),hash=digest(bytes),file=hash+'.vclip'
    files.set(file,bytes);geometry[t.id]=file
    return {id:t.id,mesh:{vertexClip:{digest:hash,phase:0}},position:t.center,
      scale:[t.scale,t.scale,t.scale],rotation:[0,0,0],color:[1,1,1],
      roughness:.87,metallic:0}
  })
  const scene={objects:[...objects,water,screen,...balls],graph,camera:[{seconds:0,...home},{seconds:20,...home}],
    lightDirection:[-.8,.66,-.45],lightColor:[1.22,1.14,1.01],ambient:[.285,.347,.41],
    haze:.00039,farClip:4000}
  const png=cloudMap(),clouds=digest(png)
  files.set(clouds+'.png',png)
  const shader=await readFile(new URL('highland.wgsl',import.meta.url),'utf8')
  const full=[0,0,1,1],start={ticks:'0',rate:1},duration={ticks:'20',rate:1}
  const document={format:'producer.studio/1',id:'summit-run',title:'Summit · The Descent',hd:false,
    images:{clouds},geometry,design:{op:'authorSet',id:'summit',layoutTransitionMs:0,cameraHotkeys,
      cameraRoles:{host:{label:'Ridge display',paths:['stage/host'],followCamera:true}},
      looks:[{id:'ridge',layers:[{id:'host',landscape:full,vertical:full,
        content:{kind:'source',source:'camera',fit:'cover'}}]}],
      scene:{version:1,clock:'timeline',objects:{
        water:{render:{kind:'surface',shader:lakeShader},inputs:[{kind:'image',asset:'clouds'}]},
        terrain:{render:{kind:'geometry',scene},inputs:[{kind:'source',id:'camera'},{kind:'pass',id:'water'}]},
        sky:{properties:{zenith:[.045,.296,.592]},render:{kind:'surface',shader},
          inputs:[{kind:'pass',id:'terrain'},{kind:'image',asset:'clouds'}]}
      },views:{ridge:{output:'sky'}}}},
    show:{set:'summit',authority:'local',segments:[{id:'descent',title:'The Descent',...layout,sequence:'run'}]},
    sequences:{run:{duration,placements:[{id:'host-camera',source:'camera',range:{start,duration},
      sourceIn:start,speed:{numerator:1,denominator:1},looping:false}]}}}
  return {document,files,trees}
}
export async function valley(destination){
  const exe=process.env.PRODUCER_DEV_BINARY
  if(!exe||!isAbsolute(exe))throw Error('Set PRODUCER_DEV_BINARY to the absolute Producer Dev executable path')
  const dest=resolve(destination)
  await mkdir(dirname(dest),{recursive:true})
  const stage=await mkdtemp(join(dirname(dest),'.summit-'))
  const source=join(stage,'Studio'),room=join(stage,'Project','room')
  const save=(path,data)=>writeFile(path,JSON.stringify(data,null,2)+'\n')
  try{
    const {document,files,trees}=await summitSource()
    await mkdir(join(source,'assets'),{recursive:true})
    await mkdir(dirname(room))
    for(const [file,bytes] of files)await writeFile(join(source,'assets',file),bytes,{flag:'wx'})
    await save(join(source,'studio.json'),document)
    const env={...process.env,PRODUCER_NATIVE_ROOM_HOME:room,PRODUCER_NO_AUTO_CAPTURE:'1',PRODUCER_NO_AUTO_MICROPHONE:'1'}
    execFileSync(exe,['--build-studio',source,room],{env,stdio:['ignore','pipe','inherit']})
    const file=join(room,'room.json'),edit=join(room,'Editorial','current.json')
    const config=JSON.parse(await readFile(file,'utf8')),project=JSON.parse(await readFile(edit,'utf8'))
    const {cues,schedule,views}=descent()
    if(project.edit.fps!==30||project.edit.showRun.segments[0].duration!==600||
       !config.authoredDesigns?.summit?.source?.scene)throw Error('Missing native 30 fps Summit revision')
    config.setCameras={summit:{[layout.landscape]:{views,active:home}}}
    config.showCues={'summit-run':{descent:cues}}
    project.edit.showRun.segments[0].cues=schedule
    await save(file,config);await save(edit,project);await save(join(source,'camera-run.json'),{views,cues,schedule})
    await mkdir(dest)
    await rename(stage,dest)
    return {room:join(dest,'Project','room'),studio:join(dest,'Studio'),set:'summit',show:'summit-run',trees}
  }finally{await rm(stage,{force:true,recursive:true})}
}
