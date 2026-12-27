// Switchyard kits. Players look down -Z. The stance leans into the marker,
// with one foot advanced. Upper and lower parts share the standing origin.
import {range,tau,group,box,oval,pipe,cyl,shell,shade,mesh,lettering,chevrons} from './arena-art-kit.mjs'

const {sin,cos,hypot}=Math
const coal='#101720',rubber='#1b2631',fabric='#243649',edge='#465468',chrome='#9db1bc',white='#f8f4d7'
export const teams=[
  {name:'TIDE',kit:'#06e0df',trim:'#00717d',bright:'#68fff1',paint:'#03fff4'},
  {name:'EMBER',kit:'#ff6010',trim:'#a63111',bright:'#ffb52a',paint:'#ff6a04'}
]
export const playerMaterials={
  lens:{surface:'cornea',color:'#ffffff'},
  jersey:{surface:'concrete',color:'#ffffff'},
  tideBall:{color:teams[0].paint,roughness:.21,emission:.85},
  emberBall:{color:teams[1].paint,roughness:.21,emission:.85},
  paint:{color:'#ffffff',roughness:.27,emission:.33}
}
const norm=v=>v.map(x=>x/hypot(...v))
const delta=(b,a)=>a.map((x,i)=>b[i]-x)
const cross=([x,y,z],[a,b,c])=>[y*c-z*b,z*a-x*c,x*b-y*a]
const profile=(rows,n=10,material)=>shell(rows,n,([y,w,d,c,x=0,z=0],t)=>
  [[x+w*cos(t),y,z-d*sin(t)],c],material)

// A local orthogonal frame along a limb keeps the cuffs round even at
// steep firing angles. Each row sets length fraction, radius and dye.
function sleeve(a,b,rows,n=8){
  const span=delta(b,a),v=norm(span)
  const across=norm(cross([1,0,0],v)),up=cross(v,across)
  return shell(rows,n,([s,r,c],t)=>[
    a.map((x,i)=>x+s*span[i]+r*(cos(t)*across[i]+sin(t)*up[i])),c
  ],'jersey',false)
}

function leg(s,{trim,kit}){
  const heel=.155*s,toe=.164*s,step=.072*s
  const knee=.154*s,lead=-.115+.032*s
  return [
    profile([
      [.065,.061,.081,rubber,heel,step],[.151,.065,.064,fabric,heel,step],
      [.17,.073,.066,trim,heel,step],[.185,.075,.067,kit,heel,step],
      [.32,.083,.092,fabric,knee,lead*.38+step*.62],[.424,.079,.084,rubber,knee,lead],
      [.5,.078,.09,coal,knee,lead],[.564,.093,.095,trim,knee,lead*.83],
      [.62,.092,.101,fabric,knee,lead*.66],[.76,.109,.112,fabric,.123*s,-.022],
      [.887,.109,.117,rubber,.108*s,.007]
    ],8,'jersey'),
    oval([knee,.45,lead-.064],[.075,.116,.046],edge,8,4,[-6,0,0]),
    box([knee,.475,lead-.107],[.068,.014,.007],kit),
    box([s*.235,.69,lead*.416],[.015,.181,.049],kit,[16,-s*5,-s*7]),
    profile([
      [.004,.074,.145,coal,toe,step-.05],[.028,.077,.15,white,toe,step-.05],
      [.045,.075,.146,rubber,toe,step-.05],[.078,.071,.139,fabric,toe,step-.046],
      [.117,.065,.079,trim,heel,step],[.151,.062,.065,coal,heel,step+.004]
    ],8),
    box([toe,.098,step-.099],[.06,.018,.051],kit,[-27,0,0])
  ]
}

