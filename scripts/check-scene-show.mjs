// Private integration fixture. No pre-existing rooms or external media required.
import assert from 'node:assert/strict'
import {execFileSync} from 'node:child_process'
import {createHash, randomUUID} from 'node:crypto'
import {copyFileSync, mkdirSync, readFileSync, writeFileSync, cpSync} from 'node:fs'
import {join, resolve} from 'node:path'

const args = process.argv.slice(2).map(s=>resolve(s))
assert.equal(args.length,3,'Pass the Dev .app, a new directory and the desktop Rust test executable')
const [app,dir,tests] = args
mkdirSync(dir)
const host=join(app,'Contents/Resources/ProducerMotion')
const ffmpeg=join(app,'Contents/MacOS/ffmpeg')
const env={...process.env,PRODUCER_MOTION_HOST:host,LIVE_TEST_FFMPEG:ffmpeg,
  PRODUCER_NO_AUTO_CAPTURE:'1',PRODUCER_NO_AUTO_MICROPHONE:'1',PRODUCER_DEV_PANEL_DEMO:'1',
  PRODUCER_NATIVE_ROOM_HOME:join(dir,'home')}
for(const key of ['PRODUCER_AGENT_ROOM','PRODUCER_DEV_CHECK_CAMERAS','PRODUCER_DEV_MOTION_BENCH'])delete env[key]
const run=(exe,...argv)=>execFileSync(exe,argv,{env,cwd:dir,timeout:150000,encoding:'utf8'})
const cli=(...argv)=>JSON.parse(run(join(host,'author/producer'),...argv))
const save=(file,value)=>writeFileSync(join(dir,file),JSON.stringify(value))
const load=file=>JSON.parse(readFileSync(join(dir,file),'utf8'))
const tab=()=>({id:randomUUID(),closed:false,view:{}})
const edit=name=>({name,fps:30,revision:0,assets:{},clips:[],titles:[]})
const active=tab()
const project={id:randomUUID(),name:'Gimbal',active:active.id,tabs:[active]}
const blank='Blank.produceredit', source='Gimbal.produceredit', recorded='Recorded.produceredit'
mkdirSync(join(dir,blank,'media'),{recursive:true})
save(blank+'/edit.json',{version:'producer.project/2',project,edit:edit('Blank')})
const {motion}=cli('reference','gimbal')
save('plan.json',{version:'producer.author/1',name:'Gimbal',expected:cli('inspect',blank).sha256,motion})
cli('apply',blank,'plan.json',source)
const exported=cli('export',source,'Movies')
assert.deepEqual(exported.errors,[])
assert.equal(exported.views.length,2)
const asset=file=>{
  const hash=createHash('sha256').update(readFileSync(join(dir,file))).digest('hex')
  return {id:'media-'+hash.slice(0,40),name:file.split('/').pop(),hash,frames:180,video:true,
    audio:false,width:1920,height:1080,words:[]}
}
// Drive the screen of the second shot with the first shot's actual exported frames.
run(ffmpeg,'-v','error','-i','Movies/Wide.mp4','-map','0:v:0','-an','-c','copy','Insert.mov')
const input=asset('Insert.mov')
const scene=cli('reference','gimbal-live').materials.display.scene
const doc=load(source+'/edit.json')
const original=structuredClone(doc.edit)
doc.project.id=randomUUID()
doc.edit.name='Recorded'
doc.edit.assets[input.id]=input
Object.assign(doc.edit.titles[0].style.motion,{world:scene,inputs:[input.id]})
mkdirSync(join(dir,recorded,'media'),{recursive:true})
copyFileSync(join(dir,'Insert.mov'),join(dir,recorded,'media',input.hash))
save(recorded+'/edit.json',doc)
for(const frame of [135,12])assert.deepEqual(cli('frame',recorded,'Seek'+frame,String(frame)).errors,[])
const linked=cli('set',recorded,'Linked','gimbal-live','--timed','--sources=camera','--with-timeline','--show')
const rehearsal=load('Linked/room/room.json')
const linkedEdit=load('Linked/room/Editorial/current.json')
assert.equal(linkedEdit.project.active,linked.linkedTimeline.tab)
assert.equal(rehearsal.motionLink.tab,linkedEdit.project.active)
assert.equal(rehearsal.motionLink.project,linkedEdit.project.id)
assert.equal(rehearsal.roomScenes[rehearsal.activeScene].mountedShow,linked.show.id)
assert.equal(rehearsal.workspace.panels.timeline.visible,true)
const scheduled=linkedEdit.project.tabs.find(t=>t.id===linked.show.tab).edit.showRun
assert.deepEqual(scheduled.segments.map(s=>s.duration),[180,150,180,150,180])
assert.deepEqual(scheduled.segments.map(s=>s.segment),rehearsal.production.shows[scheduled.show].segments.map(s=>s.id))
assert.equal(scheduled.set,linked.id)
assert.equal(load('Linked/design.json').materials.display.clock,'timeline')
assert.equal(cli('inspect',recorded).active,linkedEdit.project.active)
cli('set',recorded,'Set','gimbal-live','--timed','--sources=camera')
const design=load('Set/design.json')
assert.deepEqual(design.materials.display.scene,scene)
assert.deepEqual(design.materials.display.sources,['camera'])
assert.ok(!JSON.stringify(design).includes(input.hash))

