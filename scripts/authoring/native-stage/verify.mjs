// node verify.mjs /path/to/producer /path/to/room /new/proof
// A private Metal rehearsal. No hardware capture, timeline playback or studio edits.
import {execFileSync} from 'node:child_process'
import {createHash} from 'node:crypto'
import {copyFileSync,existsSync,mkdirSync,mkdtempSync,readFileSync,rmSync,writeFileSync} from 'node:fs'
import {dirname,join,resolve} from 'node:path'
import {strict as assert} from 'node:assert'
import {shots} from './graph.mjs'

if(process.argv.length!==5) throw Error('Use node verify.mjs PRODUCER_EXECUTABLE COMPILED_ROOM NEW_PROOF_DIR')
const [app,roomPath,out]=process.argv.slice(2).map(p=>resolve(p))
const room=roomPath.endsWith('/room.json')?dirname(roomPath):
  [roomPath,join(roomPath,'room'),join(roomPath,'Project','room')].find(d=>existsSync(join(d,'room.json')))
assert(room,'Missing compiled room.json')
const ffmpeg=join(dirname(app),'ffmpeg')
const sha256=b=>createHash('sha256').update(b).digest('hex')
const save=(name,data)=>writeFileSync(join(out,name),JSON.stringify(data,null,2)+'\n',{flag:'wx'})
const original=readFileSync(join(room,'room.json'))
const project=JSON.parse(original)
const set='the-mint',layout='mint-landscape',time=2
const stage=project.production.sets[set]
const views={
  landscape:{
    host:shots.landscape.glass,coin:shots.landscape.medal,wall:[.08,.024,.365,.07],
    deck:shots.landscape.floor,floor:[[.50,.84,.63,.965],[.77,.84,.90,.965]]
  },
  portrait:{
    host:shots.portrait.glass,coin:shots.portrait.medal,wall:[.055,.62,.132,.85],
    deck:shots.portrait.floor,floor:[[.07,.94,.145,.983],[.855,.94,.93,.983]]
  }
}
const cameraInputs=[]
for(const name of [layout,'mint-vertical']){
  const graph=stage.graphs[stage.outputGraphs[name]]
  const inputs=graph.passes.flatMap(pass=>pass.inputs??[]).filter(input=>input.kind==='source')
  assert(inputs.length && inputs.every(i=>i.id==='camera'),name+' must read only the camera as a live graph texture')
  cameraInputs.push(...inputs)
}
mkdirSync(out,{mode:0o700})
const scratch=mkdtempSync(join(out,'.rehearsal-'))
const runFfmpeg=(args,input)=>execFileSync(ffmpeg,['-nostdin','-loglevel','error',...args],
  {input,maxBuffer:64*1024*1024,timeout:30000})
const report={
  roomSha256:sha256(original),set,layout,time,backend:'Producer Metal',
  method:'chart and disconnected use the unmodified camera graph. Color trials replace only camera texture bindings with synthetic PNGs on a temporary copy. All other inputs and time stay fixed.',
  scope:'Off-screen pixel response, horizontal correspondence and reversed vertical order on the floor. No physical capture, live frame rate or recording test.',
  coordinates:'Normalized top-left origin. Host xywh is excluded with a .005 margin. Coin center xy and radius in picture heights, sampled to 92% radius. Wall and floor boxes use left, top, right, bottom.',
  regions:views,fixtures:{},results:{}
}

function render(name,disconnected,base=out,seconds=time,requested={}){
  const dest=join(base,name),query=join(scratch,'query.json')
  writeFileSync(query,JSON.stringify({set,layout,time:seconds,disconnected,...requested}))
  const env={...process.env,PRODUCER_NATIVE_ROOM_HOME:scratch,PRODUCER_NO_AUTO_CAPTURE:'1',PRODUCER_NO_AUTO_MICROPHONE:'1'}
  for(const k of ['PRODUCER_AGENT_ROOM','PRODUCER_DEV_MOTION_BENCH','PRODUCER_DEV_CHECK_CAMERAS'])delete env[k]
  execFileSync(app,['--inspect-set-picture',query,dest],{env,timeout:60000})
  const receipt=JSON.parse(readFileSync(join(dest,'receipt.json')))
  assert.equal(receipt.backend,'Metal')
  assert.deepEqual(receipt.layouts,{landscape:layout,vertical:'mint-vertical'})
  assert.equal(receipt.set,set)
  assert.equal(receipt.seconds,seconds)
  assert.equal(receipt.inputs,disconnected?'disconnected':'synthetic host and guest')
  return receipt
}

