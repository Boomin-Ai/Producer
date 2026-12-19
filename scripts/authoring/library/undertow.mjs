// Camera space in world units. One rig, two framings. Phase is in turns
// for expressions and radians for the individual bell contractions.
const wave=(base,amplitude,period,phase=0,voice=0)=>({base,amplitude,period,phase,voice})
const pose=([x,y,z,r],phase)=>({
  position:[wave(x,.065,17,phase),wave(y,.083,11,phase+.2,.023),wave(z,.09,16,phase+.35)],radius:r
})
const specimen=(id,component,phase,landscape,vertical)=>({
  id,component,phase,landscape:pose(landscape,phase),vertical:pose(vertical,phase)
})
const rig=(sway)=>({
  position:[wave(0,sway,22),wave(0,.06,19,.15),wave(5,.09,27,.2)],
  target:[wave(0,.046,21,.1),wave(0,.049,15,.4),0],
  fov:wave(50,.52,29,.5)
})
export function undertow(){
  const motionScene={
    version:1,clock:'live',speed:1,
    microphone:{floorDb:-52,fullDb:-17,attackMs:36,releaseMs:310},
    glow:wave(1.12,.1,7,0,.59),deform:wave(.86,.07,8,0,.36),
    camera:rig(.24),portraitCamera:rig(.13),
    components:{
      aurelia:{mesh:'medusa',color:[1,.155,.421]},iris:{mesh:'medusa',color:[.42,.19,1]},
      blue:{mesh:'medusa',color:[.09,.47,.94]},ice:{mesh:'medusa',color:[.08,.72,1]}
    },
    instances:[
      specimen('north','ice',3,[-4.8,3,-5,.59],[-1.83,3.76,-5,.41]),
      specimen('east','blue',1,[3.8,3,-4,.57],[1.46,2.84,-4,.58]),
      specimen('shelf','ice',4,[5.10,1.61,-3,.71],[-1.16,-2.93,-3,.5]),
      specimen('west','blue',5,[-4.15,-1.91,-1,.39],[1.25,-2.06,-1,.28]),
      specimen('ember','iris',3.7,[3.15,-.37,-.4,.77],[.42,-1.84,-.4,.50]),
      specimen('lead','aurelia',0,[-2.68,.15,0,.92],[-.51,1.41,0,.595])
    ]
  }
  const presenter=(w,h)=>({id:'host',landscape:w,vertical:h,
    style:{radius:36,border:{width:2,ink:{color:'#B2EEFD',opacity:.71}}},
    content:{kind:'source',source:'camera',fit:'cover'}})
  const title=(id,value,landscape,vertical,fontSize,color)=>({
    id,landscape,vertical,content:{kind:'text',value},
    style:{text:{fontSize,weight:600,align:'center',ink:{color,opacity:1}}}
  })
  const copy='U N D E R T O W'
  const control={label:'Show title',input:{kind:'text',default:copy},bindings:[{path:'title',property:'text'}]}
  const identity=()=>title('title',copy,[.302,.882,.396,.068],[.1,.745,.8,.052],30,'#C1EFF8')
  return {op:'authorSet',id:'undertow',motionScene,
    controller:{fields:{title:control},sections:[{id:'identity',label:'Show title',controls:['title']}]},
    looks:[
      {id:'drift',layers:[presenter([.295,.136,.41,.728],[.1,.276,.8,.45]),identity()]},
      {id:'tide',layers:[presenter([.232,.123,.536,.74],[.052,.237,.896,.49]),identity()]},
      {id:'shoal',layers:[presenter([.379,.288,.242,.43],[.215,.335,.57,.32]),identity()]}
    ]}
}
