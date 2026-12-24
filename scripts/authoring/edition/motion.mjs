// Five acts with a shared clock. Type remains editable, and the scene
// resolves in the picture before the product name comes in.
import {readFileSync} from 'node:fs'
export const commercial={
  kinetic:{
    cuts:[0,84,167,270,373,450],colors:['Ignition','Acid','Ice'],detail:'Afterburn',
    scenes:[
      ['camera','A spark','ONE FRAME','',''],
      ['clock','Charge the rail','BUILD SPEED','',''],
      ['splice','Enter the gate','MAKE THE CUT','',''],
      ['studio','Break the barrier','GO LIVE','',''],
      ['maker','Producer','PRODUCER','','From first frame to live.']
    ]
  },
  orchard:{
    cuts:[0,75,164,270,360,450],colors:['Amber','Emerald','Azure'],detail:'Gold dust',
    scenes:[
      ['seed','A secret','A WHISPER','',''],
      ['stem','Metamorphosis','TAKES SHAPE','',''],
      ['bloom','Unfurl','FINDS A BEAT','',''],
      ['stage','Flight','TAKES FLIGHT','',''],
      ['maker','Producer','PRODUCER','','Give sound a shape.']
    ]
  },
  headline:{
    cuts:[0,87,174,261,358,450],colors:['Tungsten','Cyan','Vermilion'],detail:'City lights',
    scenes:[
      ['story','Blackout','CITY ASLEEP','',''],
      ['edit','A single source','ONE CAMERA','',''],
      ['frame','The signal rises','ONE SIGNAL','',''],
      ['air','Citywide','EVERY SCREEN','',''],
      ['maker','Producer','PRODUCER','','Turn a room into a broadcast.']
    ]
  }
}
const files=new Map()
function read(id){
  if(!files.has(id))files.set(id,readFileSync(new URL('./motion-'+id+'.wgsl',import.meta.url),'utf8'))
  return files.get(id)
}
const number=n=>Number(n).toFixed(4)
const input=id=>({kind:'pass',id})
const columns=(label,min,max,value)=>({label,input:{kind:'slider',min,max,default:value}})
const choice=(label,options)=>({label,input:{kind:'choice',options,default:0}})
const sampled=`
let firstFrame=select(@OFFSET,frame.cameraTarget.w-1.,frame.cameraTarget.w>0.);
let frameAt=clamp(firstFrame+floor(clock*30.+.001),0.,449.);
let seek=vec2<f32>((frameAt+.5)/900.,.5);
let energy=textureSampleLevel(input1,linear_sampler,seek,0.).rgb*frame.params.y;
let rawDrive=textureSampleLevel(input1,linear_sampler,seek+vec2<f32>(.5,0.),0.).rgb;
let surge=vec3<f32>(rawDrive.x*frame.params.y,mix(frameAt/450.,rawDrive.y,min(1.,frame.params.y)),rawDrive.z);
`
const timing=`
let shot=@SHOT;
let clock=frame.info.z;
let progress=clamp(clock*30./@LENGTH,0.,1.);
let now=clock+@OFFSET/30.;
let tall=frame.info.x<frame.info.y;
let aperture=frame.info.xy/min(frame.info.x,frame.info.y);
let unit=1./min(frame.info.x,frame.info.y);
`
const atlas=(id,value,slot,weight,fontSize,align)=>{
  // Size is fixed in design pixels. Portrait has the same glyphs with
  // independently composed origins, travel and clean aperture.
  const bounds=(w,h)=>[16/w,(16+slot*188)/h,1040/w,188/h]
  return {id,landscape:bounds(1920,1080),vertical:bounds(1080,1920),
    content:{kind:'text',value},style:{text:{align,weight,fontSize,ink:{color:'#FFFFFF',opacity:1}}}}
}

