// Offline analysis. The live graph uses a single, seekable RGB strip and
// never decodes sound or steps a beat counter on the graphics thread.
import {crc32, deflateSync} from 'node:zlib'
import {readFile,stat} from 'node:fs/promises'
import {sampleCount} from './backing.mjs'
const limit=x=>Math.max(0,Math.min(1,x))
export function strip(data) {
  function u32(x){const out=Buffer.alloc(4);out.writeUInt32BE(x);return out}
  function chunk(type,content) {
    const block=Buffer.concat([Buffer.from(type),content])
    return Buffer.concat([u32(content.length),block,u32(crc32(block))])
  }
  const header=Buffer.concat([u32(data.length),u32(1),Buffer.from([8,2,0,0,0])])
  const scanline=Buffer.from([0,...data.flat().map(x=>Math.round(255*limit(x)))])
  return Buffer.concat([Buffer.from('89504e470d0a1a0a','hex'),chunk('IHDR',header),
    chunk('IDAT',deflateSync(scanline)),chunk('IEND',Buffer.alloc(0))])
}
export async function lights(options) {
  const sprint=options.choreography==='sprint'
  const walkthrough=sprint||options.choreography==='walkthrough'
  if(options.choreography!==undefined && !walkthrough)throw Error('Unknown music choreography')
  const {file,breaks,bpm,phase=0,bass=1,air=1,chaseBeats=2,kickFrames=[],snareFrames=[]}=options
  if(![bpm,phase,bass,air,chaseBeats].every(Number.isFinite) ||
    bpm<20 || bpm>400 || bass<0 || bass>3 || air<0 || air>3 || chaseBeats<.25 || chaseBeats>32)
    throw Error('Invalid light timing or intensity')
  if(!Array.isArray(breaks)||breaks.length!==6||breaks[0]!==0||breaks[5]>4096||
     !breaks.every((n,i)=>Number.isSafeInteger(n)&&(!i||n-breaks[i-1]>=30)))
    throw Error('Expected five consecutive sections of at least one second, at most 4096 frames total')
  const frames=breaks[5]
  if(![kickFrames,snareFrames].every(list=>Array.isArray(list)&&
    list.every(i=>Number.isInteger(i)&&i>=0&&i<frames)))throw Error('Invalid drum marks')
  if((await stat(file)).size>frames*6400+1024*1024)throw Error('Unexpected WAV size')
  const buf=await readFile(file)
  if(sampleCount(buf)!==frames*1600)throw Error('Light timing and WAV duration disagree')
  let start=12
  while(buf.toString('latin1',start,start+4)!=='data'){
    const length=buf.readUInt32LE(start+4)
    start+=8+length+(length%2)
  }
  start+=8 // Skip the data tag and size before reading the first stereo frame.
  // Low-pass the sum twice at 138 Hz. The high band measures transient
  // energy above 4 kHz, with a faster release than the bass envelope.
  const low=1-Math.exp(-2*Math.PI*138/48000),hi=1-Math.exp(-2*Math.PI*4000/48000)
  let a=0,b=0,c=0
  const levels=Array.from({length:frames},(_,frame)=>{
    let bottom=0,top=0
    for(let sample=0;sample<1600;sample++){
      const offset=start+frame*6400+4*sample
      const mono=(buf.readInt16LE(offset)+buf.readInt16LE(offset+2))/65536
      a+=low*(mono-a);b+=low*(a-b);c+=hi*(mono-c)
      bottom+=b*b;top+=(mono-c)**2
    }
    return [Math.sqrt(bottom/1600),Math.sqrt(top/1600)]
  })
  function envelope(channel,markers,scale,release){
    const values=levels.map(row=>row[channel])
    const ref=Math.max(.0001,values.slice().sort((a,b)=>a-b)[Math.floor(frames*.95)])
    const hits=new Set(markers)
    let last=0
    return values.map((x,i)=>{
      const attack=limit((x-(values[i-1]??x)*.92)/ref)
      const input=limit(.48*x/ref+.53*attack)
      last=Math.max(hits.has(i)?1:input,last*release)
      return limit(last*scale)
    })
  }
  // Offline lookahead lets a tube finish filling on the attack, without
  // delaying audio. Use peak envelopes so coincident hits never pile up.
  function accent(channel,marks,scale,lead,tail){
    const levels=envelope(channel,marks,1,.7)
    const beats=new Set(marks)
    return levels.map((_,frame)=>{
      let peak=0
      for(let i=Math.max(0,frame-tail);i<=Math.min(frames-1,frame+lead);i++){
        const t=i>=frame?(i-frame)/lead:(frame-i)/tail
        const env=1-t*t*(3-2*t)
        peak=Math.max(peak,env*(beats.has(i)?1:.44*levels[i]))
      }
      return limit(peak*scale)
    })
  }
  const lowTrack=walkthrough?accent(0,kickFrames,bass,5,13):envelope(0,kickFrames,bass,.80)
  const highTrack=walkthrough?accent(1,snareFrames,air,3,9):envelope(1,snareFrames,air,.68)
  const curve=lowTrack.map((x,i)=>[x,highTrack[i],((i/30-phase)*bpm/(60*chaseBeats)%1+1)%1])
  return {frames,breaks,bpm,phase,walkthrough,sprint,pixels:strip(curve),curve}
}

// Graphic choice is only a fallback for isolated stills. Admitted Program
// supplies an independent first-frame offset, even after changing graphics.
export function lightClock({breaks}){
  const spans=breaks.slice(1,5).map((frame,i)=>frame-breaks[i]+'.').join(',')
  return 'let cueStart = dot(step(vec4<f32>(2.,3.,4.,5.),vec4<f32>(frame.stageLook.w)),vec4<f32>('+spans+'));\n'+
    'let firstFrame = select(cueStart,frame.cameraTarget.w-1.,frame.cameraTarget.w>0.);\n'+
    'let trackTime = firstFrame/30.+frame.info.z;\n'
}
