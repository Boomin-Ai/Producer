// Private desktop sessions use the real editor, transport and two Program outputs.
// Never borrow the user's default room or start recording or streaming.
import {spawn,spawnSync} from 'node:child_process'
import {join,isAbsolute} from 'node:path'
import {readFile,realpath,mkdtemp,open,writeFile,unlink,rmdir} from 'node:fs/promises'
import {tmpdir} from 'node:os'
import {setTimeout as wait} from 'node:timers/promises'

export async function openWorld(input) {
  const binary=process.env.PRODUCER_DEV_BINARY
  if(!binary||!isAbsolute(binary))throw Error('Set PRODUCER_DEV_BINARY to the local Dev desktop executable')
  const room=await realpath(join(input,'Project','room'))
  const {edit,project}=JSON.parse(await readFile(join(room,'Editorial','current.json'),'utf8'))
  const tabs=project?.tabs?.map(tab=>tab.edit??edit)??[]
  const names=tabs.filter(e=>e.showRun).map(e=>e.name)
  if(!names.length)throw Error('Expected a package containing editable show timelines')
  const env={...process.env,PRODUCER_NATIVE_ROOM_HOME:room,PRODUCER_DEV_OPEN_LOCAL_ROOM:'1',
    PRODUCER_GRAPH_MODE:'cinema',PRODUCER_NO_AUTO_CAPTURE:'1',PRODUCER_NO_AUTO_MICROPHONE:'1',
    PRODUCER_DEV_FRAME_TRACE:'1'}
  const online=()=>{
    for(const root of [room,room+'/']){
      const response=spawnSync(binary,['--request','{"op":"state"}'],{env:{...env,PRODUCER_NATIVE_ROOM_HOME:root},
        encoding:'utf8',timeout:3500,maxBuffer:16*1024*1024})
      if(response.status!==0)continue
      const value=JSON.parse(response.stdout)
      if(value.ok && value.state?.outputFrames?.every(n=>n>0))return true
    }
    return false
  }
  if(online())return {room,timelines:names,alreadyOpen:true}
  // A launch-local one-shot marker selects the existing offline rehearsal mode.
  // No other running Producer installation shares this temp directory.
  const temp=await mkdtemp(join(tmpdir(),'producer-world-'))
  const flag=join(temp,'producer-dev-editorial-once')
  const log=await open(join(input,'desktop.log'),'a')
  let child
  try {
    await writeFile(flag,'',{flag:'wx'})
    child=spawn(binary,[],{env:{...env,TMPDIR:temp+'/'},detached:true,stdio:['ignore',log.fd,log.fd]})
    await new Promise((resolve,reject)=>{child.once('error',reject);child.once('spawn',resolve)})
    child.unref()
    for(let i=0;i<90;i++){
      await wait(300)
      if(online())return {room,timelines:names,pid:child.pid,alreadyOpen:false}
      if(child.exitCode!==null||child.signalCode)break
    }
    throw Error('No paired desktop output. See desktop.log in the project folder')
  }finally{
    await log.close()
    await unlink(flag).catch(()=>{})
    if(!child?.pid||child.exitCode!==null)await rmdir(temp).catch(()=>{})
  }
}
