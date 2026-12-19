import {stage} from './delivery.mjs'
import {source} from '../producer-story.mjs'
import {readFileSync,writeFileSync,mkdirSync} from 'node:fs'
import {join,isAbsolute} from 'node:path'
import {execFileSync} from 'node:child_process'

export function playbackReport(log){
  const play=log.split('\n').find(s=>s.startsWith('play '))
  const fps=play?.match(/Last play L \/ P", "([\d.]+) \/ ([\d.]+) fps · target (\d+)/)
  const frames=play?.match(/Frames", "(\d+) \/ (\d+) drawn · (\d+) \/ (\d+) missed/)
  const gaps=play?.match(/Pacing", "(\d+) gaps? · (\d+) ms max/)
  const audio=play?.match(/A\/V clock", "(\d+)f peak · (\d+) resyncs?/)
  if(!fps||!frames||!log.includes('prepared=false')||!log.includes('1920, 1080')||
      !log.includes('1080, 1920')||!log.trimEnd().endsWith('done')) throw Error('Incomplete 1080p playback report. Check screen.txt')
  const counts=play.match(/frame=(\d+)\/(\d+)/)
  const interactions=Object.fromEntries([...log.matchAll(/\("(Edit|Scrub)", "p95 ([\d.]+) ms · (\d+) of (\d+) drawn/g)].map(([,name,p95,drawn,total])=>[name.toLowerCase(),{p95Ms:+p95,drawn:+drawn,total:+total}]))
  const sample=log.split('\n').find(l=>l.startsWith('pacing-us '))
  const pacing=sample&&JSON.parse(sample.slice('pacing-us '.length))
  if(sample&&(!Array.isArray(pacing)||pacing.length!==2||pacing.some((v,i)=>
    v?.intervals!==Math.max(0,+frames[i+1]-1)||!Array.isArray(v.gapIntervals)||
    (v.intervals>0&&![v.p95us,v.p99us,v.maxUs].every(Number.isSafeInteger)))))
    throw Error('Incomplete per-view timing data')
  const view=i=>({fps:+fps[i],drawn:+frames[i],missed:+frames[i+2],...(pacing?{pacing:pacing[i-1]}:{})})
  const landscape=view(1),portrait=view(2),target=+fps[3]
  return {target,landscape,portrait,interactions,prepared:false,gaps:gaps?+gaps[1]:null,maxGapMs:gaps?+gaps[2]:null,
    audioClock:play.includes('clock=true'),peakDriftFrames:audio?+audio[1]:null,resyncs:audio?+audio[2]:null,
    sustained:target===30&&!!counts&&+counts[1]===+counts[2]&&[landscape,portrait].every(v=>v.drawn===+counts[2]&&v.drawn>0&&v.missed===0&&v.fps>=target)
      &&(!pacing||pacing.every(v=>v.gapIntervals.length===0&&v.maxUs<=50000))&&gaps?.[1]==='0'&&(!play.includes('clock=true')||!!audio&&+audio[1]<=1&&+audio[2]===0)}
}

export function benchmark(path,target){
  const app=process.env.PRODUCER_DEV_BINARY
  if(!app||!isAbsolute(app)) throw Error('Set PRODUCER_DEV_BINARY to an absolute Dev executable path')
  const {edit}=source(path)
  if(edit.fps!==30||edit.titles.some(t=>t.style?.motion?.design==='web')) throw Error('Expected a portable native 30 fps edit')
  const {dir,report}=stage(path,target)
  if(report.frames<30||report.frames>1200) throw Error('Use 30 through 1200 frames')
  const file=join(dir,'Editorial/current.json')
  const doc=JSON.parse(readFileSync(file))
  doc.project.tabs=doc.project.tabs.filter(t=>t.id===doc.project.active)
  doc.edit.name='Playback test'
  writeFileSync(file,JSON.stringify(doc))
  const env={...process.env,PRODUCER_NATIVE_ROOM_HOME:dir,PRODUCER_DEV_MOTION_BENCH:'screen',
    PRODUCER_NO_AUTO_MICROPHONE:'1',PRODUCER_NO_AUTO_CAPTURE:'1'}
  delete env.PRODUCER_AGENT_ROOM
  delete env.PRODUCER_DEV_CHECK_CAMERAS
  execFileSync(app,[],{env,timeout:110000,stdio:['ignore','ignore',2]})
  return playbackReport(readFileSync(join(dir,'screen.txt'),'utf8'))
}

// Aggregate all trials so a single favorable scheduling phase cannot hide a regression.
export function verify(path,dir,runs='3'){
  if(!/^[1-9]$/.test(runs))throw Error('Use 1–9 runs')
  const {edit}=source(path)
  const solo=Object.values(edit.lanes??{}).some(l=>l.solo)
  const audible=edit.clips.some(c=>!c.muted&&edit.assets[c.asset]?.audio&&!edit.lanes?.[c.lane]?.muted&&(!solo||edit.lanes?.[c.lane]?.solo))
  mkdirSync(dir,{mode:0o700})
  const trials=[]
  for(let n=1;n<=Number(runs);n++){
    const r=benchmark(path,join(dir,'trial-'+n))
    if(audible&&!r.audioClock)r.sustained=false
    trials.push(r)
    writeFileSync(join(dir,'trial-'+n+'.json'),JSON.stringify(r,null,2),{flag:'wx'})
  }
  const passed=trials.filter(t=>t.sustained).length
  const errors=passed===trials.length?[]:['One or more trials missed the pacing or audio target']
  const summary={timer:process.env.PRODUCER_DEV_STRESS_TIMER!==undefined?'stress-16ms':'studio',passed,trials,errors}
  writeFileSync(join(dir,'summary.json'),JSON.stringify(summary,null,2),{flag:'wx'})
  return summary
}
