#!/usr/bin/env node
import {execFileSync} from 'node:child_process'
import {fileURLToPath} from 'node:url'
import {readdirSync} from 'node:fs'
const [action,path,arg,...rest]=process.argv.slice(2)
async function main(){
  if(action==='world')return (await import('./authoring/native-stage/world.mjs')).worldCLI(path,arg,...rest)
  if(action==='studio' && path==='edition'){
    if(!arg || rest.length!==1)throw Error('Use studio edition SET_ID NEW_DIRECTORY')
    return (await import('./authoring/edition/build.mjs')).edition(arg,rest[0])
  }
  if(action==='studio' && path==='summit'){
    if(!arg || arg.startsWith('--') || new Set(rest).size!==rest.length ||
       rest.some(flag=>!['--detailed','--flight-1080'].includes(flag)))
      throw Error('Use studio summit NEW_DIRECTORY [--detailed] [--flight-1080]')
    const fastFlight=rest.includes('--flight-1080')
    return (await import('./authoring/native-stage/valley.mjs')).valley(arg,{detailed:rest.includes('--detailed'),fastFlight,width:fastFlight?1920:undefined})
  }
  if(action==='studio' && ['native-mint','aic-five'].includes(path)){
    if(!arg || rest.length>1) throw Error('Use studio native-mint|aic-five NEW_DIRECTORY [RECIPE.json]')
    const {nativeMint}=await import('./authoring/native-stage/build.mjs')
    return nativeMint(arg,rest[0],path==='aic-five')
  }
  const {session,contract}=await import('./authoring/session.mjs')
  const {reviewVideo}=await import('./authoring/review.mjs')
  const {json}=await import('./producer-story.mjs')
  switch(action){
    case 'studio': return (await import('./authoring/studio.mjs')).studio(path,arg,rest)
    case 'geometry': {
      if(!path||rest.length) throw Error('Use geometry RECIPE.json [SOURCE]')
      const {compileGeometry,geometryPlan}=await import('./authoring/geometry-kit.mjs')
      const recipe=json(path).value
      return arg?geometryPlan(recipe,session(arg)('inspect')):compileGeometry(recipe)
    }
    case 'prepare-motion': {
      if(!path||arg!==undefined) throw Error('Use prepare-motion ROOM')
      const cli=fileURLToPath(new URL('./authoring/prepare_motion.py',import.meta.url))
      return JSON.parse(execFileSync('python3',[cli,path],{encoding:'utf8'}))
    }
    case 'rig': {
      if(!path||arg!==undefined) throw Error('Use rig FILE.json')
      const input=JSON.stringify(json(path).value)
      if(input.length>2000000) throw Error('Rig file is too large')
      const cli=fileURLToPath(new URL('./authoring/rig_bake.py',import.meta.url))
      const motion=JSON.parse(execFileSync('python3',[cli],{input,encoding:'utf8',timeout:120000,maxBuffer:32<<20}))
      const {applyMotion}=await import('./authoring/motion.mjs')
      applyMotion({edit:{clips:[],titles:[]}},motion)
      return {motion}
    }
    case 'reference': return (await import('./authoring/references.mjs')).reference(path,arg)
    case 'pulse': return (await import('./authoring/pulse.mjs')).pulse(path,arg,...rest)
    case 'serve-dev': return (await import('./authoring/mcp.mjs')).serve(path,arg,rest,{dev:true})
    case 'library': return (await import('./authoring/library.mjs')).library(process.argv.slice(3))
    case 'set': return (await import('./authoring/set.mjs')).makeSet(path,arg,...rest)
    case 'set-check': return (await import('./authoring/set.mjs')).checkSet(path,arg,...rest)
    case 'frame': case 'export': {
      if(!arg || rest.length!==(action==='frame'?1:0)) throw Error('Use frame SOURCE NEW_DIR FRAME or export SOURCE NEW_DIR')
      return (await import('./authoring/native.mjs')).nativeDelivery(path,arg,rest[0])
    }
    case 'live': {
      const {transact}=await import('./authoring/live.mjs')
      if(path==='inspect'&&arg&&!rest.length) return transact(arg)
      if(!['preview','apply'].includes(path)||!arg||rest.length!==2) throw Error('Use live inspect ROOM or live preview|apply ROOM STATE.json OPS.json')
      return transact(arg,{expected:json(rest[0]).value.expected,operations:json(rest[1]).value,preview:path==='preview'})
    }
    case 'convert': {
      if(!arg||rest.length>1) throw Error('Use convert PACKAGE.motion NEW_PLAN [BASE_PLAN]')
      const cli=fileURLToPath(new URL('./producer-motion/v2/convert.mjs',import.meta.url))
      execFileSync(process.execPath,[cli,path,arg,...rest],{stdio:'inherit'})
      return
    }
    case 'verify': return (await import('./authoring/benchmark.mjs')).verify(path,arg,rest[0])
    case 'benchmark': return (await import('./authoring/benchmark.mjs')).benchmark(path,arg)
    case 'contract': case '--help': case undefined: return contract
    case 'projects': return readdirSync(path??'.',{withFileTypes:true}).filter(d=>d.isDirectory()&&d.name.endsWith('.produceredit')).map(d=>d.name)
    case 'stage': case 'render': return (await import('./authoring/delivery.mjs'))[action](path,arg)
    case 'review-video': return reviewVideo(path,arg??'ffmpeg')
    case 'serve': return (await import('./authoring/mcp.mjs')).serve(path,arg,rest)
    case 'apply': case 'preview': {
      const out=action==='apply'?rest.shift():undefined
      return session(path,rest)(action,{plan:json(arg).value,out})
    }
    default: return session(path)(action,{lane:Number(arg)})
  }
}
try {
  const result=await main()
  if(result!==undefined) console.log(JSON.stringify(result,null,2))
  if((result?.report??result)?.errors?.length) process.exitCode=2
} catch(error){ console.error(error.message);process.exitCode=1 }
