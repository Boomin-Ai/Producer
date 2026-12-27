// Local stdio only. The operator selects input packages and output directory
// at launch. Model arguments cannot supply paths or execute programs.
import {createInterface} from 'node:readline'
import {join} from 'node:path'
import {realpathSync,mkdtempSync,rmSync,lstatSync} from 'node:fs'
import {tmpdir} from 'node:os'
import {execFileSync} from 'node:child_process'
import {geometrySchema,geometryPlan} from './geometry-kit.mjs'
import {session} from './session.mjs'
const object=(properties={},required=[])=>({type:'object',properties,required,additionalProperties:false})
const plan={type:'object',description:'producer.author/1 plan. Call producer_contract for examples.'}
const slug={type:'string',pattern:'^[a-zA-Z0-9][a-zA-Z0-9_-]{0,63}$'}
const liveArgs=object({expected:{type:'object'},operations:{type:'array',minItems:1,maxItems:512,items:{type:'object'}}},['expected','operations'])
const devTools=[
  ['world_example','List built-in worlds, inspect an example by id or write its editable recipe to a fresh slug.json',object({id:slug,slug})],
  ['world_contract','Native world recipe, units, budgets and example',object()],
  ['world_check','Check a native world and return its draw budget',object({recipe:{type:'object'}},['recipe'])],
  ['world_trigger','Record one declared trigger on the timeline in a new editable studio',object({recipe:{type:'object'},id:slug,time:{type:'number',minimum:0},slug},['recipe','id','time','slug'])],
  ['world_pick','Ray pick a moving actor by authored bounds',object({recipe:{type:'object'},ray:{type:'object'}},['recipe','ray'])],
  ['world_build','Create a versioned 1080p Studio and editable timeline in a new folder',object({recipe:{type:'object'},slug},['recipe','slug'])],
  ['world_gallery','Combine local world packages into one new studio with independent editable tabs',object({slug,worlds:{type:'array',items:slug,minItems:2,maxItems:12,uniqueItems:true}},['slug','worlds'])],
  ['geometry','Compile text outlines or an SVG path to an editable Producer plan with beat contacts on the active source. Use producer_preview before applying.',object({recipe:geometrySchema},['recipe'])],
  ['world','Compile a standalone world draft without opening devices. Start from producer_reference with name world.',object({slug,design:{type:'object'}},['slug','design'])],
  ['library','Search editable compositions',object({query:{type:'string'}})],
  ['build','Expand library cues to editable motion entries',object({cues:{type:'array',items:{type:'object'}}},['cues'])],
  ['frame','View both native formats at one frame of source or a draft created here',object({frame:{type:'integer',minimum:0},slug},['frame'])],
]
const liveTools=[
  ['live_inspect','Inspect the opted-in local studio timeline',object()],
  ['live_preview','Validate changes to the open timeline without committing',liveArgs],
  ['live_apply','Apply one reversible batch to the paused private timeline',liveArgs]
]
function toolList(dev,room){return [
  ['reference','List curated timeline and set examples. Choose a name for editable motion and anonymous cuts or a set design. Optional cue selects one composition.',object({name:slug,cue:{type:'string'}})],
  ['contract','Get the authoring contract and operation examples',object()],
  ['inspect','Read timeline, tabs, media, IDs and digest. Library 0 is the active source.',object({library:{type:'integer',minimum:0}})],
  ['words','Read source transcript projected onto a lane',object({lane:{type:'integer'}},['lane'])],
  ['review','Check both orientations for pacing, legibility and timing',object()],
  ['preview','Validate a proposed variant without writing',object({plan},['plan'])],
  ['apply','Save a new editable variant in the selected draft folder',object({plan,slug},['plan','slug'])]
  ,...(dev?devTools:[]),...(room?liveTools:[])
].map(([action,description,inputSchema])=>({name:'producer_'+action,description,inputSchema,
  annotations:{readOnlyHint:!['world','world_build','world_gallery','world_trigger','world_example','apply','live_apply'].includes(action),destructiveHint:false,openWorldHint:false}}))
}
async function frames(input,at){
  if(!Number.isSafeInteger(at)||at<0)throw Error('Expected frame')
  const dir=mkdtempSync(join(tmpdir(),'producer-view-'))
  try{
    const {nativeDelivery}=await import('./native.mjs')
    const {views}=await nativeDelivery(input,join(dir,'preview'),at)
    return views.map(({file})=>({type:'image',mimeType:'image/png',data:execFileSync(process.env.LIVE_TEST_FFMPEG,
      ['-nostdin','-v','error','-i',file,'-vf','scale=960:960:force_original_aspect_ratio=decrease','-frames:v','1','-f','image2pipe','-vcodec','png','-'],
      {maxBuffer:4*1024*1024}).toString('base64')}))
  }finally{rmSync(dir,{recursive:true,force:true})}
}
export async function serve(input,output,libraries,{dev=false}={}){
  const room=dev&&process.env.PRODUCER_AGENT_ROOM
  const tools=toolList(dev,room),drafts=new Map()
  const folder=realpathSync(output)
  const paths=[input,...libraries]
  const lines=createInterface({input:process.stdin,crlfDelay:Infinity})
  for await(const line of lines){
    let msg
    const send=result=>console.log(JSON.stringify({jsonrpc:'2.0',id:msg?.id??null,...result}))
    try {
      if(Buffer.byteLength(line)>8388608) throw Error('Request too large')
      msg=JSON.parse(line)
      if(msg.id===undefined) continue
      if(msg.method==='initialize'){
        const v=msg.params?.protocolVersion
        send({result:{protocolVersion:['2024-11-05','2025-03-26','2025-06-18','2025-11-25'].includes(v)?v:'2025-06-18',
          capabilities:{tools:{}},serverInfo:{name:'producer-editorial',version:'1.0.0'}}})
      } else if(msg.method==='ping') send({result:{}})
      else if(msg.method==='tools/list') send({result:{tools}})
      else if(msg.method==='tools/call'){
        const tool=tools.find(t=>t.name===msg.params?.name)
        if(!tool) throw Error('Unknown tool')
        const action=tool.name.slice(9),a=msg.params.arguments??{}
        if(Object.keys(a).some(k=>!Object.hasOwn(tool.inputSchema.properties,k))) throw Error('Unknown argument')
        const index=a.library??0
        if(!Number.isInteger(index)||!paths[index]) throw Error('Unknown library')
        if(['apply','world','world_build','world_gallery','world_trigger'].includes(action) && (typeof a.slug!=='string'||!new RegExp(slug.pattern).test(a.slug))) throw Error('Invalid draft name')
        const reply=value=>send({result:{content:[{type:'text',text:JSON.stringify(value)}]}})
        if(action.startsWith('world_')){
          const {worldContract,buildWorld,compileWorld}=await import('./native-stage/world.mjs')
          if(action==='world_example'){
            if(a.slug!==undefined&&(typeof a.slug!=='string'||!new RegExp(slug.pattern).test(a.slug)))throw Error('Invalid draft name')
            const {example}=await import('./native-stage/world-library.mjs')
            reply(await example(a.id,a.slug===undefined?undefined:join(folder,a.slug+'.json')))
          }
          if(action==='world_contract')reply(worldContract())
          if(action==='world_check')reply((await compileWorld(a.recipe)).report)
          if(action==='world_build')reply(await buildWorld(a.recipe,join(folder,a.slug)))
          if(action==='world_gallery'){
            if(!Array.isArray(a.worlds)||a.worlds.length<2||a.worlds.length>12||new Set(a.worlds).size!==a.worlds.length)
              throw Error('Choose 2–12 distinct world drafts')
            const inputs=a.worlds.map(name=>{
              if(typeof name!=='string'||!new RegExp(slug.pattern).test(name))throw Error('Invalid draft name')
              const path=join(folder,name)
              for(const dir of [path,join(path,'Studio'),join(path,'Studio','assets')])
                if(!lstatSync(dir).isDirectory())throw Error('Choose local world directories')
              if(!lstatSync(join(path,'Studio','manifest.json')).isFile())throw Error('Expected a local manifest')
              return path
            })
            const {gallery}=await import('./native-stage/world-gallery.mjs')
            reply(await gallery(join(folder,a.slug),inputs))
          }
          if(action==='world_trigger'){
            const {trigger}=await import('./native-stage/world-motion.mjs')
            reply(await buildWorld(trigger(a.recipe,a.id,a.time),join(folder,a.slug)))
          }
          if(action==='world_pick'){
            const {pickActor}=await import('./native-stage/world-motion.mjs')
            reply({hit:pickActor(a.recipe,a.ray)})
          }
          continue
        }
        if(action==='geometry'){
          reply(geometryPlan(a.recipe,session(input)('inspect')));continue
        }
        if(action==='world'){
          if(!a.design?.resonance?.world) throw Error('Expected a world design')
          const {compileScene}=await import('./set.mjs')
          reply(compileScene(a.design,join(folder,a.slug+'.world')));continue
        }
        if(action==='reference'){
          const {reference}=await import('./references.mjs')
          reply(reference(a.name,a.cue));continue
        }
        if(action==='library'||action==='build'){
          const {catalog,buildLibrary}=await import('./library.mjs')
          reply(action==='library'?catalog(a.query):buildLibrary(a.cues));continue
        }
        if(action.startsWith('live_')){
          const {transact}=await import('./live.mjs')
          reply(await transact(room,action==='live_inspect'?null:{...a,preview:action==='live_preview'}));continue
        }
        if(action==='frame'){
          const selected=a.slug===undefined?input:drafts.get(a.slug)
          if(!selected||!lstatSync(selected).isDirectory())throw Error('Unknown draft')
          send({result:{content:await frames(selected,a.frame)}});continue
        }
        const run=session(paths[index],index?[]:libraries)
        const result=run(action,{...a,out:action==='apply'?join(folder,a.slug+'.produceredit'):undefined})
        if(action==='apply')drafts.set(a.slug,join(folder,a.slug+'.produceredit'))
        reply(result)
      } else send({error:{code:-32601,message:'Unknown method'}})
    }catch(e){
      if(msg?.method==='tools/call') send({result:{isError:true,content:[{type:'text',text:e.message}]}})
      else send({error:{code:msg?-32602:-32700,message:e.message}})
    }
  }
}
