#!/usr/bin/env node
// PRODUCER_DEV_BINARY=/path/to/producer node scripts/producer.mjs studio native-mint NEW_DIRECTORY [RECIPE.json]
// node build.mjs PRODUCER NEW_DIRECTORY DIE.png
// Producer compiles the editable scene, both apertures and the 30 fps timeline.
import {execFileSync} from 'node:child_process'
import {createHash} from 'node:crypto'
import {mkdir, mkdtemp, readFile, rename, rm, writeFile} from 'node:fs/promises'
import {tmpdir} from 'node:os'
import {dirname, isAbsolute, join, resolve} from 'node:path'
import {fileURLToPath, pathToFileURL} from 'node:url'

import {makeScene} from './graph.mjs'
import {sprintViews,sprintRun,directSprint,pairFor} from './sprint.mjs'
import {headlines} from './headlines.mjs'
import {lights} from './lights.mjs'
import {addBacking} from './backing.mjs'
import {walkRun,walkViews} from './walkthrough.mjs'
import {lightRun,musicViews} from './music-run.mjs'
import {segments,seconds,direct,views as showViews} from './five.mjs'

const look = 'mint'
const setId = 'the-mint'
const showId = 'aic-mint'
const landscape = look + '-landscape'
const vertical = look + '-vertical'
const save = (file, value) => writeFile(file, JSON.stringify(value, null, 2) + '\n', {flag:'wx'})

// These are operator bookmarks. A run takes value snapshots so changing
// a memory later does not rewrite a recorded show or another occurrence.
export function cameraRun(fps,frames) {
  const views = {
    0:{eye:[0,0,3],target:[0,0,0],fov:40},
    1:{eye:[-1.43,.29,2.9],target:[-.035,.04,0],fov:47},
    2:{eye:[1.48,-.065,2.92],target:[.035,.01,0],fov:47},
    3:{eye:[.16,.79,3.10],target:[0,-.02,0],fov:45}
  }
  const moves = [[0,0],[5,1],[7,1],[14,2],[16,2],[20,0],[28,0],
    [34,3],[41,1],[44,1],[52,0],[62,0],[69,2],[72,2],[80,3],
    [88,0],[98,0],[105,1],[112,2],[118,0]]
  const cues = {}, schedule = {}
  for(const [second,index] of moves) {
    const frame = Math.round(second*fps)
    const ms = second*1000
    if(frame>=frames || frame in schedule) throw Error('Camera key outside the show')
    schedule[frame] = ms
    cues[ms] = {layout:{landscape,vertical},camera:structuredClone(views[index]),
      fields:{},visible:{},zoom:[1,1],pan:[0,0]}
  }
  return {views,cues,schedule}
}

function studio(images, five, music) {
  const full = [0, 0, 1, 1]
  const host = {
    id:'host', landscape:full, vertical:full,
    content:{kind:'source', source:'camera', fit:'cover'}
  }
  const sequence = 'mint-live'
  const duration = {ticks:five?String(seconds):'120', rate:1}
  const start = {ticks:'0', rate:1}
  const blocks = five ? segments.map(([id,title])=>({id,title,landscape,vertical,sequence:'take-'+id}))
    : [{id:look, title:'The Mint', landscape, vertical, sequence}]
  return {
    format:'producer.studio/1', id:showId, title:music?.walkthrough?'Attention Is Currency · Glass Walkthrough':music?'Attention Is Currency · Light Show':five?'Attention Is Currency · Five at The Mint':'Attention Is Currency (AIC) · The Mint',
    hd:false, images,
    design:{
      op:'authorSet', id:setId, layoutTransitionMs:0,
      cameraRoles:{host:{label:'Host', paths:['stage/host'], followCamera:true}},
      looks:[{id:look, layers:[host]}]
    },
    show:{
      set:setId, authority:'local',
      segments:blocks
    },
    sequences:Object.fromEntries(blocks.map(({sequence},i)=>{
      const length = music?{ticks:String(music.breaks[i+1]-music.breaks[i]),rate:30}:duration
      return [sequence,{duration:length, placements:[{
        id:'host-camera', source:'camera', range:{start, duration:length}, sourceIn:start,
        speed:{numerator:1, denominator:1}, looping:false
      }]}] }))
  }
}