function helmet({trim,kit,bright}){
  const parts=[
    profile([
      [1.43,.067,.071,rubber,0,-.108],[1.485,.117,.134,coal,0,-.12],
      [1.574,.135,.149,trim,0,-.105],[1.64,.142,.145,rubber,0,-.102],
      [1.701,.147,.152,kit,0,-.105],[1.756,.128,.137,kit,0,-.105],
      [1.802,.082,.09,bright,0,-.107],[1.82,.028,.035,kit,0,-.114]
    ],12),
    // Protective lower grille and a curved reflective visor with a dark gasket.
    profile([
      [1.45,.058,.038,coal,0,-.227],[1.467,.077,.053,trim,0,-.223],
      [1.531,.109,.079,kit,0,-.211],[1.568,.124,.072,coal,0,-.207]
    ],10),
    profile([
      [1.544,.112,.069,coal,0,-.202],[1.567,.136,.094,rubber,0,-.193],
      [1.645,.143,.086,coal,0,-.193],[1.677,.117,.076,trim,0,-.187]
    ],12),
    profile([
      [1.563,.11,.082,'#172234',0,-.208],[1.59,.134,.098,'#1b2636',0,-.2],
      [1.63,.137,.095,'#40647a',0,-.196],[1.648,.126,.082,'#ccb483',0,-.195]
    ],12,'lens'),
    oval([0,1.67,-.205],[.153,.021,.131],rubber,10,4,[-5,0,0]),
    ...range(3,i=>box([0,1.48+.018*i,-.281-.004*i],[.078+i*.009,.009,.009],coal))
  ]
  for(const s of [-1,1]){
    parts.push(cyl([s*.141,1.59,-.104],.056,.026,kit,8,[0,0,90]),
      cyl([s*.158,1.59,-.104],.033,.011,coal,8,[0,0,90]),
      box([s*.139,1.684,-.131],[.013,.02,.124],white))
  }
  return parts
}

// The marker root is on the bolt axis. A displaced feed neck keeps the
// line of sight open. The close version adds milled ports, rail hardware,
// trigger guard, pressure bottle and loader lid, all in the same frame.
function marker({trim,kit,bright},detail=false){
  const axis=[90,0,0],n=detail?22:8
  const barrel=(z,len,r,c)=>cyl([0,0,z],r,len,c,n,axis)
  const out=[
    barrel(-.3,.375,.018,coal),barrel(-.455,.058,.022,trim),
    barrel(-.176,.116,.026,kit),barrel(-.112,.049,.029,rubber),
    box([0,-.003,-.004],[.053,.063,.233],fabric,undefined,detail ? .014 : 0),
    barrel(.021,.223,.032,trim),
    box([0,-.082,.066],[.042,.14,.054],rubber,[-12,0,0]),
    cyl([0,-.081,-.131],.025,.136,rubber,n),
    cyl([0,-.139,-.131],.027,.019,kit,n),
    pipe([[0,.012,-.028],[.071,.095,-.022]],.019,fabric,n)
  ]
  if(detail) {
    // A single moulded shell with a gasket groove. The filler neck has
    // a deep skirt so no seams open up against the sloped back.
    out.push(profile([
      [.062,.021,.053,coal,.083,-.02],[.073,.049,.094,rubber,.083,-.011],
      [.091,.066,.122,fabric,.083,-.004],[.109,.074,.137,rubber,.083,-.003],
      [.112,.074,.138,kit,.083,-.003],[.115,.075,.138,kit,.083,-.003],
      [.116,.076,.139,coal,.083,-.003],[.121,.076,.14,coal,.083,-.003],
      [.123,.077,.14,trim,.083,-.003],[.141,.077,.14,trim,.083,-.003],
      [.156,.073,.135,trim,.083,-.004],[.17,.064,.122,fabric,.083,-.009],
      [.183,.046,.085,rubber,.083,-.016],[.186,.029,.065,coal,.083,-.016]
    ],28),
    group([.083,.193,.069],[
      cyl([0,-.026,0],.057,.046,rubber,n),
      cyl([0,-.007,0],.061,.013,trim,n),
      cyl([0,0,0],.059,.009,edge,n),
      cyl([0,.004,0],.053,.005,coal,n),
      cyl([0,.007,0],.04,.004,fabric,n),
      box([0,.004,.057],[.032,.017,.014],coal),
      box([0,.008,.064],[.026,.005,.008],bright),
      ...range(9,i=>{
        const t=(i+1)*tau/10
        return box([.054*sin(t),.004,.054*cos(t)],[.008,.006,.009],chrome,[0,360*(i+1)/10,0])
      })
    ],[30,0,0]),
      barrel(-.483,.016,.023,edge),barrel(-.476,.005,.0238,bright),
      barrel(-.43,.006,.023,kit),barrel(-.229,.017,.027,chrome),
      barrel(-.226,.009,.0277,coal),barrel(-.126,.01,.03,bright),
      barrel(.13,.021,.031,rubber),barrel(.142,.012,.026,chrome),
      barrel(.148,.006,.023,coal),barrel(.152,.005,.009,bright),
      pipe([[0,-.025,-.058],[0,-.087,-.042],[0,-.097,-.018],[0,-.102,.058]],.006,edge,8),
      pipe([[0,-.026,.014],[0,-.048,.012],[0,-.076,.023]],.006,chrome,8),
      box([0,-.157,.074],[.05,.035,.096],trim,undefined,.007),
      oval([0,-.16,.242],[.058,.059,.151],rubber,18,10),
      cyl([0,-.16,.155],.054,.024,kit,n,axis),
      box([0,.034,.041],[.025,.01,.094],coal),
      box([0,.04,.083],[.018,.008,.014],bright))
    for(const s of [-1,1]){
      out.push(box([.028*s,-.003,.001],[.006,.025,.172],kit,[3,0,0]),
        box([.028*s,-.022,.005],[.005,.009,.133],coal),
        chevrons(.029,bright,[.083+.078*s,.137,-.012],[0,90*s,0]),
        box([.083+.073*s,.137,.043],[.006,.017,.049],rubber,[0,-12*s,0]),
        box([.083+.076*s,.137,.043],[.003,.005,.037],bright,[0,-12*s,0]))
      for(let i=0;i<8;i++){
        const z=-.417+i*.02
        out.push(cyl([.012*s,.012,z],.0045,.005,edge,7,[0,0,-45*s]),
          cyl([.013*s,.013,z],.0032,.005,coal,7,[0,0,-45*s]))
      }
      for(const z of [-.075,.009,.084]){
        out.push(cyl([.031*s,-.002,z],.0068,.005,rubber,8,[0,0,90]),
          cyl([.033*s,-.002,z],.005,.004,chrome,6,[0,0,90]))
      }
    }
    for(let i=0;i<5;i++)out.push(barrel(-.211+i*.012,.004,.0268,trim))
    for(let i=0;i<8;i++)out.push(box([0,.039,.006+i*.009],[.028,.004,.005],edge))
  }else out.push(
    oval([.083,.13,-.005],[.074,.062,.138],rubber),
    oval([.083,.143,-.002],[.076,.043,.139],trim,8,4))
  return out
}

