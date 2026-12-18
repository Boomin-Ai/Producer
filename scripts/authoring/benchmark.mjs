import {stage} from './delivery.mjs'
import {source} from '../producer-story.mjs'
import {readFileSync,writeFileSync} from 'node:fs'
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
  const view=i=>({fps:+fps[i],drawn:+frames[i],missed:+frames[i+2]})
  const landscape=view(1),portrait=view(2),target=+fps[3]
  return {target,landscape,portrait,prepared:false,gaps:gaps?+gaps[1]:null,maxGapMs:gaps?+gaps[2]:null,
    audioClock:play.includes('clock=true'),peakDriftFrames:audio?+audio[1]:null,resyncs:audio?+audio[2]:null,
    sustained:[landscape,portrait].every(v=>v.drawn>0&&v.missed===0&&v.fps>=target)&&gaps?.[1]==='0'}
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
