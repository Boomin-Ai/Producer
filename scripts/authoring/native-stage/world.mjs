import {readFile,writeFile,mkdir,rename,symlink,lstat,unlink,realpath,readdir} from 'node:fs/promises'
import {resolve,join,relative,dirname,isAbsolute} from 'node:path'
import {spawnSync} from 'node:child_process'
import {digest,pngRGB} from './landscape.mjs'
import {studioEnvelope,summitSource,installStudio} from './valley.mjs'
import {installRigidBody,animateActor,cameraRun,checkBehaviors,contactTracks,pickActor,trigger} from './world-motion.mjs'
import {packDistrict} from './world-district.mjs'
import {validateArena,arenaActors} from './arena.mjs'
import {ballAt} from './course.mjs'
const bytes=64*1024*1024, maxBatches=128
const rideUsage={
  ride:'ride COURSE [FILE.json]',
  'ride-demo':'ride-demo COURSE DIR [FILE.json]',
  'ride-measure':'ride-measure COURSE SECONDS REPORT.json',
  'ride-replay':'ride-replay COURSE FILE.json DIR'
}
const pretty=obj=>JSON.stringify(obj,null,2)+'\n'
const read=async file=>JSON.parse(await readFile(file,'utf8'))
const slug=x=>typeof x==='string'&&/^[a-z][a-z0-9-]{0,39}$/.test(x)
const isVec=v=>Array.isArray(v)&&v.length===3&&v.every(Number.isFinite)
function probe(night){
  const w=512,h=256,out=Buffer.alloc((w*3+1)*h)
  // An equirectangular light source, separate from the moving sky background.
  for(let i=0;i<w;i++){
    const x=i/w*Math.PI*2,top=99+Math.floor(22*Math.sin(37*x)+8*Math.sin(7*x))
    for(let j=0;j<h;j++){
      const r=Math.max(0,Math.min(1,j/128)),edge=Math.max(0,Math.min(1,(j-top)/3))
      const glint=Math.pow(Math.max(0,Math.cos(x-1.07)),32)*Math.exp(-Math.pow((j-86)/20,2))
      const window=j<152&&j%6<3&&i%5>0&&(Math.sin(i*17+Math.floor(j/6)*97)>.33)
      const skyline=night?(window?[249,176,86]:[18,25,43]):(window?[188,200,219]:[95,104,114])
      const sky=night?[6+56*r*r,11+47*r*r,29+51*r*r]:[48+180*r,109+129*r,162+87*r]
      for(let k=0;k<3;k++)out[j*(3*w+1)+1+i*3+k]=Math.min(255,(sky[k]+glint*185)*(1-edge)+skyline[k]*edge)
    }
  }
  return pngRGB(w,h,out)
}
export function worldContract(){
  return {format:'producer.world/1',fps:30,duration:[1,60],outputs:[[1920,1080],[1080,1920]],units:'metres, Y up, degrees, seconds',
    arena:{runtime:'native-dev-player',format:'producer.arena/1',slots:10,hz:120,
      controls:'world arena PACKAGE [TAKE.json]',bots:['name','reaction','aggression','lane','spread'],
      pointsToWin:2,commands:['arena','arena-roster','arena-demo','arena-still','arena-replay','arena-measure']},
    ride:{runtime:'native-dev-player',commands:Object.keys(rideUsage),usage:{...rideUsage},hz:120,axleHeight:.32,
      take:{maxSeconds:60,includesInitialIdle:true,overwrite:false},controls:'focused Dev viewer',
      balance:{axis:'weight',range:[-1,1],left:['Z','J'],right:['X','L']},
      actors:['rider','wheel'],rows:['x','y','z','halfWidth','bankDegrees','flags'],maxRows:2048,
      flags:{gap:1,checkpoint:2,tunnel:4,finish:8},optionalTunnel:['radius','centerHeight','clearance']},
    contacts:{shapes:['sphere','box','plane'],fixed:true,impulses:true,hz:120,maxBodies:32},
    budget:{objects:maxBatches,clipBytes:bytes,keys:128,districtBytes:160*1024*1024},livePhysics:true,billboardPNG:true,example:{format:'producer.world/1',id:'first-flight',title:'First Flight',duration:10,
    nodes:[{type:'box',size:[5,.2,5],material:'#655050'}],actors:[{id:'pilot',nodes:[{type:'sphere',radius:.5,material:'#c85319'}],
      position:[0,2,0],physics:{floor:.6},pickSize:[1,1,1]}],
    camera:[{time:0,eye:[0,2,6],target:[0,1,0]},{time:10,eye:[4,2,4],target:[0,1,0]}]}}
}
function validate(recipe){
  if(recipe?.format!=='producer.world/1'||!slug(recipe.id)||typeof recipe.title!=='string'||!recipe.title.trim()||recipe.title.length>100)
    throw Error('Expected producer.world/1 with lowercase slug id and title')
  const keys=['format','id','title','duration','seed','materials','nodes','actors','events','behaviors','camera','light','base','forest','panels','fps','detailed','lightingTracks','livePhysics','districts','billboardPNG','ride','arena']
  for(const k of Object.keys(recipe))if(!keys.includes(k))throw Error('Unknown world property '+k)
  if(!Number.isInteger(recipe.duration)||recipe.duration<1||recipe.duration>60)throw Error('Expected 1–60 whole seconds')
  if(!['summit','empty'].includes(recipe.base??'empty'))throw Error('Unknown base')
  if(recipe.base==='summit'&&recipe.duration!==20)throw Error('Summit has a 20 second ballistic run')
  if((recipe.actors??[]).length>maxBatches||(recipe.panels??[]).length>maxBatches||(recipe.events??[]).length>256)throw Error('World object budget exceeded')
  if(recipe.arena!==undefined){
    validateArena(recipe.arena)
    if(recipe.ride||recipe.livePhysics)throw Error('Use one controller per world')
    const parts=new Map((recipe.actors??[]).map(a=>[a.id,a]))
    for(const name of arenaActors()){
      const a=parts.get(name)
      if(!a||a.move||a.heading||a.physics||a.panels?.length||!a.nodes?.length)
        throw Error('Expected an untracked arena actor '+name)
    }
  }
  if(recipe.ride!==undefined){
    const {rows,rider,wheel,tunnel}=recipe.ride??{}
    if(tunnel!==undefined){
      const {radius,centerHeight,clearance}=tunnel??{}
      if(![radius,centerHeight,clearance].every(x=>Number.isFinite(x)&&Math.abs(x)<=4096)
        ||radius<=0||clearance<0||clearance>=radius)throw Error('Invalid ride tunnel dimensions')
    }
    if(!Array.isArray(rows)||rows.length<2||rows.length>2048||rows.some((r,i)=>
      !Array.isArray(r)||r.length!==6||r.some(v=>!Number.isFinite(v)||Math.abs(v)>4096)
      ||r[3]<.1||r[3]>1000||Math.abs(r[4])>70||!Number.isInteger(r[5])||r[5]<0||r[5]>15
      ||i>0&&rows[i-1][2]-r[2]<.01))throw Error('Expected descending ride rows in metres')
    if(rider===wheel||![rider,wheel].every(id=>slug(id)&&recipe.actors?.some(a=>a.id===id&&!a.physics&&!a.heading&&!a.move?.length)))
      throw Error('Use two distinct untracked rider and wheel actors')
  }
  if(recipe.livePhysics!==undefined&&typeof recipe.livePhysics!=='boolean')throw Error('Invalid livePhysics flag')
  if(recipe.districts!==undefined&&(!Array.isArray(recipe.districts)||recipe.districts.length>64))throw Error('Use up to 64 static districts')
  checkBehaviors(recipe)
}
function panel({id,position,size,rotation=[0,0,0],source="camera"},hasPoster){
  if(!slug(id)||!isVec(position)||!isVec(rotation)||!Array.isArray(size)||size.length!==2||!size.every(x=>Number.isFinite(x)&&x>0))throw Error('Invalid camera panel')
  if(source!=='camera'&&!(source==='billboard'&&hasPoster))throw Error('A billboard needs a PNG')
  return {id,mesh:'panel',input:source==='billboard'?1:0,position,scale:[size[0]/2,size[1]/2,1],rotation,color:[.07,.1,.16],roughness:.28,metallic:.15}
}
function lighting(scene,recipe){
  for(const [property,keys] of Object.entries(recipe.lightingTracks??{})){
    if(!/^(light|ambient)(Red|Green|Blue)$/.test(property)||!Array.isArray(keys)||keys.length<2||keys.length>128)throw Error('Invalid lighting track')
    const graph=scene.graph??={version:1,duration:recipe.duration,looping:true,nodes:[],bindings:[]}
    const to=property.startsWith('light')?4:1,id='light-'+property.toLowerCase()
    graph.nodes.push({id,op:'keys',curve:'smooth',keys:keys.map(([seconds,v],i)=>{
      if(!Number.isFinite(seconds)||seconds<0||seconds>recipe.duration||(i&&seconds<=keys[i-1][0])||!Number.isFinite(v)||v<0||v>to)throw Error('Invalid lighting key')
      return {seconds,value:v/to}
    })})
    graph.bindings.push({signal:id,property,from:0,to})
  }
}
export async function compileWorld(recipe){
  validate(recipe)
  const impacts=[]
  let impactCount=0
  const tracks=recipe.livePhysics?new Map():contactTracks(recipe,(a,b,time,speed)=>{
    impactCount++
    if(impacts.length<128)impacts.push({a,b,time,frame:Math.round(time*30),speed})
  })
  const run=cameraRun(recipe.camera,recipe.duration)
  const light=recipe.light??{},night=light.night??false
  if(recipe.base==='summit'&&night)throw Error('Summit uses the daylight sky')
  const {duration,seed=0,materials={},fps}=recipe
  const city=async()=>{
    const img=probe(night),environment=digest(img)
    return studioEnvelope({cinematic:true,objects:[],environment,farClip:4000,haze:night?.0025:.0017},
      new Map([[environment+'.png',img]]),{geometry:{},night})
  }
  const source=recipe.base==='summit'?await summitSource({detailed:recipe.detailed===true,forest:recipe.forest}):await city()
  const {document,files}=source,scene=document.design.scene.objects.terrain.render.scene
  if(recipe.billboardPNG!==undefined){
    const src=recipe.billboardPNG
    if(recipe.base==='summit'||typeof src!=='string'||!src||src.length>4*1024*1024)throw Error('Use an inline PNG in a city world')
    const data=Buffer.from(src,'base64')
    if(data.length<33||data.toString('base64')!==src||data.subarray(0,8).toString('hex')!=='89504e470d0a1a0a'||
      data.readUInt32BE(16)>4096||data.readUInt32BE(20)>4096||data.readUInt32BE(16)*data.readUInt32BE(20)>8388608)throw Error('Invalid world poster PNG')
    document.images.billboard=digest(data)
    files.set(document.images.billboard+'.png',data)
    document.design.scene.objects.terrain.inputs[1]={kind:'image',asset:'billboard'}
    delete document.design.scene.objects.water
  }
  scene.lightDirection=light.direction??[-.8,.66,-.45]
  scene.lightColor=light.color??(night?[.13,.2,.32]:[1.88,1.58,1.19])
  scene.ambient=light.ambient??(night?[.025,.037,.074]:[.174,.234,.319])
  scene.haze=light.haze??scene.haze
  if(![scene.lightDirection,scene.lightColor,scene.ambient].every(isVec)||!scene.lightDirection.some(Boolean)||!Number.isFinite(scene.haze))throw Error('Invalid light')
  // Use the same light vector in the distant sky and on the meshes. A
  // numerical literal keeps the surface compatible with the studio contract.
  if(!night){
    const sky=document.design.scene.objects.sky
    const length=Math.hypot(...scene.lightDirection)
    const direction=scene.lightDirection.map(c=>c/length)
    if(!Number.isFinite(length)||length<1e-7)throw Error('Invalid sun direction')
    sky.render.shader=sky.render.shader.replace('vec3<f32>(-.8,.66,-.45)',
      'vec3<f32>('+direction.map(c=>c.toFixed(7)).join(',')+')')
    if(direction[1]<.4)sky.properties.zenith=[.16,.36,.55]
  }
  const last=run.cues[Math.round((duration*30-1)*1000/30)].camera
  scene.camera=[{seconds:0,...run.cues[0].camera},{seconds:duration,...last}]
  const {buildGeometry}=await import('./construction.mjs')
  // Cap retained data across independent actors, including any base world.
  // Identical digest references share a single clip across all mesh slots.
  let clipBytes=0
  function account(file,data){
    if(!file.endsWith('.vclip'))return
    clipBytes+=data.length
    if(clipBytes>bytes)throw Error('World clips need '+clipBytes+' bytes, over 64 MiB budget')
  }
  for(const [file,data] of files)account(file,data)
  function assemble(nodes,panels=[],actor,reserve=0){
    const parts=panels.map(p=>panel(p,!!recipe.billboardPNG))
    if(nodes?.length){
      const budget=maxBatches-scene.objects.length-parts.length-reserve
      if(budget<=0)throw Error('No remaining object slots')
      const batch=buildGeometry({nodes,materials,seed,duration,fps,maxObjects:budget})
      for(const obj of batch.objects){
        obj.id='batch-'+(actor?.id??'stage')+'-'+parts.length
        document.geometry[obj.id]=obj.mesh.vertexClip.digest+'.vclip'
        parts.push(obj)
      }
      for(const [file,data] of batch.files)if(!files.has(file)){
        account(file,data)
        files.set(file,data)
      }
    }
    if(recipe.arena&&actor&&arenaActors().includes(actor.id)&&parts.length!==1)
      throw Error('Expected one geometry batch for '+actor.id)
    if(!parts.length&&actor)throw Error('Empty actor '+actor.id)
    if(actor&&recipe.livePhysics&&actor.physics?.shape)installRigidBody(scene,parts,actor,recipe)
    else if(actor&&recipe.ride&&[recipe.ride.rider,recipe.ride.wheel].includes(actor.id)){
      if(parts.length!==1||!parts[0].mesh?.vertexClip||actor.panels?.length||actor.position?.join()!=='0,0.32,0')
        throw Error('A ride actor needs one geometry batch at the 0.32 m axle')
      animateActor(scene,parts,actor,recipe,tracks)
    }
    else if(actor)animateActor(scene,parts,actor,recipe,tracks)
    scene.objects.push(...parts)
  }
  const actors=recipe.actors??[]
  const minimum=a=>(a.panels?.length??0)+(a.nodes?.length?1:0)
  let reserve=actors.reduce((n,a)=>n+minimum(a),0)
  assemble(recipe.nodes,recipe.panels,null,reserve)
  for(const actor of actors){
    reserve-=minimum(actor)
    assemble(actor.nodes,actor.panels,actor,reserve)
  }
  let streamBytes=0,streamPages=0,streamTriangles=0
  for(const [idx,d] of (recipe.districts??[]).entries()){
    if(!Array.isArray(d?.nodes)||!d.nodes.length||scene.objects.length>=maxBatches)throw Error('Expected a district with static nodes and free batches')
    const batch=buildGeometry({nodes:d.nodes,materials,seed:seed+idx,duration,fps,maxObjects:maxBatches-scene.objects.length})
    for(const obj of batch.objects){
      const {mesh,bytes:data,pages,triangles}=packDistrict(batch.files.get(obj.mesh.vertexClip.digest+'.vclip'))
      const file=mesh.streamClip.digest+'.vclip'
      obj.id='district-'+idx+'-'+scene.objects.length
      obj.mesh=mesh
      if(!files.has(file)){
        streamBytes+=data.length
        if(streamBytes>160*1024*1024)throw Error('Districts exceed the 160 MiB disk budget')
        files.set(file,data);streamPages+=pages;streamTriangles+=triangles
      }
      document.geometry[obj.id]=file;scene.objects.push(obj)
    }
  }
  lighting(scene,recipe)
  if(scene.graph?.nodes.length>128||scene.graph?.bindings.length>512)throw Error('World exceeds 128 native signals or 512 bindings')
  if(!scene.objects.length||scene.objects.length>maxBatches)throw Error('Use 1–'+maxBatches+' batches')
  if(new Set(scene.objects.map(o=>o.id)).size!==scene.objects.length)throw Error('Duplicate geometry or panel id')
  document.design.id=document.show.set=recipe.id
  document.id=recipe.id+'-run';document.title=recipe.title
  document.design.cameraRoles.host.label='Stage camera'
  Object.assign(document.show.segments[0],{id:'flight',title:recipe.title})
  document.sequences.run.duration.ticks=String(duration)
  document.sequences.run.placements[0].range.duration.ticks=String(duration)
  const clips=[...files].filter(([name,b])=>name.endsWith('.vclip')&&b.toString('ascii',0,4)!=='PWS1')
  const report={id:recipe.id,frames:duration*30,cues:Object.keys(run.schedule).length,objects:scene.objects.length,
    clipBytes,triangles:clips.reduce((n,[,b])=>n+b.readUInt32LE(4)/3,0),signals:scene.graph?.nodes.length??0,trees:source.trees}
  if(streamPages){report.streaming={streamBytes,streamPages,streamTriangles};report.triangles+=streamTriangles}
  if(scene.dynamics)report.livePhysics={bodies:scene.dynamics.bodies.length,impulses:scene.dynamics.impulses.length,hz:120}
  if(tracks.size)report.contacts={dynamic:tracks.size,impactCount,impacts}
  return {source,run,report}
}
async function inventory(dir){
  const document=await read(join(dir,'studio.json'))
  const paths=['world.json','studio.json','camera-run.json']
  for(const file of new Set([...Object.values(document.geometry),...Object.values(document.images).map(hash=>hash+'.png')])){
    if(!/^[a-f0-9]{64}\.(png|vclip)$/.test(file))throw Error('Unexpected asset filename')
    paths.push('assets/'+file)
  }
  const sums={}
  for(const name of paths){
    const file=join(dir,name),stat=await lstat(file)
    if(!stat.isFile()||stat.size>bytes)throw Error('Invalid package member '+name)
    sums[name]=digest(await readFile(file))
    if(name.startsWith('assets/')&&sums[name]!==name.slice(7,71))throw Error('Asset mismatch '+name)
  }
  return sums
}
export async function buildWorld(recipe,dest){
  const {source,run,report}=await compileWorld(recipe)
  const studio=await installStudio(dest,source,run,{width:1920,frames:report.frames,async finalize(stage,dir){
    // Avoid multiplying the byte cost of dense vertex and skeletal arrays with indentation.
    await writeFile(join(dir,'world.json'),JSON.stringify(recipe)+'\n')
    const hashes=await inventory(dir)
    await writeFile(join(dir,'manifest.json'),pretty({format:'producer.world-package/1',hashes,report}))
  }})
  return {...report,...studio}
}
export async function verifyWorld(dest){
  const dir=join(dest,'Studio'),manifest=await read(join(dir,'manifest.json'))
  if(manifest.format!=='producer.world-package/1'||JSON.stringify(manifest.hashes)!==JSON.stringify(await inventory(dir)))throw Error('World package has changed')
  return manifest.report
}
async function activate(dest,channel){
  await verifyWorld(dest)
  const prior=await lstat(channel).catch(e=>{if(e.code!=='ENOENT')throw e})
  if(prior&&!prior.isSymbolicLink())throw Error('Use a new alias, never a project folder')
  if(prior)await verifyWorld(channel)
  const next=channel+'.next-'+process.pid
  const target=await realpath(dest)
  await symlink(relative(await realpath(dirname(resolve(channel))),target),next)
  try{await rename(next,channel)}finally{await unlink(next).catch(()=>{})}
  return {active:target,alias:resolve(channel)}
}
export async function worldCLI(action,input,...argv){
  if(action==='contract')return worldContract()
  if(action==='example'&&argv.length<=1)return (await import('./world-library.mjs')).example(input,argv[0])
  if(action==='course')return Array.from({length:81},(_,i)=>({time:i/4,position:ballAt(Math.min(599/30,i/4))}))
  if(Object.hasOwn(rideUsage,action)){
    const valid=action==='ride'?argv.length<=1:action==='ride-demo'?[1,2].includes(argv.length):argv.length===2
    if(!input||!valid||argv.some(v=>!v))
      throw Error('Use world '+rideUsage[action])
  }
  if(!input)throw Error('Use world contract|course|check|build|gallery|open|verify|pick|activate|still|capture|measure|play|ride|ride-demo|ride-replay|ride-measure|arena|arena-roster|arena-demo|arena-still|arena-replay|arena-measure')
  if(action==='open'&&!argv.length)return (await import('./world-open.mjs')).openWorld(input)
  if(action==='gallery')return (await import('./world-gallery.mjs')).gallery(input,argv)
  if(action==='check')return (await compileWorld(await read(input))).report
  if(action==='trigger'&&argv.length===3)return buildWorld(trigger(await read(input),argv[0],Number(argv[1])),argv[2])
  if(action==='pick')return {hit:pickActor(await read(input),JSON.parse(argv[0]))}
  if(action==='arena-roster'){
    if(argv.length>2)throw Error('Use world arena-roster PACKAGE [ROSTER.json DEST]')
    await verifyWorld(input)
    const recipe=await read(resolve(input,'Studio/world.json'))
    validateArena(recipe.arena)
    if(!argv.length)return recipe.arena.roster
    if(argv.length!==2)throw Error('Give both a roster file and a fresh destination')
    recipe.arena.roster=await read(argv[0])
    validateArena(recipe.arena)
    return buildWorld(recipe,argv[1])
  }
  if(action==='build'&&argv.length===1)return buildWorld(await read(input),argv[0])
  if(action==='activate'&&argv.length===1)return activate(input,argv[0])
  if(action==='verify')return verifyWorld(input)
  const binary=process.env.PRODUCER_WORLD_BINARY
  if(!binary||!isAbsolute(binary))throw Error('Set PRODUCER_WORLD_BINARY to an absolute Dev renderer path')
  let params
  if(action==='still'&&argv.length===2&&/^\d+$/.test(argv[1]))params=['--still',resolve(argv[0]),'--frame',argv[1]]
  if(action==='capture'&&argv.length===1)params=['--capture',resolve(argv[0])]
  if(action==='play'&&!argv.length)params=['--play']
  if(action==='arena'&&argv.length<=1)params=['--arena']
  if(action==='arena-demo'&&[1,2].includes(argv.length))params=['--arena-demo',resolve(argv[0]),'--seconds','22']
  if(action==='arena-replay'&&argv.length===2)params=['--arena-replay',resolve(argv[0]),resolve(argv[1])]
  if(action==='arena-still'&&argv.length===2&&/^\d+$/.test(argv[1]))params=['--arena-still',resolve(argv[0]),'--frame',argv[1]]
  if(action==='ride')params=['--ride']
  if(action==='ride-demo')params=['--ride-demo',resolve(argv[0])]
  if(action==='ride-replay')params=['--ride-replay',resolve(argv[0]),resolve(argv[1])]
  if(action==='ride-demo'||action==='ride-replay'||action==='arena-demo'||action==='arena-replay'){
    const out=action.endsWith('-demo')?params[1]:params[2]
    const entries=await readdir(out).catch(e=>{if(e.code!=='ENOENT')throw e})
    if(entries?.length)throw Error('Use a new or empty '+action.split('-')[0]+' output directory: '+out)
  }
  const take=action==='ride'||action==='arena'?argv[0]:action==='ride-demo'||action==='arena-demo'?argv[1]:undefined
  if(take){
    const dest=resolve(take)
    if((action==='ride-demo'||action==='arena-demo')&&[params[1],join(params[1],'landscape.mp4'),join(params[1],'portrait.mp4')].includes(dest))
      throw Error('Choose separate movie and take paths')
    // Fail before opening the viewer. Native exclusive creation also protects
    // against a file appearing while the rider is playing.
    const existing=await lstat(dest).catch(e=>{if(e.code!=='ENOENT')throw e})
    if(existing)throw Error('Take destination already exists: '+dest)
    params.push('--take',dest)
  }
  if((action==='measure'||action==='ride-measure'||action==='arena-measure')&&argv.length===2&&/^[1-9]\d{0,2}$/.test(argv[0]))params=['--'+action,argv[0],'--warmup','3','--report',resolve(argv[1])]
  if(!params)throw Error('Invalid world command or arguments')
  for(;;){
    const report=await verifyWorld(input)
    if((action==='still'||action==='arena-still')&&Number(argv[1])>=report.frames)throw Error('Frame outside show')
    const child=spawnSync(binary,[resolve(input,'Studio'),...params],{stdio:['ignore','pipe','inherit'],encoding:'utf8'})
    if(child.error)throw child.error
    if((action==='play'||action==='ride')&&child.status===75&&!take)continue
    if(child.status!==0)throw Error('Native world '+action+' failed ('+(child.signal??child.status)+') '+child.stdout.slice(-500))
    return {action,id:report.id,output:child.stdout.trim()}
  }
}
