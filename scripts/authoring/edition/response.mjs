// Derive a time-indexed GPU texture and edit points from a local recording.
// Only PCM from the selected file is retained. No samples are synthesized.
import {strip} from '../native-stage/lights.mjs'
import {sampleCount} from '../native-stage/backing.mjs'
import {execFileSync} from 'node:child_process'
import {readFile,writeFile,mkdtemp,rm} from 'node:fs/promises'
import {join,resolve} from 'node:path'
import {tmpdir} from 'node:os'
import {pathToFileURL} from 'node:url'
const frames=450, perFrame=1600
function pcm(buffer){
  const count=sampleCount(buffer)
  let i=12
  while(i<buffer.length && buffer.toString('ascii',i,i+4)!=='data')i+=8+buffer.readUInt32LE(i+4)+(buffer.readUInt32LE(i+4)&1)
  return buffer.subarray(i+8,i+8+count*4)
}
function levels(bytes){
  let slow=0,mid=0
  const n=Math.floor(bytes.length/(4*perFrame))
  const raw=Array.from({length:n},(_,frame)=>{
    let low=0,body=0,air=0
    for(let i=0;i<perFrame;i++){
      const off=4*(frame*perFrame+i)
      const mono=(bytes.readInt16LE(off)+bytes.readInt16LE(off+2))/65536
      slow+=.016*(mono-slow)
      mid+=.33*(mono-mid)
      low+=slow*slow; body+=(mid-slow)**2; air+=(mono-mid)**2
    }
    return [low,body,air].map(x=>Math.sqrt(x/perFrame))
  })
  const ref=[0,1,2].map(c=>Math.max(.00005,raw.map(a=>a[c]).sort((a,b)=>b-a)[Math.floor(n*.035)]))
  return raw.map(a=>a.map((x,i)=>Math.min(1,x/ref[i])))
}
const edge=(a,i)=>a[i].reduce((s,x,c)=>s+Math.max(0,x-.65*a[i-1][c]-.35*a[i-2][c])*[1.5,.65,.8][c],0)
export function response(buffer,nominal){
  if(!buffer){
    const silent=strip(Array.from({length:2*frames},()=>[0,0,0]))
    return {image:silent,events:[]}
  }
  const a=levels(pcm(buffer))
  if(a.length!==frames)throw Error('Expected 15 seconds of PCM')
  // Separate instantaneous attacks from sustained timbre. An event is a
  // local spectral increase above the recent floor, not a loud sample.
  const onset=a.map((v,i)=>i>1?edge(a,i):i===0?Math.max(...v):0)
  const peaks=[]
  for(let t=0;t<frames;t++){
    const w=onset.slice(Math.max(0,t-16),t)
    const floor=w.reduce((sum,x)=>sum+x,0)/Math.max(1,w.length)
    if(onset[t]<Math.max(.19,1.48*floor)||onset[t]<(onset[t-1]??0)||onset[t]<(onset[t+1]??0))continue
    if(peaks.length&&t-peaks.at(-1)<5){
      if(onset[t]>onset[peaks.at(-1)])peaks.pop()
      else continue
    }
    peaks.push(t)
  }
  const scale=Math.max(.01,peaks.map(t=>onset[t]).sort((a,b)=>b-a)[Math.floor(peaks.length*.1)]||0)
  const events=peaks.map(frame=>({frame,force:Math.min(1,onset[frame]/scale)}))
  const breaks=nominal.map((mark,j)=>{
    if(!j||j===nominal.length-1)return mark
    const near=events.filter(e=>Math.abs(e.frame-mark)<=12)
    const score=e=>e.force-.024*Math.abs(mark-e.frame)
    return near.sort((a,b)=>score(b)-score(a))[0]?.frame??mark
  })
  let distance=0,hit=0,last=-15,index=0
  const curve=a.map((row,i)=>{
    if(events[index]?.frame===i){
      hit=events[index++].force
      last=i
    }
    distance+=.095+hit*hit*2
    const result=[hit,distance,Math.min(1,(i-last)/14)]
    hit*=.735
    return result
  })
  for(const p of curve)p[1]/=distance
  const tail=[0,0,0]
  return {image:strip(a.map((row,i)=>row.map((x,c)=>{
    const attack=Math.max(0,x-(a[i-1]?.[c]||0))
    return tail[c]=Math.min(1,Math.max(tail[c]*[.8,.61,.53][c],.24*x+1.62*attack))
  })).concat(curve)),breaks,events}
}
export async function excerpt(file,dest,offset){
  const temp=await mkdtemp(join(tmpdir(),'edition-pcm-'))
  try{
    const path=join(temp,'local.wav')
    execFileSync('/usr/bin/afconvert',['-f','WAVE','-d','LEI16@48000','-c','2',resolve(file),path])
    const data=pcm(await readFile(path)),a=levels(data)
    if(a.length<frames)throw Error('Select a longer recording')
    let start=0,best=-1
    if(offset!==undefined)start=Math.round(Number(offset)*30)
    else for(let i=2;i+frames<a.length;i++){
      // A clear opening attack, contrasting sections, and a softer exit.
      let score=1.3*edge(a,i)+.5*edge(a,i+1)
      for(let j=0;j<frames-12;j+=5)score+=.018*edge(a,i+j)+.007*a[i+j][1]
      for(const k of [90,180,270,360])score+=.28*Math.max(...a.slice(i+k-7,i+k+8).map((_,j)=>edge(a,i+k-7+j)))
      score-=.22*a[i+frames-1][1]
      if(score>best){best=score;start=i}
    }
    if(!Number.isInteger(start)||start<0||start+frames>a.length)throw Error('Invalid source in point')
    const samples=frames*perFrame
    const wav=Buffer.alloc(44+4*samples)
    wav.write('RIFF');wav.write('WAVEfmt ',8);wav.write('data',36)
    for(const [i,v] of [[4,wav.length-8],[16,16],[24,48000],[28,192000],[40,wav.length-44]])wav.writeUInt32LE(v,i)
    for(const [i,v] of [[20,1],[22,2],[32,4],[34,16]])wav.writeUInt16LE(v,i)
    for(let i=0;i<samples;i++){
      const gain=Math.min(1,i/240,(samples-i-1)/14400)
      for(let c=0;c<4;c+=2)wav.writeInt16LE(Math.round(gain*data.readInt16LE((start*perFrame+i)*4+c)),44+4*i+c)
    }
    await writeFile(dest,wav,{flag:'wx'})
    return {startFrame:start,frames}
  }finally{await rm(temp,{recursive:true,force:true})}
}
if(process.argv[1] && pathToFileURL(process.argv[1]).href===import.meta.url)
  console.log(JSON.stringify(await excerpt(...process.argv.slice(2))))