// The two renders in each comparison have identical lighting clocks and
// synthetic host input. Only the scheduled virtual camera should differ.
function checkTour() {
  const memories=project.setCameras[set][layout].views
  const binding={show:'aic-mint',segment:'mint'}
  const tour=[]
  for(const [seconds,slot] of [[5,1],[14,2],[2.5,null],[20,0]]){
    const name='show-'+seconds
    const sample=render(name,false,out,seconds,binding)
    const pose=sample.setCamera
    assert.equal(sample.show,binding.show)
    assert.equal(sample.segment,binding.segment)
    if(slot===null){
      assert(Math.abs(pose.fov-(memories[0].fov+memories[1].fov)*.5)<.001,'seek between keys')
    }else{
      assert(Math.abs(pose.fov-memories[slot].fov)<.001)
      for(const key of ['target','eye'])
        assert(pose[key].every((v,i)=>Math.abs(v-memories[slot][key][i])<.001))
    }
    render(name,false,scratch,seconds)
    const changed={}
    for(const view of Object.keys(views)) {
      const read=base=>runFfmpeg(['-i',join(base,name,view+'.png'),'-frames:v','1',
        '-f','rawvideo','-pix_fmt','rgb24','pipe:1'])
      const a=read(scratch),b=read(out)
      assert.equal(a.length,b.length)
      let count=0
      for(let i=0;i<a.length;i+=3)
        if(Math.max(Math.abs(a[i]-b[i]),Math.abs(a[i+1]-b[i+1]),Math.abs(a[i+2]-b[i+2]))>5)count++
      changed[view]=count*3/a.length
      assert(slot===0?changed[view]<.001:changed[view]>.10,view+' camera motion at '+seconds+'s')
    }
    tour.push({seconds,pose,changedFractionVsHome:changed})
  }
  return tour
}

// Swapping the two halves leaves the average RGB identical. A uniform wash
// cannot produce opposing red-minus-blue shifts on the two floor edges.
// For vertical order use the lower 30% of the camera visible near the deck.
function fixture(name,first,second,vertical=false){
  const pixels=Buffer.alloc(320*180*3)
  for(let i=0;i<pixels.length;i+=3){
    const leading=vertical?i/3<320*126:i/3%320<160
    pixels.set(leading?first:second,i)
  }
  const png=runFfmpeg(['-f','rawvideo','-pix_fmt','rgb24','-s','320x180','-i','pipe:0',
    '-frames:v','1','-f','image2pipe','-c:v','png','pipe:1'],pixels)
  const hash=sha256(png)
  const chart=vertical?{top:first,bottom:second,splitY:.70}:{left:first,right:second,splitX:.50}
  report.fixtures[name]={...chart,sha256:hash}
  writeFileSync(join(out,name+'.png'),png)
  writeFileSync(join(scratch,'assets',hash+'.png'),png)
  project.production.assets['probe-chart']={kind:'image',hash}
  writeFileSync(join(scratch,'room.json'),JSON.stringify(project))
  return render(name,true)
}

function measure(view,{host,coin,wall,floor,deck}){
  const {width:w,height:h}=project.canvas[view==='portrait'?'vertical':'landscape']
  function read(name,base=out){
    const file=join(base,name,view+'.png'),header=readFileSync(file)
    assert.equal(header.readUInt32BE(16),w)
    assert.equal(header.readUInt32BE(20),h)
    const raw=runFfmpeg(['-i',file,'-frames:v','1','-f','rawvideo','-pix_fmt','rgb24','pipe:1'])
    assert.equal(raw.length,w*h*3)
    return raw
  }
  const chart=read('chart'),off=read('disconnected'),warm=read('warm'),cool=read('cool')
  const left=read('warm-left'),right=read('warm-right')
  const bottom=read('warm-bottom'),top=read('warm-top')
  // A GPU may round 8-bit conversions on opposite sides of a half step.
  // Retain exact-match status. A visible difference still fails the test.
  const repeated=read('repeat',scratch)
  let deviations=0,maximum=0
  for(let i=0;i<chart.length;i++) {
    const difference=Math.abs(chart[i]-repeated[i])
    if(difference)deviations++
    maximum=Math.max(maximum,difference)
  }
  report.repeat ??= {}
  report.repeat[view]={changedChannels:deviations,maxChannelDelta:maximum}
  assert(maximum<=1 && deviations<=chart.length*.0001,view+' repeated calibration render changed at fixed time')
  const [x,y,width,height]=host,[cx,cy,r]=coin
  const excluded=[x-.005,y-.005,x+width+.005,y+height+.005]
  const inBox=([l,t,r,b],u,v)=>u>=l&&u<=r&&v>=t&&v<=b
  const delta=(a,b,p)=>Math.max(Math.abs(a[p]-b[p]),Math.abs(a[p+1]-b[p+1]),Math.abs(a[p+2]-b[p+2]))
  function sample(contains){
    let count=0,connected=0,changed=0,sum=0,color=0,split=0,vertical=0
    for(let j=0;j<h;j++)for(let i=0;i<w;i++){
      const u=(i+.5)/w,v=(j+.5)/h
      if(inBox(excluded,u,v)||!contains(u,v))continue
      const p=(j*w+i)*3
      count++
      if(delta(chart,off,p)>=2)connected++
      const d=delta(warm,cool,p)
      if(d>=2)changed++
      sum+=d
      color+=warm[p]-cool[p]-warm[p+2]+cool[p+2]
      split+=left[p]-right[p]-left[p+2]+right[p+2]
      vertical+=bottom[p]-top[p]-bottom[p+2]+top[p+2]
    }
    assert(count>100,view+' has too few samples')
    const mean=total=>Number((total/count).toFixed(4))
    return {pixels:count,chartVsOffChanged:connected,warmVsCoolChanged:changed,
      meanMaxChannelDelta:mean(sum),warmVsCoolRedMinusBlueDelta:mean(color),
      splitRedMinusBlueDelta:mean(split),bottomVsTopRedMinusBlueDelta:mean(vertical)}
  }
  const band=(start,end)=>sample((u,v)=>v>=deck+start*(1-deck)&&v<=deck+end*(1-deck)
    &&floor.some(([l,,r])=>u>=l&&u<=r))
  return {
    wall:sample((u,v)=>inBox(wall,u,v)),
    coin:sample((u,v)=>((u-cx)*w/h)**2+(v-cy)**2<(.92*r)**2),
    floorLeft:sample((u,v)=>inBox(floor[0],u,v)),
    floorRight:sample((u,v)=>inBox(floor[1],u,v)),
    floorNear:band(.12,.27),
    floorFar:band(.72,.88)
  }
}

