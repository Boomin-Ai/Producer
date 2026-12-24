// A fully editable six-second loop. The same scene can be used offline,
// mapped to recorded video or bound to a host role on a live set.
export function gimbal(input){
  const camera=(distance,fov)=>[0,1.5,3,4.5,6].map((seconds,i)=>({
    seconds,eye:[[0,0,distance],[.35,.18,distance],[0,.3,distance],[-.35,.18,distance],[0,0,distance]][i],
    target:[0,0,0],fov
  }))
  const nodes=[{id:'turn',op:'time'},{id:'breath',op:'sine',cycles:2,phase:-.25},
    {id:'lift',op:'keys',curve:'smooth',keys:[[0,0],[1,.92],[3,.12],[4,1],[6,0]].map(([seconds,value])=>({seconds,value}))},
    {id:'inverse',op:'invert',a:'breath'},{id:'spark',op:'multiply',a:'breath',b:'lift'},
    {id:'flare',op:'add',a:'inverse',b:'spark'}]
  const bindings=[],objects=[]
  const drive=(target,property,signal,from,to)=>bindings.push({...(target?{target}:{}),property,signal,from,to})
  const gold=[.94,.5,.089],cobalt=[.036,.24,.9],ice=[.48,.84,1]
  function part(id,mesh,r,color,extra={}){
    objects.push({id,mesh,color,scale:[r,r,r],position:[0,0,0],rotation:[0,0,0],
      roughness:.18,metallic:.78,emission:.08,engraving:[0,0],tube:.04,...extra})
  }
  const reflection=input?{reflection:{input:0,strength:.78}}:{}
  part('core',input?'disc':'sphere',.62,cobalt,input?{input:0}:{engraving:[24,12]})
  if(!input)drive('core','rotateY','turn',0,360)
  drive('core','emission','lift',.03,.52)
  part('bezel','torus',.65,gold,{tube:.052,...reflection})
  for(let i=0;i<5;i++){
    const id='band-'+i
    part(id,'torus',.78+i*.155,[ice,gold,cobalt,ice,gold][i],{tube:[.02,.065,.012,.031,.016][i],
      rotation:[0,0,i*32],engraving:[i===1?84:0,0],...reflection})
    drive(id,'rotateX',i%2?'lift':'breath',i%2?-18:15,i%2?-68:63)
    drive(id,'rotateZ','turn',i*32,i*32+(i%2?-360:360))
    drive(id,'emission',i%2?'spark':'inverse',.12,.68)
  }
  for(let i=0;i<12;i++){
    const id='pin-'+i,angle=i*Math.PI/6
    part(id,'sphere',i%3?.023:.05,i%3?ice:gold,{position:[1.51*Math.cos(angle),1.51*Math.sin(angle),0]})
    drive(id,'emission',i%3?'flare':'lift',.15,1.3)
  }
  drive(null,'lightBlue','lift',.86,2.1)
  drive(null,'ambientRed','spark',.09,.42)
  const world={objects,graph:{version:1,looping:true,duration:6,nodes,bindings},camera:camera(4.7,47),
    portraitCamera:camera(6.9,52),lightDirection:[.55,.82,.6],lightColor:[1.2,1.04,.86],ambient:[.09,.16,.32]}
  return {fps:30,cuts:[],motion:[{id:'gimbal',start:0,duration:180,world,...(input?{inputs:[input]}:{}),
    composition:{seed:23,layers:[{id:'index',kind:'disc',size:.007,x:.5,y:.935,color:'#FFD485'}]}}]}
}
