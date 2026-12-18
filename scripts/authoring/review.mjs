import {validItemId} from './ids.mjs'
import {execFile} from 'node:child_process'
import {promisify} from 'node:util'
import {resolve} from 'node:path'
import {stat} from 'node:fs/promises'

const frame = n => Number.isSafeInteger(n) && n >= 0
const orientations = {landscape:16/9, portrait:9/16}
const end = item => item.start + item.duration

// Estimates are advisory. A font, mask or a deliberate hold can change the result.
export function review(project, profile={}) {
  const edit = project.edit ?? project
  const {fps, clips=[], titles=[], lanes={}, assets={}} = edit
  const {safeMargin=.05,hookSeconds=2,maxShotSeconds=4,maxReadingCps=22} = profile
  const errors=[], warnings=[], visual=[], audible=[], ids=new Set()
  if (!frame(fps) || !fps || fps>120) errors.push('Invalid timeline fps')
  const solo = Object.values(lanes).some(lane=>lane.solo)
  let frames=0
  function accept(item) {
    if (!validItemId(item.id)) errors.push('Invalid timeline ID '+item.id+' (start with a lowercase letter and use lowercase letters, digits or hyphens, 64 characters maximum)')
    else if (ids.has(item.id)) errors.push('Missing or duplicate ID '+item.id)
    ids.add(item.id)
    if (!frame(item.start) || !frame(item.duration) || !item.duration || !frame(end(item))) {
      errors.push(item.id+' has invalid timing')
      return false
    }
    frames=Math.max(frames,end(item))
    return true
  }
  for (const clip of clips) {
    if (!accept(clip)) continue
    const asset=assets[clip.asset], lane=lanes[clip.lane] ?? {}
    if (!asset) { errors.push(clip.id+' has no source asset'); continue }
    if (!frame(clip.sourceIn) || clip.sourceIn+clip.duration>asset.frames)
      errors.push(clip.id+' exceeds source range')
    if (asset.audio && !clip.muted && !lane.muted && (!solo || lane.solo)) {
      audible.push(clip)
      if (clip.gainDb>0) warnings.push(clip.id+' has positive gain, check mixed peak')
    }
    if (!asset.video || clip.lane<=0 || lane.hidden) continue
    visual.push(clip)
    if (clip.duration>maxShotSeconds*fps) warnings.push(clip.id+' is a long shot, check pacing')
    for (const view of Object.keys(orientations)) {
      const {x,y,w,h}=(view==='portrait' && clip.portrait) || clip.crop || {}
      if (![x,y,w,h].every(Number.isFinite) || x<0 || y<0 || w<=0 || h<=0 || x+w>1.000001 || y+h>1.000001)
        errors.push(clip.id+' invalid '+view+' crop')
    }
  }
  for (const title of titles) {
    if (!accept(title)) continue
    visual.push(title)
    if (title.style?.motion) continue
    const lines=title.text.split('\n')
    if (title.text.length*fps/title.duration>maxReadingCps) warnings.push(title.id+' may read too fast')
    for (const [view,ratio] of Object.entries(orientations)) {
      const {x,y,size}={...title,...(view==='portrait' && title.style?.portrait)}
      const width=Math.max(...lines.map(l=>Array.from(l).length))*size*.55/ratio
      const left=x-width*({left:0,right:1}[title.style?.align] ?? .5)
      const halfHeight=lines.length*size*.6
      if (left<safeMargin || left+width>1-safeMargin || Math.min(y,1-y)<safeMargin+halfHeight)
        warnings.push(title.id+' may exceed '+view+' safe area')
      if (size<.022) warnings.push(title.id+' small text in '+view)
    }
  }
  if (!frames) errors.push('Empty timeline')
  if (!audible.length) warnings.push('No audible clips')
  let cursor=0
  visual.sort((a,b)=>a.start-b.start)
  for (const item of visual) {
    if (item.start>cursor) warnings.push('Visual gap at frames '+cursor+'–'+(item.start-1))
    cursor=Math.max(cursor,end(item))
  }
  if (cursor<frames) warnings.push('No visuals from frame '+cursor+' to end')
  if (!visual.some(v=>v.start<hookSeconds*fps && (v.start>0 || end(v)<=hookSeconds*fps || v.text)))
    warnings.push('No early title or cut, check opening hook')
  return {errors,warnings,frames,fps,orientations:Object.keys(orientations),audibleClips:audible.length}
}

// Only decode self-contained local movies. Never accept a network playlist.
export async function reviewVideo(path,ffmpeg='ffmpeg') {
  const file=resolve(path)
  if (!(await stat(file)).isFile()) throw Error('Expected a local movie')
  const {stderr}=await promisify(execFile)(ffmpeg,[
    '-hide_banner','-nostdin','-nostats','-xerror','-protocol_whitelist','file',
    '-format_whitelist','mov,matroska','-i',file,'-map','0:v:0','-map','0:a:0?',
    '-vf','blackdetect=d=0.3,freezedetect=d=2','-af','silencedetect=n=-45dB:d=1,volumedetect',
    '-f','null','-'
  ],{timeout:600000,maxBuffer:4*1024*1024})
  const peak=stderr.match(/max_volume: (-?[\d.]+) dB/)
  const peakDb=peak ? Number(peak[1]) : null
  const warnings=Array.from(stderr.matchAll(/(?:black_start:|freeze_start:|silence_start:)\s*[\d.]+/g),m=>m[0])
  if (peakDb===null) warnings.push('No measurable audio')
  else if (peakDb>=-.1) warnings.push('Peak near full scale')
  const dims=stderr.match(/Video: .*?\b([1-9]\d*)x([1-9]\d*)\b/)
  if (!dims) throw Error('Cannot identify video dimensions')
  const width=Number(dims[1]), height=Number(dims[2])
  return {errors:[],warnings,width,height,orientation:width>height?'landscape':width===height?'square':'portrait',peakDb}
}
