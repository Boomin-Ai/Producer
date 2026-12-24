// A four-bar loop at 150 BPM. The drive envelope is ordinary editable keyframes.
// The same layer data works without a file, an input device, or a wall clock.
import {applyMotion} from '../motion.mjs'
import {setDesign} from '../set.mjs'

export function pressure() {
  const key=(property,at,value)=>({property,at,value,easing:'ease'})
  const drive=[0,36,60,96,132,156,180].flatMap(at=>[
    key('detail',at,1),key('detail',at+3,.37),key('detail',at+10,.035)
  ])
  for(const at of [35,59,95,131,155,179,191])drive.push(key('detail',at,.035))
  const tilt=[key('width',0,.14),key('width',86,.44),key('width',191,.14)]
  const layer=(kind,accent,opacity,keys)=>({
    id:kind,kind,x:.5,y:.5,size:.397,angle:0,speed:1,opacity,color:'#FF0D56',accent,
    keys:structuredClone([...drive,...keys]).sort((a,b)=>a.at-b.at)
  })
  const layers=[
    layer('embers','#E0EDFF',.96,tilt),
    layer('speaker','#E0EDFF',1,tilt),
    layer('filaments','#7733FF',.90,[
      key('width',0,0),key('width',96,0),key('width',126,1),key('width',144,1),key('width',180,0)
    ])
  ]
  return {fps:30,cuts:[],motion:[{id:'pressure',text:'Pressure',start:0,duration:192,composition:{seed:138,layers}}]}
}

export function pressureLive() {
  const {fps,motion}=pressure()
  const {edit}=applyMotion({edit:{name:'PRESSURE',fps,titles:[],clips:[]}},motion)
  const design=setDesign(edit,'pressure-live')
  const {title,topic}=design.controller.fields
  topic.input.default='THE NIGHT SESSION'
  const ink=color=>({color,opacity:1})
  const stage={fill:{kind:'linear',from:ink('#09060C'),to:ink('#030307'),angle:125}}
  for(const look of design.looks){
    for(const layer of look.layers){
      if(layer.id==='floor')layer.style=stage
      if(layer.id==='topic')layer.content.value=topic.input.default
    }
  }
  // A full-canvas opener has no camera to obscure. On switching to a host
  // layout, the loop keeps its phase in the reserved mark above the feed.
  const label=(id,field,landscape,vertical,color,fontSize)=>({
    id,landscape,vertical,content:{kind:'text',value:field.input.default},
    style:{text:{fontSize,weight:700,align:'center',ink:ink(color)}}
  })
  design.motionBadge.fullLook='anthem'
  design.looks.unshift({id:'anthem',layers:[
    {id:'floor',landscape:[0,0,1,1],vertical:[0,0,1,1],content:{kind:'group'},style:stage},
    label('title',title,[.03,.05,.22,.07],[.09,.078,.82,.076],'#FFF5FA',48),
    label('topic',topic,[.75,.88,.22,.065],[.085,.841,.83,.05],'#FF4788',28)
  ]})
  return design
}

// One continuous clock for surface drift throughout the three camera moves.
export function firstLight() {
  const properties=['size','x','y','angle','width','detail']
  const camera=[
    [0, 1.17, 0.58, 1.49, -11, 0.015, 0.04],
    [68, 1.11, 0.59, 1.4, -13, 0.14, 0.13],
    [144, 1.05, 0.59, 1.35, -15, 0.345, 0.34],
    [171, 0.99, 0.57, 1.28, -15, 0.406, 0.47],
    [182, 0.963, 0.57, 1.24, -15, 0.523, 0.99],
    [216, 0.894, 0.53, 1.11, -14, 0.64, 0.75],
    [258, 0.78, 0.5, 0.94, -13, 0.779, 0.55],
    [292, 0.65, 0.5, 0.84, -10, 0.82, 0.64],
    [359, 0.366, 0.5, 0.591, -6, 0.84, 0.39]
  ]
  const keys=camera.flatMap(([at,...values])=>properties.map((property,i)=>({
    at,property,value:values[i],easing:'ease'
  })))
  const horizon={id:'horizon',kind:'horizon',x:.5,y:.92,size:.8,angle:0,
    speed:.39,opacity:1,width:.12,detail:.45,color:'#FF611C',accent:'#384DFF',keys}
  return {fps:30,cuts:[],motion:[{id:'first-light',text:'First Light',start:0,duration:360,
    size:.1,portrait:{x:.5,y:.29,size:.1},composition:{seed:28,layers:[horizon]}}]}
}
