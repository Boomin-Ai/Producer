#!/usr/bin/env node
import {execFileSync} from 'node:child_process'
import {fileURLToPath} from 'node:url'
import {session,contract} from './authoring/session.mjs'
import {reviewVideo} from './authoring/review.mjs'
import {json} from './producer-story.mjs'
import {readdirSync} from 'node:fs'
const [action,path,arg,...rest]=process.argv.slice(2)
async function main(){
  switch(action){
    case 'convert': {
      if(!arg||rest.length>1) throw Error('Use convert PACKAGE.motion NEW_PLAN [BASE_PLAN]')
      const cli=fileURLToPath(new URL('./producer-motion/v2/convert.mjs',import.meta.url))
      execFileSync(process.execPath,[cli,path,arg,...rest],{stdio:'inherit'})
      return
    }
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
