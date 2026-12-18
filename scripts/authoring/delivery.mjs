import {resolve,join} from 'node:path'
import {mkdirSync,writeFileSync} from 'node:fs'
import {execFileSync} from 'node:child_process'
import {source,transfer} from '../producer-story.mjs'
import {review,reviewVideo} from './review.mjs'

// Never overwrite an existing room or write to its live session.
export function stage(path,target) {
  const input=source(path)
  const {project,edit}=input
  if(!project) throw Error('Expected producer.project/2')
  transfer(input)
  const report=review(input)
  if(report.errors.length) throw Error(report.errors.join('; '))
  const paths=Object.fromEntries(Object.entries(edit.assets).map(([id,a])=>[id,join(input.dir,'media',a.hash)]))
  const dir=resolve(target)
  mkdirSync(dir,{mode:0o700})
  mkdirSync(join(dir,'Editorial'),{mode:0o700})
  writeFileSync(join(dir,'Editorial','current.json'),JSON.stringify({version:'producer.project/2',project,edit,paths}),{flag:'wx',mode:0o600})
  return {dir,report}
}

// Developer-only acceleration of the existing native compositor delivery test.
// Binaries are chosen by the local operator, never by the edit or MCP client.
export async function render(path,target) {
  const {PRODUCER_DELIVERY_CHECK:check,LIVE_TEST_FFMPEG:ffmpeg,PRODUCER_MOTION_HOST:host}=process.env
  if(!check||!ffmpeg||!host) throw Error('Set PRODUCER_DELIVERY_CHECK, LIVE_TEST_FFMPEG and PRODUCER_MOTION_HOST')
  const {edit}=source(path)
  const {frames}=review({edit})
  if(frames<6||frames>1200||!edit.titles?.some(t=>t.style?.motion?.composition))
    throw Error('Native proof requires a composition and 6–1200 frames. Use Export timeline for other edits.')
  const {dir}=stage(path,target)
  const env={...process.env,PRODUCER_MOTION_PROOF:dir,PRODUCER_MOTION_ROOT:join(dir,'Temp')}
  delete env.PRODUCER_PORTRAIT
  const reports=[]
  for(const view of ['Wide','Tall']){
    if(view==='Tall') env.PRODUCER_PORTRAIT='1'
    execFileSync(check,['--ignored','--nocapture','motion_check_delivery'],{env,stdio:['ignore',2,2]})
    const file=join(dir,view+'.mp4')
    const result=await reviewVideo(file,ffmpeg)
    if(result.orientation!==(view==='Wide'?'landscape':'portrait')) throw Error('Wrong orientation')
    reports.push(result)
  }
  return reports
}
