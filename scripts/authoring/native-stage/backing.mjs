// Attach one local PCM source to the native Show lane's editorial timeline.
// Like a normal Producer import, only the private project gets the file path.
import {createHash} from 'node:crypto'
import {open, realpath, writeFile} from 'node:fs/promises'
import {basename,join} from 'node:path'

export function sampleCount(data) {
  const tag = i => data.toString('latin1',i,i+4)
  if (tag(0)!=='RIFF' || tag(8)!=='WAVE' || data.readUInt32LE(4)+8!==data.length)
    throw Error('Expected a complete RIFF WAVE file')
  let align=0, bytes=0
  for(let i=12;i<data.length;){
    if(i+8>data.length) throw Error('Incomplete WAVE header')
    const size=data.readUInt32LE(i+4), start=i+8
    if(start+size+(size%2)>data.length) throw Error('Incomplete WAVE chunk')
    if(tag(i)==='fmt ') {
      if(size!==16 || align) throw Error('Invalid WAVE format')
      const format=data.readUInt16LE(start), bits=data.readUInt16LE(start+14)
      align=data.readUInt16LE(start+12)
      if(data.readUInt16LE(start+2)!==2 || data.readUInt32LE(start+4)!==48000 ||
          format!==1 || bits!==16 ||
          align!==bits/4 || data.readUInt32LE(start+8)!==48000*align)
        throw Error('Use 16-bit stereo PCM at 48 kHz')
    } else if(tag(i)==='data') {
      if(bytes || !size) throw Error('Expected a single WAVE data chunk')
      bytes=size
    }
    i=start+size+(size%2)
  }
  if(!bytes || !align || bytes%align) throw Error('Invalid PCM payload')
  return bytes/align
}

export async function addBacking({project,roomDir,wav,title}) {
  const {edit,paths}=project
  const name=title ?? basename(wav)
  const {fps,showRun}=edit
  const frames=showRun?.segments.reduce((n,s)=>n+s.duration,0)
  if(!Number.isSafeInteger(frames) || frames<1 || fps!==30 || frames>18000 || showRun.segments.length>256)
    throw Error('Use a timed 30 fps show up to 10 minutes and 256 segments')
  if(typeof name!=='string' || !name.trim() || Buffer.byteLength(name)>1024 || /[\x00-\x1f\x7f]/.test(name))
    throw Error('Invalid backing track name')
  const offsets=Object.create(null)
  let at=0
  for(const {segment,duration} of showRun.segments){
    if(!Number.isSafeInteger(duration) || duration<1 || Object.hasOwn(offsets,segment))
      throw Error('Show music needs unique segments with positive durations')
    offsets[segment]=at
    at+=duration
  }
  const clip='show-backing'
  if(edit.clips.length || edit.titles.length || edit.lanes[-1]?.locked || edit.lanes[-1]?.muted ||
      Object.values(edit.lanes).some(l=>l.solo))
    throw Error('The backing track needs an empty show timeline with a free A1 lane')
  const path=await realpath(wav)
  const file=await open(path,'r')
  let data
  try {
    const meta=await file.stat()
    if(!meta.isFile() || meta.size>48000*4*600+1024*1024) throw Error('Expected a local WAV up to 10 minutes')
    data=await file.readFile()
  } finally {
    await file.close()
  }
  const samples=sampleCount(data)
  if(samples*fps!==frames*48000) throw Error('Trim the backing track to exactly '+frames+' show frames')
  const hash=createHash('sha256').update(data).digest('hex')
  const id='media-'+hash.slice(0,40)
  if(Object.hasOwn(edit.assets,id) || Object.hasOwn(paths,id)) throw Error('Backing track already imported')
  // Stage the same bytes that the private edit references. Program opens
  // only a verified, room-owned local asset before entering the render loop.
  const sidecar={show:showRun.show,set:showRun.set,hash,fps,offsets}
  const manifest=JSON.stringify(sidecar,null,2)+'\n'
  if(Buffer.byteLength(manifest)>16384) throw Error('Show music manifest exceeds 16 KiB')
  await writeFile(join(roomDir,'assets',hash+'.wav'),data,{flag:'wx'})
  await writeFile(join(roomDir,'show-music.json'),manifest,{flag:'wx'})
  edit.assets[id]={id,hash,name,frames,video:false,audio:true,width:0,height:0}
  paths[id]=path
  edit.clips.push({id:clip,asset:id,lane:-1,start:0,sourceIn:0,duration:frames,gainDb:0})
  return {asset:id,clip,frames,samples,seconds:samples/48000,hash,offsets}
}
