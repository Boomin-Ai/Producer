// Kinetic concert hall. The aperture is square in pixels for both canvases.
export function resonance(){
  const stage={palette:0,camera:0,depth:.65,roughness:.28,light:1,haze:1,reflection:1,
    motion:1,speed:1,voice:1,bass:1,music:1,event:1}
  const ink=(color,opacity=1)=>({color,opacity})
  const feed=(id,source,landscape,vertical,radius)=>({
    id,landscape,vertical,
    style:{radius,border:{width:3,ink:ink('#F1C182',.89)}},
    content:{kind:'source',source,fit:'cover'}
  })
  const circle=(x,y,s,portrait=false)=>{
    const w=portrait?s:s*9/16,h=portrait?s*9/16:s
    return [x-w/2,y-h/2,w,h]
  }
  const text='R E S O N A N C E'
  const mark=()=>({id:'title',landscape:[.28,.904,.44,.056],vertical:[.06,.88,.88,.044],
    style:{text:{fontSize:30,weight:600,align:'center',ink:ink('#FFE6B6')}},content:{kind:'text',value:text}})
  return {op:'authorSet',id:'resonance',resonance:stage,
    controller:{fields:{title:{label:'Show title',input:{kind:'text',default:text},
      bindings:[{path:'title',property:'text'}]}},
      sections:[{id:'identity',label:'Marquee',controls:['title']}]},
    looks:[
      {id:'aperture',layers:[feed('host','camera',circle(.5,.467,.658),circle(.5,.47,.766,true),414),mark()]},
      {id:'duet',layers:[
        feed('host','camera',[.112,.214,.377,.518],[.14,.125,.72,.361],44),
        feed('guest','rtc-guest',[.511,.214,.377,.518],[.14,.502,.72,.361],44),mark()]},
      {id:'solo',layers:[feed('host','camera',[.224,.196,.552,.552],[.11,.227,.78,.486],42),mark()]}
    ]}
}
