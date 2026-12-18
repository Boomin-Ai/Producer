// Data-only Web Animations style offsets. Native storage uses integer frames.
const unit=[0,1], xy={x:unit,y:unit,opacity:unit}
const props={
  text:{...xy,size:[.01,.3]},
  clip:{...xy,scale:[.1,3],width:[.1,2],height:[.1,2],rotation:[-360,360],contrast:[-1,1],saturation:[-1,1]},
  shape:{x:[-1,2],y:[-1,2],opacity:unit,width:unit,size:[0,4],angle:[-3600,3600],speed:[-10,10],detail:unit}
}
function requireValue(ok,field){
  if(!ok) throw Error('Invalid motion '+field)
}
export function compileKeys(points,target,duration,base=0){
  requireValue(Array.isArray(points)&&points.length>0&&points.length<=64,'keyframes')
  const keys=[]
  let previous=-1
  for(const {offset,easing='linear',...values} of points){
    requireValue(Number.isFinite(offset)&&offset>=0&&offset<=1,'offset')
    const at=base+Math.round(offset*(duration-1))
    requireValue(Number.isSafeInteger(at)&&at>previous,'offsets must resolve to increasing frames')
    previous=at
    requireValue(typeof easing==='string'&&/^(linear|hold|ease|bezier-\d{3}-\d{3})$/.test(easing),'easing')
    requireValue(Object.keys(values).length,'empty keyframe')
    for(const [property,value] of Object.entries(values)){
      const domain=props[target]
      requireValue(Object.hasOwn(domain,property)&&Number.isFinite(value)&&value>=domain[property][0]&&value<=domain[property][1],property)
      keys.push({at,property,value,easing})
      requireValue(keys.length<=64,'too many keys')
    }
  }
  return keys
}

export function recipe(c){
  const {recipe:name,duration:d,x=.5,y=.5,count=nDefault(name),size=.18}=c
  requireValue(!c.clip&&!c.shape&&!c.keyframes&&!c.effect&&!c.exit,'recipe with conflicting fields')
  requireValue(Number.isSafeInteger(d)&&d>=8,'recipe duration')
  if(name==='cascade'){
    requireValue(typeof c.text==='string'&&c.text.trim(),'cascade text')
    const words=c.text.trim().split(/\s+/u)
    requireValue(words.length<=12&&d>=4*words.length,'cascade length')
    return words.map((text,i)=>({...c,id:c.id+'-'+i,text,start:c.start+4*i,duration:d-4*i,
      y:y+(i-(words.length-1)/2)*(c.size??.065)*1.22,size:c.size??.065,
      portrait:{...c.portrait,y:(c.portrait?.y??y)+(i-(words.length-1)/2)*(c.portrait?.size??.05)*1.22,size:c.portrait?.size??.05},
      effect:'rise',attack:4}))
  }
  requireValue(['burst','orbit','ripple','shutter'].includes(name)&&!c.portrait,'recipe')
  requireValue(Number.isInteger(count)&&count>=1&&count<=16,'count')
  const layers=Array.from({length:count},(_,i)=>{
    const a=2*Math.PI*i/count
    const point=(offset,r,s,turn=0)=>({offset,x:x+r*Math.cos(a+turn),y:y+r*Math.sin(a+turn),size:s,easing:'ease'})
    let shape='disc',points
    switch(name){
      case 'burst':
        points=[point(0,0,0),point(.3,size*.65,.016),point(1,size,0)]
        break
      case 'orbit':
        points=Array.from({length:7},(_,j)=>({...point(j/6,size,j===0||j===6?0:.012,j*Math.PI/6),easing:'linear'}))
        break
      case 'ripple':
        shape='ring'
        points=[{offset:0,size:0,opacity:0},{offset:.16+.48*i/count,size:.015,opacity:1,easing:'ease'},{offset:1,size,opacity:0}]
        break
      case 'shutter':
        shape='box'
        points=[{offset:0,x:i%2?-1:2,size:.01,easing:'ease'},{offset:.5,x:.5,size:1.3,easing:'ease'},{offset:1,x:i%2?2:-1,size:0}]
        break
    }
    return {shape,id:name+'-'+i,keys:compileKeys(points,'shape',d)}
  })
  return [{...c,text:c.text??name,shape:layers[0].shape,effect:'none',layers}]
}
function nDefault(name){return name==='ripple'?3:name==='shutter'?2:10}