try{
  mkdirSync(join(scratch,'assets'))
  for(const {kind,hash} of Object.values(project.production.assets)){
    if(kind!=='image')continue
    assert.match(hash,/^[0-9a-f]{64}$/)
    copyFileSync(join(room,'assets',hash+'.png'),join(scratch,'assets',hash+'.png'))
  }
  writeFileSync(join(scratch,'room.json'),original)
  const chart=render('chart',false),off=render('disconnected',true)
  assert.equal(chart.compiledSha256,off.compiledSha256)
  render('repeat',false,scratch)
  report.tour=checkTour()
  assert(!project.production.assets['probe-chart'])
  for(const input of cameraInputs){
    delete input.id
    Object.assign(input,{kind:'image',asset:'probe-chart'})
  }
  const amber=[250,145,12],blue=[12,80,250]
  const base=fixture('warm',amber,amber)
  report.originalGraphSha256=chart.compiledSha256
  report.testGraphSha256=base.compiledSha256
  assert.notEqual(report.originalGraphSha256,report.testGraphSha256)
  for(const trial of [fixture('cool',blue,blue),fixture('warm-left',amber,blue),fixture('warm-right',blue,amber),
    fixture('warm-bottom',blue,amber,true),fixture('warm-top',amber,blue,true)]){
    assert.equal(trial.compiledSha256,base.compiledSha256)
  }
  const failures=[]
  for(const [view,bounds] of Object.entries(views)){
    const results=report.results[view]=measure(view,bounds)
    for(const [region,m] of Object.entries(results)){
      if(m.chartVsOffChanged<.01*m.pixels)failures.push(view+' '+region+' does not respond to the camera chart')
      if(m.warmVsCoolChanged<.01*m.pixels)failures.push(view+' '+region+' does not respond to the color change')
      if(m.warmVsCoolRedMinusBlueDelta<=1)failures.push(view+' '+region+' does not track the direction of the color change')
    }
    if(results.floorLeft.splitRedMinusBlueDelta<=1||results.floorRight.splitRedMinusBlueDelta>=-1)
      failures.push(view+' floor does not track left and right camera colors')
    if(results.floorNear.bottomVsTopRedMinusBlueDelta<=1||results.floorFar.bottomVsTopRedMinusBlueDelta>=-1)
      failures.push(view+' floor does not reverse camera rows')
  }
  report.repeatChartPixelsIdentical=Object.values(report.repeat).every(v=>!v.changedChannels)
  report.criteria='At least 1% of each region changes by 2 or more 8-bit levels in any channel for both tests. Mean R-B shift exceeds +1 across each region for warm vs cool. On split charts the shift exceeds +1 on the left and near floor, falling below -1 on the right and far floor. Near and far bands span both floor boxes horizontally at 12–27% and 72–88% of deck depth.'
  report.failures=failures
  report.passed=!failures.length
  save('verification.json',report)
  console.log(JSON.stringify({passed:report.passed,results:report.results,failures},null,2))
  if(failures.length)process.exitCode=1
}finally{
  rmSync(scratch,{recursive:true,force:true})
}
