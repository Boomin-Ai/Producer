// Compile a portable scene and an independent editable rundown. No code from
// this folder is evaluated by the player, which only reads the native format.
import {execFileSync} from 'node:child_process'
import {createHash} from 'node:crypto'
import {dirname,join,resolve,isAbsolute} from 'node:path'
import {mkdir,mkdtemp,writeFile,readFile,rename,rm,stat} from 'node:fs/promises'
import {pathToFileURL} from 'node:url'
export const collection={
  classic:['Classic','The Daily Brief','daily-brief','flat'],
  screen:['Screen Studio','Show Me How','show-me-how','flat'],
  dialogue:['Dialogue','The Hot Seat','hot-seat','flat'],
  mercer:['Mercer Studio','After Hours','after-hours-ny','interior'],
  gallery:['The Gallery','The Reveal','the-reveal','interior'],
  kitchen:['Test Kitchen','Mise en Place','mise-en-place','interior'],
  kinetic:['Kinetic','Kinetic','kinetic-cut','motion'],
  orchard:['Orchard','Orchard','orchard-cut','motion'],
  headline:['Headline','Headline','headline-cut','motion']
}
const start={ticks:'0',rate:1}
const output=key=>({landscape:key+'-landscape',vertical:key+'-vertical'})
const save=(path,d)=>writeFile(path,JSON.stringify(d,null,2)+'\n')
const read=async path=>JSON.parse(await readFile(path,'utf8'))
export async function sourceFor(id,settings={}){
  if(!Object.hasOwn(collection,id))throw Error('Choose one of '+Object.keys(collection).join(', '))
  const [name,title,showId,kind]=collection[id]
  const mod=await import('./'+kind+'.mjs')
  const sound=kind==='motion'?(await import('./response.mjs')).response(
    settings.audio?await readFile(settings.audio):null,mod.commercial[id].cuts):null
  const {design,segments,images={},geometry={},views}=await mod[kind](id,
    sound?.breaks?{...settings,breaks:sound.breaks}:settings)
  if(sound){
    images[id+'-response']=sound.image
  }
  if(design.id!==id||!design.scene||!segments.length)throw Error('Missing design or show')
  const files=new Map()
  const catalog=(entries,ext)=>Object.fromEntries(Object.entries(entries).map(([key,buf])=>{
    const hash=createHash('sha256').update(buf).digest('hex')
    const file=hash+'.'+ext
    files.set(file,buf)
    return [key,ext==='png'?hash:file]
  }))
  const sequences={},lanes={},timeline={},cameras={}
  const blocks=segments.map(({id:key,title,look=key,frames,marks=[]},index)=>{
    const l=design.looks.find(l=>l.id===look)
    if(!l||!(frames>0&&Number.isInteger(frames))||lanes[key])throw Error('Invalid segment '+key)
    const sequence=id+'-roll-'+(index+1),layout=output(look)
    const duration={ticks:String(frames),rate:30}
    const sources=new Set(l.layers.filter(x=>x.content.kind==='source').map(x=>x.content.source))
    if(!sources.size)throw Error('Missing source for '+key)
    sequences[sequence]={duration,placements:[...sources].map((source,i)=>({
      id:id+'-input-'+i,source,range:{start,duration},sourceIn:start,
      speed:{numerator:1,denominator:1},looping:false}))}
    if(views)cameras[layout.landscape]={views:{...views}}
    const cues={},schedule={}
    if(!marks.length||marks[0].frame!==0)marks=[{frame:0},...marks]
    for(const {frame,...mark} of marks){
      if(!Number.isInteger(frame)||frame<0||frame>=frames||frame in schedule)throw Error('Invalid mark in '+key)
      const ms=Math.round(frame*1000/30)
      schedule[frame]=ms
      cues[ms]={layout,fields:{},visible:{},zoom:[1,1],pan:[0,0],...mark}
    }
    lanes[key]=cues
    timeline[key]=schedule
    return {id:key,title,...layout,sequence}
  })
  const document={format:'producer.studio/1',title:name===title?name:name+' · '+title,id:showId,hd:false,
    images:catalog(images,'png'),geometry:catalog(geometry,'vclip'),design,sequences,
    show:{set:id,authority:'local',segments:blocks}}
  return {document,files,cameras,timeline,lanes,segments,events:sound?.events}
}
export async function edition(id,folder,settings={}){
  const bin=process.env.PRODUCER_DEV_BINARY
  if(!isAbsolute(bin||''))throw Error('Set PRODUCER_DEV_BINARY to a native Dev executable')
  const dest=resolve(folder)
  await mkdir(dirname(dest),{recursive:true})
  await stat(dest).then(()=>{throw Error('Choose an unused destination')},e=>{if(e.code!=='ENOENT')throw e})
  const tmp=await mkdtemp(join(dirname(dest),'.edition-'))
  try{
    const {document,files,cameras,timeline,lanes,segments,events}=await sourceFor(id,settings)
    const dir=join(tmp,'source'),room=join(tmp,'room'),sid=document.id
    await mkdir(join(dir,'assets'),{recursive:true})
    for(const [key,buf] of files)await writeFile(join(dir,'assets',key),buf,{flag:'wx'})
    await save(join(dir,'studio.json'),document)
    if(events?.length)await save(join(dir,'accents.json'),{rate:30,events})
    await save(join(dir,'rundown.json'),{segments,cameras,timeline,lanes})
    const env={...process.env,PRODUCER_NATIVE_ROOM_HOME:room,PRODUCER_NO_AUTO_CAPTURE:'1',PRODUCER_NO_AUTO_MICROPHONE:'1'}
    const run=(...args)=>execFileSync(bin,args,{env,stdio:['ignore','pipe','inherit'],maxBuffer:1024*1024*32})
    run('--build-studio',dir,room)
    const roomFile=join(room,'room.json'),file=join(room,'Editorial/current.json')
    const project=await read(roomFile),tab=await read(file)
    if(!project.authoredDesigns?.[id]?.source?.scene || tab.edit.fps!==30 || tab.edit.showRun.show!==sid ||
       tab.edit.showRun.segments.length!==segments.length)throw Error('Round-trip failed for '+id)
    for(const [i,block] of tab.edit.showRun.segments.entries()){
      if(segments[i].id!==block.segment||segments[i].frames!==block.duration)throw Error('Timing drift in '+block.segment)
      block.cues=timeline[block.segment]
    }
    project.showCues={[sid]:lanes}
    if(Object.keys(cameras).length)project.setCameras={[id]:cameras}
    if(settings.audio){
      const {addBacking}=await import('../native-stage/backing.mjs')
      await addBacking({project:tab,roomDir:room,wav:settings.audio,title:settings.title||collection[id][0]})
    }
    await save(file,tab)
    await save(roomFile,project)
    run('--export-authored-set',id,join(tmp,'set'))
    await rename(tmp,dest)
    return {id,show:sid,segments:segments.length,frames:segments.reduce((s,x)=>s+x.frames,0),destination:dest}
  }finally{await rm(tmp,{force:true,recursive:true})}
}
if(process.argv[1]&&import.meta.url===pathToFileURL(process.argv[1]).href){
  const [id,dest,settings]=process.argv.slice(2)
  if(!id||!dest)throw Error('Usage: build.mjs ID NEW_DIRECTORY [settings.json]')
  console.log(JSON.stringify(await edition(id,dest,settings?await read(settings):{})))
}
