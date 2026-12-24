// Rasterize native text at a fixed 1024 × 208 design size for both
// outputs. The curved-wall shot projects this atlas onto the host glass.
const copy = {
  'opening-bell':['Opening Bell','01   /   OPENING BELL','THE COST OF ATTENTION'],
  'the-rant':['The Rant','05   /   THE RANT','POSTING ISN’T A STRATEGY']
}

export function headlines(id) {
  if(!Object.hasOwn(copy,id)) throw Error('Unknown headline segment '+id)
  const [label,deck,headline]=copy[id]
  const layouts=[id+'-landscape',id+'-vertical']
  const layers=[], fields={}, nodes=[]
  function add(role,title,value,y,height,fontSize,weight,color){
    const key=id+'-'+role
    const rect=(w,h)=>[58/w,y/h,938/w,height/h]
    layers.push({id:key,landscape:rect(1920,1080),vertical:rect(1080,1920),
      content:{kind:'text',value},
      style:{text:{fontSize,weight,align:'left',ink:{color,opacity:1}}}})
    fields[key]={label:title,input:{kind:'text',default:value},
      bindings:[{path:key,layouts,property:'text'}]}
    nodes.push(key)
  }
  add('deck','Section',deck,19,65,41,750,'#DAFA56')
  add('headline','Headline',headline,81,104,63,850,'#F9FAFF')
  const section={id:id+'-copy',label:label+' headline',controls:[...nodes]}
  return {layers,fields,section,nodes}
}