export async function motion(id,settings={}){
  if(!Object.hasOwn(commercial,id))throw Error('Unknown commercial '+id)
  const script=commercial[id],cuts=settings.breaks??script.cuts
  if(!Array.isArray(cuts)||cuts.length!==6||cuts[0]!==0||cuts[5]!==450||
    Array.from(cuts).some((n,i)=>!Number.isSafeInteger(n)||(i>0&&n-cuts[i-1]<30)))
    throw Error('Provide 5 shots of 30+ frames, starting at 0 and ending at 450')
  const looks=[],segments=[],objects={},views={}
  const fields={
    palette:choice('Palette',script.colors),
    response:columns('Sound reaction',0,1.5,1),
    pace:columns('Motion',0,2,1),
    detail:columns(script.detail,0,1.5,1),
    camera:choice('Presenter',['Off','Reveal','Always']),
    crop:columns('Camera zoom',1,2.5,1),
    height:columns('Camera Y',0,1,.5),
    type:columns('Title size',.7,1.08,1),
    travel:columns('Type motion',0,1.5,1)
  }
  const sections=[
    {id:'art',label:'Art direction',controls:['palette','response','pace','detail']},
    {id:'onscreen',label:'Camera',controls:['camera','crop','height'],collapsed:true},
    {id:'lettering',label:'Type',controls:['type','travel'],collapsed:true}
  ]
  const sound={kind:'image',asset:id+'-response'},video={kind:'sourceLayer',id:'live-camera'}
  const creative=['palette','response','pace','detail']
  const flex=id==='orchard'
  for(const [idx,[look,title,main,line,caption]] of script.scenes.entries()){
    const frames=cuts[idx+1]-cuts[idx]
    const section={id:look+'-copy',label:title,controls:[],collapsed:true}
    const text=[]
    const add=(name,label,value,slot,weight,size)=>{
      if(value==='')return
      const key=look+'-'+name
      text.push(atlas(key,value,slot,weight,size,'center'))
      fields[key]={label,input:{kind:'text',default:value},bindings:[{
        path:key,property:'text',layouts:[look+'-landscape',look+'-vertical']
      }]}
      section.controls.push(key)
    }
    const weight=idx===4?860:680
    add('headline','Line one',main,0,weight,idx===4?150:104)
    add('continuation','Line two',line,1,weight,156)
    add('caption','Caption',caption,2,flex?540:710,48)
    if(idx===4)add('address','Website','producer.dev',3,670,49)
    sections.push(section)
    const sub={OFFSET:number(cuts[idx]),SHOT:number(idx),LENGTH:number(frames),FLORAL:flex,INK:id==='headline',DOUBLE:line!==''}
    function surface(key,body,inputs,controls){
      const ref=look+'-'+key
      const shader=(timing+body).replace(/@([A-Z]+)/g,(_,name)=>{
        if(!Object.hasOwn(sub,name))throw Error('Unknown motion token '+name)
        return sub[name]
      })
      objects[ref]={render:{kind:'surface',shader,fields:controls},inputs}
      return input(ref)
    }
    // The motion controller reads two tiny seekable RGB strips. No per-frame
    // state needs to survive a seek or an orientation change.
    const foundation=surface('ground',sampled.replaceAll('input1','input0')+read(id+'-ground'),[sound],creative)
    const art=surface('subject',sampled+read(id+'-hero'),[foundation,sound],creative)
    const optics=surface('lens',read('optics'),[art,video],['camera','crop','height','palette'])
    const letters=surface('titles',read('letters'),[optics,{kind:'layers',nodes:text.map(t=>t.id)}],['type','travel','palette','response'])
    const presenter={id:'live-camera',landscape:[0,0,1,1],vertical:[0,0,1,1],content:{kind:'source',source:'camera',fit:'cover'}}
    looks.push({id:look,layers:[presenter,...text]})
    views[look]={output:letters.id}
    segments.push({id:look,title,frames,look})
  }
  const design={op:'authorSet',id,layoutTransitionMs:0,looks,controller:{fields,sections},
    cameraRoles:{host:{label:'Presenter',paths:['stage/live-camera'],followCamera:true}},
    scene:{version:1,clock:'timeline',objects,views}}
  return {design,segments}
}
