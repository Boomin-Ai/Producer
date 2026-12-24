// The editable source bundle is separate from the data-only portable show.
import {mkdir,readFile,writeFile,cp,readdir} from 'node:fs/promises'
import {join,resolve,isAbsolute} from 'node:path'
import {fileURLToPath} from 'node:url'
import {execFileSync} from 'node:child_process'
import {createHash} from 'node:crypto'
import {openWeb,editSource} from './websheet.mjs'

const shipped=fileURLToPath(new URL('./stage/',import.meta.url))
const save=(path,obj)=>writeFile(path,JSON.stringify(obj,null,2)+'\n',{flag:'wx'})
const json=async path=>JSON.parse(await readFile(path,'utf8'))
const digest=bytes=>createHash('sha256').update(bytes).digest('hex')
const id=x=>typeof x==='string'&&/^[a-z][a-z0-9-]{0,43}$/.test(x)
async function readProgram(src){
  const p=await json(join(src,'rundown.json'))
  if(!id(p.id)||!Array.isArray(p.segments)||!p.segments.length||p.segments.length>16||
    new Set(p.segments.map(s=>s.id)).size!==p.segments.length||
    p.segments.some(s=>!id(s.id)||!Number.isSafeInteger(s.seconds)||s.seconds<1||s.seconds>3600))
    throw Error('Expected unique segment IDs and whole seconds from 1 to 3600')
  return p
}
async function screens(src,out){
  const p=await readProgram(src)
  const trace=await readFile(join(src,'trace.html'),'utf8')
  await mkdir(out)
  const w=await openWeb()
  try{
    for(const [i,s] of p.segments.entries()){
      const props={...s,number:i+1,total:p.segments.length}
      const page=await editSource(join(src,'screen.html'),[
        {match:{text:'STRAP'},text:s.slug,timing:{start:0,duration:s.seconds}},
        {match:{text:'SEGMENT'},text:s.title,timing:{start:0,duration:s.seconds}}
      ])
      await writeFile(join(out,s.id+'.html'),page)
      for(const [view,width,height] of [['wide',680,650],['tall',820,540]]){
        const bytes=await w.capture(page,{width,height,frames:1,fps:30,columns:1},props)
        await writeFile(join(out,s.id+'-'+view+'.png'),bytes)
      }
      if(s.variant!=='mint'){
        const bytes=await w.capture(trace,{width:336,height:136,frames:60,columns:8,fps:30},props)
        await writeFile(join(out,s.id+'-trace.png'),bytes)
      }
    }
    await save(join(out,'source.json'),p)
  }finally{await w.close()}
  return {out,count:p.segments.length}
}

export async function studio(action,path,args){
  if(action==='init' && path && !args.length){
    await mkdir(resolve(path))
    // The bundled Node also checks errorOnExist on the root of a recursive copy.
    // Claim the destination exclusively and copy only its children.
    for(const file of await readdir(shipped)){
      if(file.startsWith('.')||file==='__pycache__')continue
      await cp(join(shipped,file),resolve(path,file),{recursive:true,force:false,errorOnExist:true})
    }
    return {source:resolve(path)}
  }
  if(action==='screens'&&path&&args.length===1)return screens(resolve(path),resolve(args[0]))
  if(action==='compile'&&path&&args.length===1){
    const exe=process.env.PRODUCER_DEV_BINARY
    if(!exe||!isAbsolute(exe))throw Error('Choose PRODUCER_DEV_BINARY')
    return JSON.parse(execFileSync(exe,['--build-studio',resolve(path),resolve(args[0])],{encoding:'utf8',
      env:{...process.env,PRODUCER_NO_AUTO_CAPTURE:'1',PRODUCER_NO_AUTO_MICROPHONE:'1'}}))
  }
  if(action==='prepare'&&path&&args.length===3)
    return prepare(resolve(path),...args.map(x=>resolve(x)))
  if(action==='physical'&&path&&args.length===1)return physical(resolve(path),resolve(args[0]))
  throw Error('studio init NEW_SOURCE | physical SOURCE NEW_HOUSE | screens SOURCE NEW_WEB | prepare SOURCE HOUSE WEB NEW_BUNDLE | compile BUNDLE NEW_ROOM')
}

function physical(src,out){
  const exe=process.env.BLENDER
  if(!exe||!isAbsolute(exe))throw Error('Set BLENDER to an absolute path to the offline Blender executable')
  // Locked worker code, never execute scripts included in a downloaded studio.
  const run=(name,...args)=>execFileSync(exe,['-b','--factory-startup','--disable-autoexec','-t','3',
    '--python-exit-code','1','--python',join(shipped,name+'.py'),'--',...args],{stdio:['ignore',2,2]})
  return (async()=>{
    await mkdir(out)
    for(const [angle,coverage,frame] of [[out,'1','1'],[join(out,'WideAngle'),'.84','41']])
      run('exchange','--recipe',join(src,'exchange.json'),'--long-edge','1280','--out',angle,
        '--coverage',coverage,'--frame',frame,'--samples','22')
    run('mint','--out',out,'--ffmpeg',process.env.LIVE_TEST_FFMPEG??'ffmpeg')
    if ((await readProgram(src)).segments.some(s=>s.banner))
      run('banner','--recipe',join(src,'banner.json'),'--out',join(out,'Banner'),
        '--ffmpeg',process.env.LIVE_TEST_FFMPEG??'ffmpeg')
    return {house:out}
  })()
}
const box=([x,y,w,h],[a,b,c,d])=>[x+w*a,y+h*b,w*c,h*d].map(v=>Number(v.toFixed(8)))
const ink=(color,opacity=1)=>({color,opacity})
const full=[0,0,1,1]

