// Only an operator-selected binary can render. Project data never selects an executable.
import {execFileSync} from 'node:child_process'
import {join,isAbsolute} from 'node:path'
import {unlinkSync} from 'node:fs'
import {stage} from './delivery.mjs'
import {reviewVideo} from './review.mjs'
export async function nativeDelivery(path,target,at){
  const {PRODUCER_DEV_BINARY:app,LIVE_TEST_FFMPEG:ffmpeg}=process.env
  if(!app||!isAbsolute(app)||!ffmpeg||!isAbsolute(ffmpeg)) throw Error('Use the bundled Dev CLI or provide absolute PRODUCER_DEV_BINARY and LIVE_TEST_FFMPEG')
  if(at!==undefined&&!/^(0|[1-9]\d{0,5})$/.test(String(at))) throw Error('Expected an integer frame')
  const {dir,report}=stage(path,target)
  if(at!==undefined&&Number(at)>=report.frames)throw Error('Frame outside edit')
  const env={...process.env,PRODUCER_NATIVE_ROOM_HOME:dir,PRODUCER_NO_AUTO_CAPTURE:'1',PRODUCER_NO_AUTO_MICROPHONE:'1',PRODUCER_MOTION_ROOT:join(dir,'Temp')}
  delete env.PRODUCER_AGENT_ROOM
  execFileSync(app,['motion-export',dir,...(at===undefined?[]:[String(at)])],{env,stdio:['ignore',2,2],timeout:at===undefined?1800000:60000})
  const views=[]
  for(const [name,size] of [['Wide','1920x1080'],['Tall','1080x1920']]){
    if(at===undefined){
      const file=join(dir,name+'.mp4')
      const result=await reviewVideo(file,ffmpeg)
      if(result.width+'x'+result.height!==size)throw Error('Unexpected delivery size')
      views.push({file,...result})
    }else{
      const raw=join(dir,name+'.nv12'),file=join(dir,name+'.png')
      execFileSync(ffmpeg,['-v','error','-nostdin','-n','-f','rawvideo','-pix_fmt','nv12','-s',size,'-i',raw,'-frames:v','1',file])
      unlinkSync(raw)
      views.push({file,size,frame:Number(at)})
    }
  }
  return {views,errors:views.flatMap(v=>v.errors??[])}
}