// Assemble only the private test room. The room and set were compiled by the installed CLI.
const studio=join(dir,'Studio')
cpSync(join(dir,'Set/room'),studio,{recursive:true})
const room=load('Studio/room.json')
const set='gimbal-live',show='gimbal-show'
const shots=[['open','stage',8],['screen','showcase',12],['solo','host',6],
  ['news','headline',6],['end','stage',13]]
const pair=name=>({landscape:name+'-landscape',vertical:name+'-vertical'})
room.production.shows[show]={set,authority:'local',segments:shots.map(([id,name])=>({
  id,title:name,sequence:'main',...pair(name)}))}
room.mountedLayout=pair('stage')
Object.assign(room.roomScenes[room.activeScene],{mountedShow:show,mountedLayout:room.mountedLayout})
room.lastShowSegments={[show]:'open'}
room.workspace.desks.active=room.workspace.desks.entries.find(d=>d.editing).id
room.workspace.panels.timeline.visible=true
room.workspace.docks.bottom.active='timeline'
save('Studio/room.json',room)
mkdirSync(join(studio,'Inputs'))
for(const role of ['camera','screen'])copyFileSync(join(dir,'Movies/Wide.mp4'),join(studio,'Inputs',role+'.mp4'))
mkdirSync(join(studio,'Editorial'),{recursive:true})
const runEdit=edit('Gimbal Show')
runEdit.showRun={set,show,segments:shots.map(([segment,,seconds])=>({segment,duration:30*seconds,cues:{}}))}
runEdit.assets=doc.edit.assets
doc.edit.assets={}
runEdit.clips.push({id:'cutaway',asset:input.id,start:420,sourceIn:0,duration:90,lane:1,muted:false,
  gainDb:0,fadeIn:0,fadeOut:0,videoIn:0,videoOut:0,crop:{x:0,y:0,w:1,h:1},portrait:null,transition:null,
  grade:{exposure:0,contrast:0,saturation:0,warmth:0,tint:0,shadows:[0,0,0],midtones:[0,0,0],highlights:[0,0,0]}})
project.tabs.unshift({...tab(),edit:original},{...tab(),edit:doc.edit})
save('Studio/Editorial/current.json',{version:doc.version,project,edit:runEdit,paths:{[input.id]:join(dir,'Insert.mov')}})
env.PRODUCER_SHOW_LANE_CAPTURE=join(dir,'checks')
mkdirSync(env.PRODUCER_SHOW_LANE_CAPTURE)
const result=run(tests,'--exact','engine::show_preview::native_run_pictures_and_insert','--nocapture')
assert.match(result,/test result: ok\. 1 passed/)
console.log(result.trim())
