import {readFileSync} from 'node:fs'
import {randomUUID} from 'node:crypto'
import {source,words,write,transfer,checkTree,fields,label,int,color,list,motionKinds,layerBounds} from '../producer-story.mjs'
import {applyEdits,editExamples} from './edits.mjs'
import {applyMotion,motionExamples} from './motion.mjs'
import {geometrySchema} from './geometry-kit.mjs'
import {sceneGraphSchema} from './scene-graph.mjs'
import {review} from './review.mjs'

export const contract = {
  world:{format:'producer.world/1',docs:'scripts/authoring/native-stage/WORLDS.md',devTools:['world_example','world_contract','world_check','world_build','world_gallery','world_pick','world_trigger'].map(n=>'producer_'+n),fps:30,units:'metres, seconds, degrees'},
  version:'producer.author/1', units:'integer frames, end exclusive',
  studio:{source:'producer.studio/1',surface:'frameSheet',frames:[1,256],maxDimension:4096,trust:'Only render local reviewed HTML. Runtime loads content-addressed PNG textures.',documentation:'docs/MOTION-STUDIO.md'},
  commands:['studio init NEW_SOURCE','studio physical SOURCE NEW_HOUSE','studio screens SOURCE NEW_WEB','studio prepare SOURCE HOUSE WEB NEW_BUNDLE','studio compile BUNDLE NEW_ROOM','geometry RECIPE.json [SOURCE]','prepare-motion ROOM','rig FILE.json','verify SOURCE NEW_DIR [RUNS]','pulse SOURCE CLIP_ID PROPERTY LOW HIGH','serve-dev SOURCE NEW_OR_EXISTING_DRAFT_DIR [LIB...]','library [list [SEARCH] | get NAME [OPTIONS.json] | build CUES.json]','frame SOURCE NEW_DIR FRAME','export SOURCE NEW_DIR','set SOURCE NEW_DIR [SET_ID] [--with-timeline] [--timed] [--sources=camera,rtc-guest] [--show]','set --scene undertow|resonance|DESIGN.json NEW_DIR','reference list|NAME [CUE]','set-check FOLDER NEW_DIR [--live LOOK SECONDS]','live inspect ROOM','live preview|apply ROOM STATE.json OPS.json','convert PACKAGE.motion NEW_PLAN [BASE_PLAN]','projects DIR','benchmark SOURCE NEW_ROOM','inspect SOURCE','words SOURCE LANE','review SOURCE','preview SOURCE PLAN [LIB...]','apply SOURCE PLAN OUTPUT [LIB...]','stage SOURCE NEW_ROOM','render SOURCE NEW_FOLDER','review-video FILE [FFMPEG]','serve SOURCE OUTPUT_DIR [LIB...]'],
  motionKinds,motionProperties:layerBounds,sceneGraph:sceneGraphSchema,
  geometry:{recipe:geometrySchema,example:{text:'PRODUCER',bpm:120},usage:'Use geometry RECIPE.json SOURCE for an author plan, omit SOURCE for editable motion and contacts. See docs/MOTION-GEOMETRY.md.'},
  pressure:'Use reference pressure for the speaker or pressure-live for a set. Key detail on hits. See docs/MOTION-KIT.md for speaker, filaments, embers and horizon.',
  world:'Start with reference world. See docs/MOTION-WORLDS.md. Only explicit set-check --live opens FaceTime and microphone and saves two private stills.',
  anchor:'Replace start with atWord:{lane:-2,text:"producer",occurrence:1,offset:0} or atBeat:{name:"drop",offset:0} and plan.beats:{drop:60}',
  output:'New portable project with original tabs plus one active variant. No live output.',
  example:{version:'producer.author/1',expected:'<inspect.sha256>',name:'Hook B',
    profile:{accent:'#DDFF43',font:'bold',attack:4,safeMargin:0.05},
    edits:[],motion:[{id:'hook',text:'Make it.',start:0,duration:30,effect:'rise'}]},
  presets:['electric','editorial','noir','citrus','ocean'],editExamples,motionExamples, effects:['pop','slide','fade','rise','none','punch'],
  assembly:'Optional shots replaces the active picture and title selection. Use {clip,id,start,lane,duration,sourceIn,fit} or {title,id,start}. library:1 selects first extra package. Omit library for source. Include audio clips explicitly.'
}
export function inspect(input) {
  const {project,edit,sha256}=input
  return {sha256,fps:edit.fps,name:edit.name,active:project.active,
    tabs:project.tabs.map(t=>({id:t.id,name:t.edit?.name??edit.name,closed:t.closed})),
    clips:edit.clips.map(({id,asset,lane,start,duration,sourceIn,transform,portrait,crop,gainDb,muted})=>({id,media:edit.assets[asset].name,lane,start,duration,sourceIn,transform,portrait,crop,gainDb,muted})),
    titles:edit.titles?.map(({id,text,start,duration,style,x,y,size})=>({id,text,start,duration,x,y,size,portrait:style?.portrait,keys:style?.keys,composition:style?.motion?.composition})),
    media:Object.values(edit.assets).map(({id,name,frames,video,audio})=>({id,name,frames,video,audio}))}
}
export function session(path,libraries=[]) {
  const inputs=[path,...libraries].map(source)
  const input=inputs[0]
  if (!input.project) throw Error('Use a multi-timeline producer.project/2 package')
  return function run(action,args={}) {
    if(action==='contract') return contract
    if(action==='inspect') return inspect(input)
    if(action==='words') return words(input.edit,args.lane)
    if(action==='review') return review(input,args.profile)
    if(!['preview','apply'].includes(action)) throw Error('Unknown action')
    const plan=args.plan
    checkTree(plan)
    fields(plan,['version','name','expected','preset','profile','shots','edits','motion','libraries','beats','proof'],'plan')
    if(plan.version!==contract.version || plan.expected!==input.sha256 || source(path).sha256!==input.sha256)
      throw Error('Invalid version or stale source. Inspect again.')
    label(plan.name,120,'name')
    if(plan.preset!==undefined && !contract.presets.includes(plan.preset)) throw Error('Unknown preset')
    const defaults=plan.preset?JSON.parse(readFileSync(new URL('./profiles/'+plan.preset+'.json',import.meta.url))):{}
    const profile={...defaults,...plan.profile}
    fields(profile,['accent','font','attack','safeMargin','hookSeconds','maxShotSeconds','maxReadingCps'],'profile')
    if(profile.accent) color(profile.accent,'accent')
    if(profile.font && !['sans','mono','bold','italic','serif'].includes(profile.font)) throw Error('Unknown font')
    if(profile.attack!=null) int(profile.attack,1,120,'attack')
    for(const k of ['safeMargin','hookSeconds','maxShotSeconds','maxReadingCps'])
      if(k in profile && (!Number.isFinite(profile[k])||profile[k]<=0||profile[k]>(k==='safeMargin'?.49:600))) throw Error('Invalid '+k)
    const project=structuredClone(input.project),edit=structuredClone(input.edit)
    const tab=project.tabs.find(t=>t.id===project.active)
    tab.edit={...input.edit,assets:{}}
    project.active=randomUUID()
    project.id=randomUUID()
    project.tabs.push({id:project.active,closed:false,view:{...tab.view,position:0,selected:null,title:null,first:0,y:0,zoom:0}})
    edit.name=plan.name
    edit.revision=0
    const doc={version:'producer.project/2',project,edit}
    const media=new Set(input.media),origins=new Map()
    if(plan.shots){
      edit.clips=[]; edit.titles=[]; edit.lanes={}; delete edit.groups
      for(const shot of list(plan.shots,1,4096,'shots')){
        fields(shot,['library','id','clip','title','start','duration','lane','resetTransform','sourceIn','fit'],'shot')
        const i=int(shot.library??0,0,inputs.length-1,'library'),lib=inputs[i]
        if(i && plan.libraries?.[i-1]!==lib.sha256) throw Error('Stale library')
        if(lib.edit.fps!==edit.fps || !!shot.clip===!!shot.title) throw Error('Choose one item at matching fps')
        const items=shot.clip?lib.edit.clips:lib.edit.titles
        const item=structuredClone(items.find(t=>t.id===(shot.clip??shot.title)))
        if(!item) throw Error('Missing shot '+JSON.stringify(shot))
        item.id=shot.id??item.id
        item.start=int(shot.start??item.start,0,86400*edit.fps,'start')
        item.duration=int(shot.duration??item.duration,1,86400*edit.fps,'duration')
        if(shot.clip){
          const asset=lib.edit.assets[item.asset]
          if(edit.assets[item.asset] && edit.assets[item.asset].hash!==asset.hash) throw Error('Media ID conflict')
          edit.assets[item.asset]=asset
          if(!media.has(asset.hash)) origins.set(asset.hash,lib.dir)
          media.add(asset.hash)
          if(shot.resetTransform===true) item.transform={}
          if(shot.sourceIn!==undefined) item.sourceIn=int(shot.sourceIn,0,asset.frames,'sourceIn')
          if(shot.fit!==undefined){
            if(!asset.video || typeof shot.fit!=='boolean') throw Error('Expected a visual shot and boolean fit')
            item.transform={...item.transform,fit:shot.fit}
          }
          item.lane=int(shot.lane??item.lane,-8,8,'lane')
          if(!item.lane || (item.sourceIn??0)+item.duration>asset.frames) throw Error('Out of bounds '+item.id)
          edit.clips.push(item)
        } else edit.titles.push(item)
      }
    }
    if(plan.shots||plan.edits!==undefined) applyEdits(doc,list(plan.edits??[],0,4096,'edits'))
    const cues=list(plan.motion??[],0,4096,'motion').map(c=>{
      if(c.atBeat){
        const {name,offset=0}=c.atBeat
        if(!Object.hasOwn(plan.beats??{},name)||!Number.isSafeInteger(plan.beats[name])||!Number.isSafeInteger(offset)||c.start!==undefined) throw Error('Invalid beat '+name)
        const {atBeat,...rest}=c
        c={...rest,start:plan.beats[name]+offset}
      }
      if(c.atWord){
        const {lane,text,occurrence=1,offset=0}=c.atWord
        const normalized=s=>s.toLowerCase().replace(/[^\p{L}\p{N}]/gu,'')
        const hit=words(doc.edit,lane).filter(w=>normalized(w.text)===normalized(text))[occurrence-1]
        if(!hit || c.start!==undefined || !Number.isInteger(offset)) throw Error('Invalid word anchor '+text)
        const {atWord,...rest}=c
        c={...rest,start:hit.start+offset}
      }
      return c.text?{font:profile.font??'bold',attack:Math.min(profile.attack??5,c.duration),...c}:c
    })
    if(cues.length) applyMotion(doc,cues,profile)
    const ids=new Set()
    for(const item of [...doc.edit.clips,...doc.edit.titles??[]]){
      label(item.id,128,'item ID')
      if(ids.has(item.id)) throw Error('Duplicate ID '+item.id)
      ids.add(item.id)
    }
    list(project.tabs,1,64,'tabs')
    checkTree(doc)
    const content=JSON.stringify(doc)
    if(Buffer.byteLength(content)>8388608) throw Error('Project too large')
    const report=review(doc,profile)
    // A declared proof is a timing check. It cannot judge the pixels.
    for(const rule of list(plan.proof??[],0,512,'proof')){
      fields(rule,['lane','word','clip','tolerance'],'proof')
      const tolerance=int(rule.tolerance??0,0,edit.fps*5,'tolerance')
      label(rule.word,128,'proof word')
      const spoken=words(doc.edit,rule.lane).filter(w=>w.text.toLowerCase().includes(rule.word.toLowerCase()))
      const clips=doc.edit.clips.filter(c=>c.id===rule.clip && c.lane>0 && doc.edit.assets[c.asset].video && !doc.edit.lanes[c.lane]?.hidden)
      if(!spoken.length || !spoken.some(w=>clips.some(c=>c.start<w.end+tolerance && c.start+c.duration>w.start-tolerance)))
        report.warnings.push('Check visual proof for '+rule.word+' on '+rule.clip)
    }
    const pkg={...input,media,origins}
    if(action==='apply'){
      if(report.errors.length) throw Error(report.errors.join('; '))
      write(args.out,pkg,content)
    } else transfer(pkg)
    return {name:plan.name,written:action==='apply',tabs:project.tabs.length,clips:doc.edit.clips.length,titles:doc.edit.titles.length,report}
  }
}