function upper(team,number){
  const {trim,kit,bright}=team
  const torso=profile([
    [.82,.152,.109,coal,0,.012],[.875,.198,.126,fabric,0,.012],
    [.954,.187,.14,rubber,0,.01],[1.004,.18,.125,trim],
    [1.065,.168,.114,kit,0,-.018],[1.119,.169,.115,trim,0,-.031],
    [1.255,.208,.132,kit,0,-.055],[1.351,.236,.14,kit,0,-.08],
    [1.397,.214,.129,bright,0,-.091],[1.433,.128,.105,trim,0,-.094],
    [1.479,.098,.093,coal,0,-.096]
  ],12,'jersey')
  const parts=[torso,...helmet(team),
    box([0,.944,.114],[.352,.109,.102],rubber),
    box([0,1.234,.067],[.223,.186,.038],trim,[-10,0,0]),
    lettering('0'+number,.118,white,[0,1.234,.088],[-10,0,0]),
    box([0,1.353,.064],[.222,.018,.012],white),
    chevrons(.09,white,[0,1.284,-.207],[10,180,0]),
    group([.106,1.48,-.413],marker(team))
  ]
  for(let i=-2;i<=2;i++){
    parts.push(cyl([i*.064,.986,.168],.03,.158,fabric,6),
      cyl([i*.064,1.064,.168],.031,.019,kit,6))
  }
  for(const s of [-1,1]){
    const shoulder=[s*.205,1.337,-.092]
    const elbow=s>0?[.277,1.153,-.23]:[-.144,1.173,-.347]
    const fist=s>0?[.127,1.399,-.352]:[.084,1.401,-.536]
    parts.push(sleeve(shoulder,elbow,[
      [-.19,.063,bright],[.05,.104,kit],[.37,.091,kit],[.4,.09,white],
      [.49,.087,white],[.51,.086,trim],[.82,.077,fabric],[1.05,.063,coal]
    ]),oval(elbow,[.077,.08,.069],rubber,7,4),
    sleeve(elbow,fist,[[0,.069,rubber],[.29,.077,trim],[.62,.064,kit],[.77,.057,kit],
      [.79,.058,white],[.87,.06,rubber],[1,.047,coal]]),
    oval(fist,[.055,.067,.049],fabric,8,4))
  }
  return parts
}

