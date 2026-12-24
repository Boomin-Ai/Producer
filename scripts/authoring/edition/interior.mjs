// Shared metre-scale stage rig. No room photographs or projected walls.
import {room as mercer} from './loft.mjs'
import {room as gallery} from "./museum.mjs"
import {room as kitchen} from "./cook.mjs"
const shells={mercer,gallery,kitchen}
import {readFileSync} from 'node:fs'
import {Tile,digest} from '../native-stage/landscape.mjs'
import {cameraHotkeys} from '../native-stage/valley.mjs'
import {props} from './props.mjs'
const read=name=>readFileSync(new URL(name,import.meta.url))
const body=(name,params)=>read(name+'.wgsl').toString().replace(/@([A-Z]+)/g,(_,k)=>{
  if(!(k in params))throw Error('Missing room uniform '+k)
  return Number(params[k]).toFixed(6)
})
const catalog={
  mercer:{palette:['Whiskey','Riviera','Steel'],name:'MERCER    /    NEW YORK',sub:'AFTER HOURS',shots:[
    ['overture','House lights','After Hours','New York  ·  Session 01'],
    ['crate','Record pick','Side A','What made you listen twice?'],
    ['talk','Conversation','In the room','An independent voice'],
    ['needle','Needle drop','The B-side','Behind the production'],
    ['outro','Last call','Until next time','Live from Mercer Street']]},
  gallery:{palette:['Ultramarine','Rust','Onyx'],name:'THE GALLERY    /    01',sub:'THE REVEAL',shots:[
    ['atrium','Preview','The Reveal','A study in blue'],
    ['unveil','Unveil','Fold No. 1','A continuous surface'],
    ['profile','Artist','The maker','On working with curves'],
    ['finish','Detail','Lacquer','Pigment and polish'],
    ['edition','Edition','The collection','Edition 01   /   12']]},
  kitchen:{palette:['Basil','Saffron','Berry'],name:'TEST KITCHEN    /    01',sub:'MISE EN PLACE',shots:[
    ['fresh','Start here','Lemon dressing','Makes one small jar'],
    ['prep','Prep','Zest and juice','1 lemon  ·  a pinch of salt'],
    ['whisk','Whisk','Whisk in oil','3 tbsp extra virgin olive oil'],
    ['taste','Taste','Season to taste','Black pepper  ·  fresh herbs'],
    ['serve','Serve','Finish the salad','Dress just before serving']]}
}
const pair=id=>({landscape:id+'-landscape',vertical:id+'-vertical'})
const pass=id=>({kind:'pass',id})
const source=id=>({kind:'sourceLayer',id})
const zero=[0,0,0]
const lens=(x,y,z,tx,ty,tz=0,fov=42)=>({eye:[x,y,z],target:[tx,ty,tz],fov})
const home=lens(0,0,9,0,0)
const material={rotation:zero,color:[1,1,1],roughness:.38,metallic:0}
const slider=(label,v,min=0,max=1)=>({label,input:{kind:'slider',min,max,default:v}})
const text=(s,value,id)=>({label:s,input:{kind:'text',default:value},bindings:[{property:'text',path:id,layouts:[]}]})
const vec=(x,y,z)=>[x,y,z]
// Give graphMeshVisible tight bounding spheres. A single material can span
// every wall, so batching only by material defeats per-view frustum culling.
// Partition whole triangles and snap each new centre to the vertex codec's
// grid. Re-encoding preserves world coordinates at the original precision.
export function spatialBatches(parts,limit){
  function batch(item,faces){
    const {tile}=item
    const lo=[Infinity,Infinity,Infinity],hi=lo.map(v=>-v)
    for(const f of faces)for(let k=0;k<3;k++){
      const {p}=tile.points[tile.indices[f+k]]
      for(let a=0;a<3;a++){lo[a]=Math.min(lo[a],p[a]);hi[a]=Math.max(hi[a],p[a])}
    }
    const span=hi.map((m,a)=>m-lo[a])
    const axis=span.indexOf(Math.max(...span))
    const center=span.map((w,a)=>lo[a]+w/2)
    const score=span[axis]>3&&faces.length>=600?span[axis]*faces.length:0
    return {item,faces,axis,center,score}
  }
  const groups=parts.map(item=>batch(item,Array.from({length:item.tile.indices.length/3},(_,i)=>3*i)))
  while(groups.length<limit){
    const best=groups.reduce((a,b)=>a.score>=b.score?a:b)
    if(!best.score)break
    const {faces,item,axis,center}=best,{points,indices}=item.tile
    const halves=[[],[]]
    for(const f of faces){
      const side=points[indices[f]].p[axis]+points[indices[f+1]].p[axis]+points[indices[f+2]].p[axis]
      halves[Number(side>center[axis]*3)].push(f)
    }
    if(halves.some(side=>side.length<12)){best.score=0;continue}
    groups.splice(groups.indexOf(best),1,...halves.map(part=>batch(item,part)))
  }
  return groups.map(({item,faces,center},index)=>{
    const {tile:old}=item
    const step=old.scale/8192
    const origin=center.map(v=>step*Math.round(v/step))
    const tile=new Tile(old.id+'-'+index,origin,old.scale)
    const ids=new Map()
    for(const face of faces)for(let k=0;k<3;k++){
      const src=old.indices[face+k]
      if(!ids.has(src)){
        const {p,c,n}=old.points[src]
        ids.set(src,tile.point(p,c,n))
      }
      tile.indices.push(ids.get(src))
    }
    return {...item,tile}
  })
}
function surfaces(id){
  const kitchen=id==='kitchen',gallery=id==='gallery'
  const geometry={},objects=[],vertical={}
  const graph={version:1,duration:24,looping:true,nodes:[{op:'time',id:'turn'},{op:'sine',id:'pulse',cycles:2}],bindings:[]}
  function add(item,alt){
    objects.push({...material,...item})
    if(alt)vertical[item.id]=alt
  }
  function baked(tile,roughness,metallic,wide,tall,reflection){
    const data=tile.encode(),key=tile.id
    geometry[key]=data
    const transform=([x,y,z,sx,sy=sx,sz=sx,ry=0])=>({position:vec(x,y,z),scale:vec(sx,sy,sz),rotation:[0,ry,0]})
    add({id:key,mesh:{vertexClip:{digest:digest(data)}},...transform(wide),roughness,metallic,reflection},tall&&transform(tall))
  }
  const shell=shells[id]()
  const walls=id==='mercer'?spatialBatches(shell,39):shell
  for(const {tile,roughness,metallic,portrait} of walls){
    baked(tile,roughness,metallic,[...tile.center,tile.scale],portrait)
  }
  const screen=kitchen?[-1.12,.21,-.52,2.18,1.27]:gallery?[-1.92,-.05,-.74,1.98,1.43]:[-1.43,.08,-.68,2.27,1.33]
  const card=gallery?[-1.92,-1.794,-.53,1.65,.514]:kitchen?[2.37,.44,-.36,1.153,1.04]:[2.21,.15,-.47,1.199,1.2]
  const hostTall=gallery?[0,1.08,-1.21,1.51,1.03]:[0,1.105,-.94,1.66,1.17]
  const signTall=gallery?[-.85,-.732,.19,.808,.683]:[0,-.558,-.47,1.52,.47]
  // One articulated cabinet per screen. A second transform repositions the
  // complete assembly for vertical without reauthoring its media or lighting.
  for(const [slot,box,alt] of [[0,screen,hostTall],[1,card,signTall]]){
    const label=slot?'folio':'display'
    const brass=kitchen?[181,125,61]:gallery?[95,86,72]:[162,104,58]
    const rim=new Tile(id+'-'+label+'-frame',[0,0,0],1)
    rim.box([0,0,-.098],[2.074,2.094,.143],[27,25,21])
    rim.box([0,0,-.042],[2.062,2.075,.045],brass)
    rim.box([0,0,-.02],[2.049,2.061,.027],[41,38,32])
    rim.box([0,0,-.008],[2.015,2.018,.012],[14,14,15])
    for(const x of [-.95,.95]){
      rim.box([x,-1.018,0],[.024,.007,.007],[255,203,137])
      rim.box([x,1.018,0],[.024,.007,.007],[255,203,137])
    }
    baked(rim,.22,.57,[...box,1],[...alt,1],{input:0,strength:.29,spill:.23})
    const transform=([x,y,z,w,h])=>({position:[x,y,z],scale:[w,h,1],textureAspect:w/h})
    add({mesh:'panel',id:label,input:slot,...transform(box)},transform(alt))
    // A supporting cleat fastens each monitor to the back wall.
    const mount=new Tile(id+'-'+label+'-mount',[0,0,0],1)
    for(const x of [-.66,.66])mount.box([x,0,-1.53],[.115,1.42,2.83],[42,39,35])
    baked(mount,.41,.65,[...box,1],[...alt,1])
  }
  const ctrl={screen,hostTall,card,signTall}
  if(!gallery){
    // Milled oak slats, stone edge, recessed toe kick and metallic inlay.
    const mill=new Tile(id+'-cabinet',[0,0,0],2)
    const w=kitchen?3.62:3.15
    const stone=kitchen?[220,207,182]:[65,44,29]
    mill.box([0,-1.886,1.45],[w*2-.21,.68,1.52],[36,26,21])
    mill.box([0,-2.22,1.45],[2*w-.31,.06,1.1],[18,18,15])
    for(let n=0;n<98;n++){
      const x=(2*w-.24)*((n+.5)/98-.5)
      const v=1+.12*Math.cos(38*n)
      mill.box([x,-1.867,2.211],[(w*2-.24)/109,.57,.057],(kitchen?[152,103,52]:[79,46,24]).map(c=>v*c))
    }
    mill.box([0,-1.55,1.45],[2*w-.065,.027,1.584],[206,158,79])
    mill.box([0,-1.48,1.45],[2*w,.114,1.605],stone)
    mill.box([0,-1.415,1.45],[2*w-.022,.018,1.60],stone.map(c=>c*1.1))
    baked(mill,.34,.11,[0,0,0,2],null,{input:0,strength:.08,spill:.14})
  }
  if(!gallery){
    // Bake a gradual penumbra onto the same floor plane as the island.
    const foot=new Tile(id+'-toe',[0,0,0],2)
    const w=kitchen?3.47:3
    for(let n=0;n<12;n++){
      const f=n/12
      const color=(kitchen?[214,190,157]:[145,98,64]).map(c=>c*(1-f*.8))
      foot.box([0,-2.239+.0006*n,1.45],[2*w+.84*(1-f),.003,1.46+.84*(1-f)],color)
    }
    baked(foot,.92,0,[0,0,0,2])
  }
  const scale=gallery?1.17:kitchen?.85:.96
  const pivot=gallery?[1.74,-2.24,1.18,scale]:[.925,-1.409,1.43,scale]
  const mobile=gallery?[.73,-2.24,1.18,.735]:[.19,-1.407,1.49,scale*.709]
  for(const {tile,roughness,metallic} of props(id)){
    baked(tile,roughness,metallic,pivot,mobile,{input:0,strength:.14,spill:.075})
    if(gallery&&!tile.id.startsWith('gallery-pedestal')){
      graph.bindings.push({target:tile.id,property:'rotateY',signal:'turn',from:0,to:360})
    }
  }
  graph.bindings.push({signal:'pulse',property:'lightRed',from:1.14,to:1.38})
  const scene={objects,graph,camera:[{seconds:0,...home},{seconds:24,...home}],
    ambient:gallery?[.68,.66,.62]:kitchen?[.67,.633,.55]:[.51,.47,.44],lightDirection:[-.46,.77,.59],lightColor:[1.22,1.07,.93]}
  return {geometry,render:{kind:'geometry',scene,vertical},...ctrl}
}
const swatches={
  mercer:['.49,.174,.049','.026,.237,.192','.093,.155,.217'],
  gallery:['.056,.113,.51','.578,.16,.032','.06,.063,.077'],
  kitchen:['.075,.244,.165','.57,.271,.033','.37,.079,.08']
}
function lettering(rects,screen){
  const aspect=screen[3]/screen[4]
  const h=Math.min(1024,1024/aspect)
  const w=1024
  const coords=(y,ht)=>[.071*w,y*h,w*.859,ht*h]
  rects.push(coords(.045,.177),coords(.278,.417),coords(.756,.204))
  return h
}
export async function interior(id){
  const cfg=catalog[id]
  const gallery=id==='gallery',kitchen=id==='kitchen'
  const {geometry,render,screen,hostTall,card,signTall}=surfaces(id)
  const objects={},views={},looks=[],segments=[],controller={fields:{},sections:[]}
  const section=(key,label,fields,collapsed=true)=>{
    Object.assign(controller.fields,fields)
    controller.sections.push({id:key,label,controls:Object.keys(fields),collapsed})
  }
  section('camera-fit','Camera framing',{
    'subject-x':{label:'Position',input:{kind:'position',vertical:'subject-y',default:.5}},
    'subject-y':slider('Height',.47),'subject-zoom':slider('Zoom',1,1,2.4),
    glass:slider('Glass sheen',.45)},false)
  section('light','Lighting',{
    exposure:slider('Room exposure',1,.32,1.42),spill:slider('Bounce',.36,0,1.3),
    rail:slider('Ceiling wash',.75,0,1.8),temperature:slider('Warmth',kitchen?.57:gallery?.48:.59)
  },false)
  section('finish',kitchen?'Recipe card':gallery?'Catalogue':'Record sleeve',{
    theme:{label:'Palette',input:{kind:'choice',options:cfg.palette,default:0}},
    ink:slider('Print opacity',1),chase:slider('Motion',1,0,2.5),varnish:slider('Varnish',.64),
    imprint:text('Series',cfg.name,'imprint')
  })
  function shader(key,inputs,fields,code){
    objects[key]={inputs,render:{kind:'surface',fields,shader:code}}
  }
  const aspect=x=>x[3]/x[4]
  shader('lens',[source('host')],['subject-x','subject-y','subject-zoom','glass'],
    body('monitor',{WIDE:aspect(screen),TALL:aspect(hostTall)}))
  objects.art={render,inputs:[pass('lens'),pass('print')]}
  shader('room',[pass('art')],['exposure','spill','rail','temperature'],body('architecture',{}))
  const cameraRoles={host:{label:kitchen?'Chef':gallery?'Curator':'Presenter',paths:['stage/host'],followCamera:true}}
  // One continuous circuit. Aim vectors go from the stage through the west,
  // north and east walls. No 180 degree turn crosses a zero-length view.
  const west=lens(1.82,-.37,4.74,-5.65,.56,3.52,59)
  const rear=lens(.96,1.12,3.65,-.65,.1,10.3,60)
  const east=lens(-1.92,-.18,4.59,5.7,.47,5.07,56)
  const close=gallery?lens(-.22,.53,5.35,.89,-.39,1.2,51)
    :lens(.065,1.62,4.13,.213,-1.29,1.42,52)
  const shots=[home,west,rear,east,close,home]
  const poses=[home,west,rear,east,close,lens(-2.17,.27,6.87,-.12,.26,0,46)]
  for(const [i,[key,title,main,sub]] of cfg.shots.entries()){
    const layouts=Object.values(pair(key))
    const head=key+'-lead',line=key+'-line'
    const layers=[{id:'host',landscape:[0,0,1,1],vertical:[0,0,1,1],content:{kind:'source',source:'camera',fit:'cover'}}]
    const fields={[head]:text('Title',main,head),[line]:text(kitchen?'Method':'Subtitle',sub,line)}
    section(key+'-copy',title,fields)
    const a=[],b=[]
    const H=lettering(a,card),V=lettering(b,signTall)
    for(const [j,field] of ['imprint',head,line].entries()){
      const ff=controller.fields[field]
      ff.bindings[0].layouts.push(...layouts)
      const rect=(arr,w,h)=>arr.map((n,k)=>n/(k%2?h:w))
      const maxH=Math.min(a[j][3],b[j][3])
      const value=ff.input.default
      const size=Math.floor(Math.min(maxH*.802,[46,150,66][j],846/(.58*value.length)))
      layers.push({id:field,landscape:rect(a[j],1920,1080),vertical:rect(b[j],1080,1920),
        content:{kind:'text',value},style:{text:{align:'left',weight:[650,810,560][j],fontSize:size,
          ink:{color:j===0?'#FFE9B4':'#FFFAEE',opacity:1}}}})
    }
    looks.push({id:key,layers})
    const frames=[129,145,149,157,140][i]
    const file=read('placard.wgsl').toString()
    const plugs={A:swatches[id][0],B:swatches[id][1],C:swatches[id][2],H:H.toFixed(4),V:V.toFixed(4),D:(frames/30).toFixed(5)}
    const print='print-'+key
    shader(print,[{kind:'layers',nodes:['imprint',head,line]}],['theme','ink','chase','varnish'],
      file.replace(/@([A-Z]+)/g,(_,k)=>plugs[k]))
    views[key]={output:'room',inputs:{art:[pass('lens'),pass(print)]}}
    segments.push({id:key,title,look:key,frames,marks:[
      {frame:0,camera:shots[i]},
      {frame:frames-2,camera:shots[i+1]}]})
  }
  objects.art.inputs=views[looks[0].id].inputs.art
  return {images:{},geometry,views:poses,segments,
    design:{id,op:'authorSet',cameraHotkeys,cameraRoles,controller,looks,layoutTransitionMs:0,
      scene:{version:1,clock:'timeline',objects,views}}}
}
