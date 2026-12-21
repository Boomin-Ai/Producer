// Aggregate private Dev set-check reports. This tool never opens devices or reads the pictures.
import {readFileSync} from 'node:fs'
import {join} from 'node:path'
import {pathToFileURL} from 'node:url'

export function evaluate(r){
  const seconds=r.seconds, hz=r.targetFps
  if(!Number.isFinite(seconds)||seconds<3||hz!==30)throw Error('Expected a 30 fps live measurement')
  const failures=[]
  const check=(ok,reason)=>{if(!ok)failures.push(reason)}
  const views={}
  for(const [index,name] of ['landscape','portrait'].entries()){
    const v=r[name]
    check(v.width===(index?1080:1920)&&v.height===(index?1920:1080),name+' size')
    check(r.cameraDrawSamples?.[index]>0,name+' camera')
    check(Number.isInteger(v.unique)&&v.unique>0&&v.unique===v.published&&v.nonIncreasingPts===0&&v.unobserved===0,name+' delivery')
    check(Math.abs(v.unique-seconds*hz)<1,name+' rate')
    check(v.ptsGapsOver50Ms===0&&v.observedGapsOver50Ms===0,name+' pacing')
    views[name]={published:v.published,observed:v.unique,fps:v.unique/seconds,maxPtsMs:v.maxPtsGapMs,maxDeliveryMs:v.maxObservedGapMs}
  }
  const m=r.microphone
  check(r.camera.unique>0&&m.frames>0&&m.motionResponse.changes>0&&m.motionResponse.max>0,'camera or microphone motion')
  check(m.queueFullFrames===0&&m.contendedFrames===0&&m.droppedFrames===m.overlapFrames,'audio losses beyond trimmed overlaps')
  check(r.skippedRenderDeadlines===0&&r.refusedFrames===0,'render budget')
  return {set:r.set,seconds,recording:r.recording,streaming:r.streaming,...views,
    micPeak:m.motionResponse.max,trimmedAudioSamples:m.overlapFrames,deadlines:r.skippedRenderDeadlines,
    refused:r.refusedFrames,pass:!failures.length,failures}
}

if(process.argv[1]&&import.meta.url===pathToFileURL(process.argv[1]).href){
  const [folder,run]=process.argv.slice(2)
  if(!run)throw Error('Use node scripts/benchmark-worlds.mjs FOLDER RUN')
  const reports=['frequency','after-hours','bloom','monolith','liquid-gold'].map(id=>{
    const r=JSON.parse(readFileSync(join(folder,id,run,'report.json'),'utf8'))
    if(r.set!==id)throw Error('Unexpected set for '+id)
    return evaluate(r)
  })
  console.log(JSON.stringify(reports,null,2))
  if(reports.some(r=>!r.pass))process.exitCode=1
}