async function prepare(src,house,web,out){
  const p=await readProgram(src)
  const snapshot=await json(join(web,'source.json'))
  for(const [i,s] of p.segments.entries()){
    if(['id','slug','title','variant'].some(k=>s[k]!==snapshot.segments[i]?.[k])||snapshot.segments.length!==p.segments.length)
      throw Error('Rebuild web surfaces for the revised display copy')
  }
  const images={},controls={},looks=[],segments=[],sequences={},files=new Set()
  await mkdir(out);await mkdir(join(out,'assets'))
  const asset=async(name,file)=>{
    const data=await readFile(file)
    if(data.length>16*1024*1024||data.readUInt32BE(0)!==0x89504e47)throw Error('Expected a bounded PNG: '+file)
    const hash=digest(data)
    if(images[name]&&images[name]!==hash)throw Error('Conflicting surface '+name)
    images[name]=hash
    if(!files.has(hash)){
      await writeFile(join(out,'assets',hash+'.png'),data,{flag:'wx'})
      files.add(hash)
    }
    return name
  }
  for(const [i,s] of p.segments.entries()){
    const folder=s.angle==='reverse'?join(house,'WideAngle'):house
    const layout=await json(join(folder,'geometry.json'))
    const host=[layout.wide.host,layout.tall.host],data=[layout.wide.data,layout.tall.data]
    const layers=[]
    const add=(id,[landscape,vertical],style,content={kind:'group'})=>layers.push({id,landscape,vertical,content,style})
    const local=(boxes,rect,alt=rect)=>[box(boxes[0],rect),box(boxes[1],alt)]
    const solid=(color,opacity=1)=>({fill:{kind:'solid',ink:ink(color,opacity)}})
    const text=(key,title,value,rects,size,color,shared=false,align='left')=>{
      const field=shared?key:s.id+'-'+key
      const binding={path:key,property:'text'}
      if(!shared)binding.layouts=[s.id+'-landscape',s.id+'-vertical']
      controls[field]={label:title,input:{kind:'text',default:value},bindings:[binding]}
      add(key,rects,{text:{fontSize:size,weight:700,align,ink:ink(color)}},{kind:'text',value})
    }
    const still=async(id,rects,key,wide,tall)=>add(id,rects,{fill:{kind:'frameSheet',frames:1,columns:1,fps:30,
      asset:await asset(key+'-wide',wide),vertical:await asset(key+'-tall',tall)}})
    await still('architecture',[full,full],'room-'+s.angle,join(folder,'wide.png'),join(folder,'tall.png'))
    await still('display',data,s.id,join(web,s.id+'-wide.png'),join(web,s.id+'-tall.png'))
    const mint=s.variant==='mint'
    const sheet=s.banner?await json(join(house,'Banner','paint.json')):null
    const file=s.banner?join(house,'Banner','banner.png'):mint?join(house,'coin.png'):join(web,s.id+'-trace.png')
    const surface=await asset(s.id+'-motion',file)
    const geometry=mint?local(data,[.295,.319,.41,.43],[.36,.321,.28,.427]):
      s.variant==='chart'?local(data,[.055,.441,.89,.309],[.055,.422,.89,.322]):
      local(data,[.059,.348,.882,.372],[.16,.34,.68,.416])
    add('animation',geometry,{fill:{kind:'frameSheet',frames:sheet?.frames??(mint?48:60),
      columns:sheet?.columns??8,asset:surface,fps:sheet?.fps??30,looping:sheet?.looping??true}})
    // The guest's slot is transparent until a real participant supplies frames.
    if(s.guest)add('guest',data,{}, {kind:'source',source:'rtc-guest',fit:'cover'})
    add('host',host,{}, {kind:'source',source:'camera',fit:'cover'})
    add('name-plate',local(host,[.033,.849,.484,.105],[.033,.855,.48,.098]),{...solid('#100F18',.86),radius:5})
    add('name-rule',local(host,[.033,.849,.007,.105],[.033,.855,.007,.098]),solid('#DAFA56'))
    text('host-name','Host',p.host,local(host,[.058,.849,.438,.105],[.058,.855,.438,.098]),32,'#F9F5EC',true)
    text('topic',s.title,s.line,local(data,[.064,.747,.89,.104]),s.angle==='reverse'?28:32,s.variant==='poster'?'#251333':'#FCF7EB')
    looks.push({id:s.id,layers})
    const sequence='part-'+s.id
    segments.push({id:s.id,title:s.title,landscape:s.id+'-landscape',vertical:s.id+'-vertical',sequence})
    const duration={ticks:String(s.seconds),rate:1},zero={ticks:'0',rate:1}
    const sources=s.guest?['camera','rtc-guest']:['camera']
    sequences[sequence]={duration,placements:sources.map(source=>({
      id:source+'-clip',source,range:{start:zero,duration},sourceIn:zero,speed:{numerator:1,denominator:1},looping:false
    }))}
  }
  const design={op:'authorSet',id:p.id+'-set',looks,layoutTransitionMs:0,
    cameraRoles:{host:{label:'Host',paths:['stage/host'],followCamera:true,adjustableZoom:true}},
    controller:{fields:controls,sections:[
      {id:'identity',label:'Lower third',controls:['host-name']},
      {id:'topics',label:'Segment topics',controls:p.segments.map(s=>s.id+'-topic')}
    ]}}
  const show={set:design.id,authority:'local',segments}
  await save(join(out,'studio.json'),{format:'producer.studio/1',title:p.title,id:p.id,design,show,sequences,images,hd:p.hd??false})
  return {studio:out,segments:segments.length,surfaces:files.size}
}