function gloves(team){
  const {kit,trim,bright}=team
  const out=[group([.17,-.17,-.445],marker(team,true),[6.8,7,0])]
  for(const s of [-1,1]){
    const lead=s<0
    const fist=lead?[.134,-.235,-.563]:[.201,-.25,-.386]
    const elbow=lead?[-.245,-.4,-.149]:[.435,-.437,-.095]
    const at=(f,d)=>elbow.map((x,i)=>x+(fist[i]-x)*f+d[i])
    out.push(sleeve(elbow,fist,[
      [0,.094,trim],[.18,.091,kit],[.22,.095,trim],[.23,.098,rubber],[.26,.099,fabric],
      [.36,.091,fabric],[.41,.091,kit],[.45,.086,bright],[.46,.084,kit],
      [.59,.08,trim],[.63,.076,kit],[.73,.069,kit],[.75,.068,coal],
      [.83,.064,fabric],[.85,.063,edge],[.87,.061,coal],[1,.05,coal]
    ],16),
    sleeve(elbow,fist,[[.53,.09,rubber],[.55,.091,chrome],[.565,.09,rubber],
      [.65,.085,rubber],[.66,.086,white],[.681,.083,coal]],16),
    oval(fist,[.046,.064,.052],rubber,16,8),
    oval(at(.9,[.005*s,.01,.001]),[.053,.05,.055],fabric,16,8),
    pipe([at(.915,[.026*s,.029,.024]),at(.975,[.015*s,.054,.003]),at(1,[.007*s,.061,-.023])],.018,fabric,12,true),
    oval(at(1,[.007*s,.061,-.023]),[.016,.019,.02],edge,10,6))
    for(let i=0;i<4;i++){
      const y=.033-i*.022,z=!lead && i===0?-.037:0
      const digits=[[.019*s,y,.016],[.031*s,y,-.014],[.011*s,y+.002,-.046+z*.5],
        [-.022*s,y,-.055+z],[-.036*s,y-.002,-.041+z]]
      out.push(pipe(digits.map(d=>at(1,d)),.0132,rubber,9,true),
        oval(at(1,digits[1]),[.017,.012,.019],i===0?kit:edge,9,5))
    }
    const label=at(.599,[.001,.079,.031])
    out.push(group(label,[
      box([0,0,0],[.066,.047,.013],coal,undefined,.005),
      box([0,0,.007],[.056,.038,.003],fabric),
      chevrons(.026,bright,[0,0,.009])
    ],[-54,-s*15,0]))
  }
  return out
}

// Paint lies in local XY. A fan with an irregular rim and satellite drops
// does not need any transparency or a texture projecting onto other walls.
function splat(team){
  const m=mesh('paint'),c=team.paint
  function blob(x,y,r,n,main){
    const k=m.vertices.length
    m.vertices.push([x,y,main ? .036 : .012])
    m.colors.push(team.bright)
    for(let i=0;i<n;i++){
      const t=tau*i/n,h=main ? .61+.36*(sin(7*t+1)*.5+.5)**5+.03*cos(5*t) : 1
      m.vertices.push([x+r*cos(t)*h,y+r*sin(t)*h,0])
      m.colors.push(shade(c,.87+.13*cos(t*5)))
      m.indices.push(k,k+i+1,k+1+(i+1)%n)
    }
  }
  blob(0,0,1,38,true)
  for(let i=0;i<7;i++){
    const t=i*tau/7+.27
    blob(.873*cos(t),.873*sin(t),.063+.021*cos(3*t),6,false)
  }
  return m
}

export function playerActors(){
  const actors=[]
  // The repeated poses mark rigid, externally controlled casters as moving
  // for the camera-local shadow pass, without simulating or keying a pose.
  function actor(id,children,fill){
    const a={id,position:[0,0,0],nodes:[{type:'group',children,keyframes:[{time:0}],fps:2,loopSeconds:1}]}
    // Lift team dyes slightly so players remain distinct in deep shade.
    if(fill)a.emissionTrack=[[0,fill]]
    actors.push(a)
  }
  for(let i=0;i<10;i++){
    const team=teams[Math.floor(i/5)]
    actor('body'+i,upper(team,1+i%5),.113)
    actor('left'+i,leg(-1,team),.083)
    actor('right'+i,leg(1,team),.083)
  }
  actor('hands',gloves(teams[0]))
  for(let i=0;i<36;i++)actor('ball'+i,[
    {type:'sphere',radius:1,segments:8,rings:6,material:i%2?'emberBall':'tideBall'}
  ])
  for(let i=0;i<24;i++)actor('spot'+i,[splat(teams[i%2])])
  return actors
}
