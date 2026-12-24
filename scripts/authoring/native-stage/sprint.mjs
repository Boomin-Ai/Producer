// A single 54-beat run at 162 BPM. Keep edit decisions in frames and
// matching viewpoints at the five layout hand-offs.
const pose = (eye,target,fov=41)=>({eye,target,fov})
const zero=[0,0,0]
const home=pose([0,0,3],zero,40)
const lens=pose([-1.09,.793,.11],[-.78,.895,-.44],28)
const rim=pose([-.68,1.28,.61],[-.21,.944,-.052],46)
const booth=pose([-.81,.43,3.05],[-.05,.046,0],43)
const low=pose([-.3,-.31,3.04],[0,.024,0],42)
const split=pose([.18,.085,3.07],zero,41)
const back=pose([.6,.385,3.36],[0,.02,0],41)
const pull=pose([0,.15,3.63],[0,-.04,0],40)
export const sprintViews=[home,lens,rim,booth,low,pull]
export const timing=[0,111,200,311,511,600]
export const pairFor=id=>({landscape:id+'-landscape',vertical:id+'-vertical'})
// Absolute attacks from the original recording. Leave a readable hold
// before each twelve-frame move to the next print.
const arrival=[317,356,378,411,445,484]
const sweep=[]
for(let n=0;n<6;n++){
  const f=n/5
  const view=pose([.09-.26*f,.045-.09*f,3.07-.045*Math.sin(f*Math.PI)],[0,.005,0],40.5)
  const start=arrival[n]-timing[3]
  const end=n<5?arrival[n+1]-timing[3]-12:189
  sweep.push([start,view,.87,.54+.14*f,n/6],[end,view,.97,.55+.14*f,n/6])
}
const marks=[
  [[0,lens,1.13,.035,0],[21,rim,1.02,.097,0],[48,booth,1.14,.138,.06],[66,home,.91,.167,.86],[105,low,1.1,.225,1]],
  [[0,low,1.1,.225,.51],[24,home,1,.29,.91],[55,booth,.98,.344,1],[83,split,1.06,.398,.6]],
  [[0,split,1.06,.398,.6],[44,back,1.02,.431,1],[105,home,.99,.505,1]],
  [[0,home,.99,.505,0],...sweep,[194,home,1,.72,5/6]],
  [[0,home,1,.72,.68],[23,booth,1.14,.79,1],[60,home,1,.875,1],[83,pull,1.04,.943,0]]
]
export function sprintRun(i,duration,layout) {
  if(!marks[i] || duration!==timing[i+1]-timing[i])throw Error('Sprint requires 600 frames and the five authored cut points')
  const schedule={},cues={}
  for(const [frame,camera,key,hue,value] of marks[i]){
    const ms=Math.round(frame*1000/30)
    if(frame>=duration || frame in schedule)throw Error('Invalid Sprint mark')
    schedule[frame]=ms
    cues[ms]={layout,camera:structuredClone(camera),stageLook:[key,hue,value,i+1],
      fields:{},visible:{},zoom:[1,1],pan:[0,0]}
  }
  return {cues,schedule}
}

export function directSprint(studio,headlines){
  studio.title='Attention Is Currency · In 20'
  const {design,show,sequences}=studio
  const host=design.looks[0].layers[0]
  const controller=design.controller={fields:{},sections:[]}
  design.looks=show.segments.map(block=>{
    const {id,sequence}=block
    Object.assign(block,pairFor(id))
    const layers=[structuredClone(host)]
    if(id==='guest'){
      layers.push({...host,id:'guest',content:{...host.content,source:'rtc-guest'}})
      const {placements}=sequences[sequence]
      placements.push({...placements[0],id:'guest-camera',source:'rtc-guest'})
    }
    if(id==='guest'||id==='brand-review'){
      const names=id==='guest'?[['host-name','Host','KLEVELAND'],['guest-name','Guest','GUEST']]:[['review-title','Title','BRAND REVIEW']]
      const section={id:id+'-labels',label:id==='guest'?'Guest names':'Brand Review',controls:[]}
      for(const [i,[key,title,value]] of names.entries()){
        const rect=(w,h)=>[12/w,i*120/h,535/w,120/h]
        layers.push({id:key,landscape:rect(1920,1080),vertical:rect(1080,1920),
          content:{kind:'text',value},style:{text:{align:'left',weight:850,fontSize:64,ink:{color:'#FFFEF2',opacity:1}}}})
        controller.fields[key]={label:title,input:{kind:'text',default:value},
          bindings:[{path:key,property:'text',layouts:Object.values(pairFor(id))}]}
        section.controls.push(key)
      }
      controller.sections.push(section)
    }
    if(id==='opening-bell'||id==='the-rant'){
      const {layers:text,fields,section}=headlines(id)
      layers.push(...text)
      Object.assign(controller.fields,fields)
      controller.sections.push(section)
    }
    return {id,layers}
  })
  design.cameraRoles.guest={label:'Guest',paths:['stage/guest'],followCamera:true}
  return studio
}
