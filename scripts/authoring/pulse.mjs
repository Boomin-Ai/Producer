// Measure the actual clip samples. Bake the envelope as ordinary editable keys.
import {source,transfer} from '../producer-story.mjs'
import {execFileSync} from 'node:child_process'
import {join} from 'node:path'

export function envelope(pcm,frames,fps,property='size',lo=.05,hi=.15){
  const range={opacity:1,size:4,width:1,detail:1,scale:3}
  if(!Number.isInteger(frames)||frames<2||frames>1800 || !Number.isInteger(fps)||fps<1||fps>120||
    !Object.hasOwn(range,property)||![lo,hi].every(n=>Number.isFinite(n)&&n>=(property==='scale'?.1:0)&&n<=range[property]))
    throw Error('Check the frame span, property and range')
  const samples=Array.from({length:frames},(_,i)=>{
    const start=Math.round(i*12000/fps),end=Math.min(pcm.length/2,Math.round((i+1)*12000/fps))
    let energy=0
    for(let j=start;j<end;j++)energy+=pcm.readInt16LE(j*2)**2
    return Math.sqrt(energy/Math.max(1,end-start))
  })
  const peak=Math.max(...samples)
  if(!peak) throw Error('Clip has no audible samples')
  // Fast attack, 90ms decay. Retain the strongest changes by linear interpolation error.
  const decay=Math.exp(-1/(.09*fps))
  for(let i=0;i<frames;i++) samples[i]=Math.max(samples[i]/peak,(samples[i-1]??0)*decay)
  const keep=[0,frames-1]
  while(keep.length<64){
    let largest=.025,at,index
    for(let i=1;i<keep.length;i++){
      const a=keep[i-1],b=keep[i]
      for(let j=a+1;j<b;j++){
        const d=Math.abs(samples[j]-(samples[a]+(samples[b]-samples[a])*(j-a)/(b-a)))
        if(d>largest){largest=d;at=j;index=i}
      }
    }
    if(at===undefined)break
    keep.splice(index,0,at)
  }
  return keep.map(i=>({offset:i/(frames-1),[property]:+(lo+(hi-lo)*samples[i]).toFixed(6)}))
}

export function pulse(path,id,property,low,high){
  const input=source(path),{edit,dir}=input,clip=edit.clips.find(c=>c.id===id)
  if(!clip||!edit.assets[clip.asset].audio||clip.duration>1800)throw Error('Choose an audio clip up to 1800 frames')
  transfer(input)
  const pcm=execFileSync(process.env.LIVE_TEST_FFMPEG??'ffmpeg',['-nostdin','-v','error','-ss',String((clip.sourceIn??0)/edit.fps),
    '-i',join(dir,'media',edit.assets[clip.asset].hash),'-t',String(clip.duration/edit.fps),'-vn','-ac','1','-ar','12000','-f','s16le','pipe:1'],
    {maxBuffer:48*1024*1024,timeout:30000})
  return {start:clip.start,duration:clip.duration,keyframes:envelope(pcm,clip.duration,edit.fps,property,Number(low),Number(high))}
}