async function generateDie(name='die',args=[]) {
  const cwd = await mkdtemp(join(tmpdir(), 'producer-mint-'))
  try {
    const source = fileURLToPath(new URL('./'+name+'.m', import.meta.url))
    const executable = join(cwd, 'die')
    const png = join(cwd, 'die.png')
    const options = {cwd, stdio:['ignore','ignore','inherit']}
    execFileSync('xcrun', ['clang', '-O2', '-fobjc-arc', '-framework', 'Foundation',
      '-framework', 'CoreGraphics', '-framework', 'CoreText', '-framework', 'ImageIO',
      source, '-o', executable], options)
    execFileSync(executable, [png,...args], options)
    return await readFile(png)
  } finally {
    await rm(cwd, {recursive:true, force:true})
  }
}

export async function nativeMint(destination, recipe, five=false) {
  const producer = process.env.PRODUCER_DEV_BINARY
  if (!producer || !isAbsolute(producer)) throw Error('Set PRODUCER_DEV_BINARY to the absolute Producer Dev executable path')
  const settings = recipe === undefined ? {} : JSON.parse(await readFile(recipe, 'utf8'))
  return build(producer, resolve(destination), null, settings, five)
}

async function build(producer, destination, die, settings = {}, five=false) {
  const {music:track,...materials}=settings
  if(track && !five)throw Error('Music lighting requires aic-five')
  const music=track ? await lights(track) : null
  const sprint=music?.sprint
  if(sprint && !isAbsolute(track.board??'')) throw Error('Supply an absolute path to the six-post board')
  const png = die ? await readFile(die) : await generateDie()
  if (png.length < 33 || png.length > 16 * 1024 * 1024 ||
      png.toString('hex', 0, 8) !== '89504e470d0a1a0a') throw Error('Expected a PNG up to 16 MiB')
  const width = png.readUInt32BE(16), height = png.readUInt32BE(20)
  if (!width || !height || width > 4096 || height > 4096 || width * height > 8388608)
    throw Error('Die exceeds the native image budget')
  const inputs = {die:png}
  if(music)inputs['light-track']=music.pixels
  if(five) {
    if(sprint)inputs.posters=await generateDie('posters',[track.board])
    inputs.plates = await generateDie('plates')
    const demo = new URL('./demo-avatar.png',import.meta.url)
    inputs['demo-avatar'] = await readFile(demo).catch(error=>{
      if(error.code!=='ENOENT') throw error
      return readFile(new URL('../../../site/favicon.png',import.meta.url))
    })
    // Empty seats are transparent. Chat identities live only in the active
    // session. Neither the editable Set nor the Show serializes them.
    inputs['audience-seat']=Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAC0lEQVR4nGNgAAIAAAUAAXpeqz8AAAAASUVORK5CYII=', 'base64')
  }
  await mkdir(dirname(destination), {recursive:true})
  const stage = await mkdtemp(join(dirname(destination), '.mint-'))
  try {
    const source = join(stage, 'Studio')
    const roomDir = join(stage, 'Project', 'room')
    const env = {...process.env, PRODUCER_NATIVE_ROOM_HOME:roomDir,
      PRODUCER_NO_AUTO_CAPTURE:'1', PRODUCER_NO_AUTO_MICROPHONE:'1'}
    const run = (...args) => execFileSync(producer, args, {env, stdio:['ignore','pipe','inherit']})
    await mkdir(join(source, 'assets'), {recursive:true})
    await mkdir(dirname(roomDir))
    const images = {}
    for(const [id,data] of Object.entries(inputs)){
      const hash=createHash('sha256').update(data).digest('hex')
      await writeFile(join(source, 'assets', hash+'.png'),data,{flag:'wx'})
      images[id]=hash
    }
    const base=studio(images,five,music)
    const document=sprint?directSprint(base,headlines):base
    const {design}=document
    const board=sprint?JSON.parse(await readFile(track.board,'utf8')):null
    if(sprint){
      if(board.posts.length!==6)throw Error('The timed Sprint edit requires six prints')
      design.carousel={atlas:'posters',count:board.posts.length,layouts:Object.values(pairFor('brand-review'))}
      document.title='Attention Is Currency · Forum'
    }
    design.scene=makeScene({show:five,settings:materials,music,looks:design.looks.map(l=>l.id),
      count:design.carousel?.count})
    await save(join(source,'studio.json'),document)
    run('--build-studio', source, roomDir)
    if(sprint) {
      // Keep only display metadata. All imagery comes from the room atlas.
      const posts=board.posts.map(({number,caption})=>({
        number,caption:typeof caption==='string'?caption.slice(0,512):''
      }))
      await save(join(roomDir,'post-carousel.json'),{hash:images.posters,posts})
    }

    const file = join(roomDir, 'room.json')
    const room = JSON.parse(await readFile(file, 'utf8'))
    const set = room.production.sets[setId]
    if(!room.authoredDesigns?.[setId]?.source?.scene ||
       Object.keys(set.outputGraphs).length!==design.looks.length*2)
      throw Error('Missing compiled scene or saved authoring revision')
    await save(join(source,'set.json'),set)
    const editFile = join(roomDir, 'Editorial', 'current.json')
    const project = JSON.parse(await readFile(editFile, 'utf8'))
    const {showRun,fps} = project.edit
    const expected = five?segments.map(([id])=>id):[look]
    if(showRun.set!==setId || showRun.show!==showId || fps!==30 ||
       showRun.segments.length!==expected.length ||
       !showRun.segments.every((s,i)=>s.segment===expected[i]))
      throw Error('Unexpected show binding')
    const lanes={},marks={}
    const views=sprint?{...sprintViews}:music?{...(music.walkthrough?walkViews:musicViews)}:five?showViews:cameraRun(fps,showRun.segments[0].duration).views
    for(const [i,segment] of showRun.segments.entries()){
      if(music && segment.duration!==music.breaks[i+1]-music.breaks[i])throw Error('Show frame boundaries shifted')
      const pair=sprint?pairFor(segment.segment):{landscape,vertical}
      const {cues,schedule}=sprint?sprintRun(i,segment.duration,pair)
        :music?.walkthrough?walkRun(i,segment.duration,pair,music)
        :music?lightRun(i,segment.duration,pair)
        :five?direct(i,fps,segment.duration,pair):cameraRun(fps,segment.duration)
      lanes[segment.segment]=cues
      segment.cues=schedule
      marks[segment.segment]=schedule
    }
    if(music){
      const report=await addBacking({project,roomDir,wav:track.file,title:track.title})
      const {file,...tuning}=track
      await save(join(source,'light-track.json'),{...report,tuning,curve:music.curve})
    }
    const cameras = sprint ? segments.map(([id])=>pairFor(id).landscape) : [landscape]
    room.setCameras = {[setId]:Object.fromEntries(cameras.map(k=>[k,{views}]))}
    room.showCues = {[showId]:lanes}
    await save(join(source,'camera-run.json'),five?{views,lanes,marks}:{views,cues:lanes[look],schedule:marks[look]})
    await writeFile(editFile, JSON.stringify(project, null, 2) + '\n')
    await writeFile(file, JSON.stringify(room, null, 2) + '\n')
    await mkdir(destination)
    await rename(stage, destination)
  } finally {
    await rm(stage, {recursive:true, force:true})
  }
  return {room:join(destination, 'Project', 'room'), studio:join(destination, 'Studio'),
    set:setId, show:showId, look}
}

if (process.argv[1] && pathToFileURL(process.argv[1]).href === import.meta.url) {
  if (process.argv.length !== 5) throw Error('Usage: node build.mjs PRODUCER NEW_DIRECTORY DIE.png')
  console.log(JSON.stringify(await build(...process.argv.slice(2).map(path => resolve(path)))))
}
