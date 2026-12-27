// The arena perimeter is built in wall space. +Z points toward the field.
import {tau,range,group,mesh,quad,box,cyl,pipe,lettering,chevrons} from './arena-art-kit.mjs'
import {teams} from './arena-art-players.mjs'

const {sin,cos,min,max,abs,PI}=Math
const steel='#394b59',coal='#1c2833',iron='#768692',yellow='#f8ad27',cream='#fff1cc'
export const roofMaterials={
  deck:{surface:'concrete',color:'#727876'},
  pier:{surface:'concrete',color:'#515966'},
  masonry:{surface:'brick',color:'#ac6750'},
  cladding:{surface:'metal',color:'#536776',metallic:.43,roughness:.41,engraving:[2.1,.72]},
  signal:{color:'#ff8a20',emission:1.4},
  luminaire:{color:'#ffedc2',emission:1.22},
  glass:{surface:'window',color:'#577f92',metallic:.17,roughness:.3},
  bronze:{surface:'window',color:'#977b5a',metallic:.17,roughness:.3},
  blue:{surface:'window',color:'#345267',metallic:.17,roughness:.3},
  woven:{surface:'concrete',color:'#ffffff',roughness:.8},
  type:{color:'#ffffff',emission:.27}
}

// Crossed safety web. Clip the two families of cords to the posts. Each
// strand uses a single narrow ribbon rather than a tessellated cylinder.
function net(w){
  const m=mesh(),h=4.59,r=.008
  for(const s of [-1,1])for(let i=0;i<(w+h)/.39;i++){
    const x=-w/2-h+.39*i+.138
    const a=max(0,-w/2-x),b=min(h,w/2-x)
    if(b-a<.038)continue
    const p=(y,k)=>[s*(x+y)+k,.97+y,-.068]
    quad(m,p(a,-r),p(a,r),p(b,r),p(b,-r),'#263847')
  }
  return m
}

function barrier(bays,step,end,side){
  const w=bays*step,posts=[]
  const cushions=mesh('vinyl')
  posts.push(net(w),box([0,.435,0],[w,.98,.24],'pier'),
    box([0,.927,0],[w,.091,.285],coal),
    box([0,5.57,0],[w,.049,.048],steel))
  for(let i=0;i<=bays;i++){
    const x=i*step-w/2,team=teams[+(end?side<0:x*side<0)]
    posts.push(box([x,2.97,-.091],[.096,5.96,.116],steel),
      box([x,1.019,-.081],[.174,.432,.193],team.kit),
      box([x,5.619,-.09],[.133,.153,.143],iron))
    if(i===bays)break
    const left=x+.036,right=x+step-.036,z=.135
    quad(cushions,[left,.052,z],[right,.052,z],[right,.873,z],[left,.873,z],i%3?coal:steel)
    const m=i%3===0?team.kit:team.trim
    quad(cushions,[left,.071,.145],[right,.071,.145],[right,.138,.145],[left,.138,.145],m)
    const center=x+step/2
    if(i%3===0)posts.push(lettering(team.name,.344,cream,[center,.495,.145],undefined,'type'))
    else if(i%3===1)posts.push(lettering('SWITCHYARD',.345,cream,[center,.495,.145],undefined,'badge'))
    else for(const q of [-1,0,1])posts.push(chevrons(.45,q?team.kit:cream,[center+q*.772,.495,.145]))
  }
  posts.push(cushions)
  return posts
}

// Cut panels on a flexible flag. The hoist stays fixed and the fly trails
// the same gust at different phases. All flags share a two-second clock.
function flag(x,y,z,team,phase){
  const m=mesh('woven'),columns=13,rows=8
  const points=t=>range((columns+1)*(rows+1),k=>{
    const v=Math.floor(k/(columns+1))/rows,a0=.24+.366*(.5-abs(v-.5))
    // Paired vertices trace the two chevrons as the fabric ripples.
    const u=[0,.07,.169,a0,a0+.005,a0+.14,a0+.145,a0+.227,a0+.232,
      a0+.367,a0+.372,.849,.959,1][k%(columns+1)]
    const a=tau*(u*1.42-t)+phase+.63*v
    return [2.96*u-.15*u*sin(a),1.42*(v-.5)-.405*u*u+u*.18*cos(a),.4*u*sin(a)+.44*u]
  })
  m.vertices=points(0)
  for(let j=0;j<=rows;j++)for(let i=0;i<=columns;i++){
    const k=j*(columns+1)+i
    m.colors.push(i===0?team.trim:[4,5,8,9].includes(i)?cream:team.kit)
    if(i && j)m.indices.push(k-columns-2,k-columns-1,k,k-columns-2,k,k-1)
  }
  m.poses={}
  m.loopSeconds=2
  m.fps=10
  m.keyframes=range(11,i=>{
    const weights={}
    if(i>1)weights['gust'+(i-1)]=0
    if(i && i<10){
      const key='gust'+i
      m.poses[key]=points(i/10)
      weights[key]=1
    }
    return {time:i*.2,weights}
  })
  return group([x,y,z],[m,box([0,-2.59,0],[.072,7.06,.072],iron),
    box([0,.958,0],[.141,.122,.141],'signal')])
}

function lightingTower(x,z,angle){
  const beams=[box([0,0,0],[2.92,1.39,.28],steel),
    box([0,.752,.122],[3.182,.137,.654],iron),
    box([0,-.732,.113],[3.077,.109,.54],coal)]
  for(let j=0;j<2;j++)for(let i=0;i<5;i++){
    const u=(i-2)*.575,v=(j-.5)*.651
    beams.push(box([u,v,.172],[.54,.527,.173],coal),
      cyl([u,v,.3],.23,.114,'luminaire',8,[90,0,0]))
  }
  const parts=[group([0,9.13,0],beams,[26,0,0]),
    box([0,4.344,0],[.305,9.22,.324],steel),box([0,1.067,0],[.576,2.22,.604],'pier'),
    box([0,7.96,0],[2.12,.16,.32],coal)]
  for(const s of [-1,1])parts.push(
    pipe([[0,7.06,0],[1.03*s,7.99,0],[1.03*s,9,0]],.073,steel,5))
  return group([x,0,z],parts,[0,angle,0])
}

// Box truss over a service concourse, with a central board flanked by
// chevron plates. The top arch carries two thin maintenance guardrails.
function gateway(team){
  const a=[
    box([0,4.81,-1.25],[26,.21,1.38],steel),
    box([0,3.12,-1.25],[26,.29,1.42],steel),
    box([0,2.97,-.707],[26,.092,.13],yellow),
    box([0,4.921,-.682],[26,.11,.2],iron),
    box([0,5.741,-.624],[25.53,.064,.068],iron),
    box([0,3.961,.083],[15.7,1.907,1.284],'cladding'),
    box([0,3.947,.792],[15.29,1.677,.16],coal),
    box([0,3.147,.874],[15.39,.061,.071],team.kit),
    lettering('SWITCHYARD',1.247,cream,[0,3.965,.904],undefined,'type'),
    box([0,-1.2,-3.2],[28,2.4,5.6],'pier')
  ]
  for(const s of [-1,1]){
    a.push(box([s*12.49,2,-1.27],[.65,6.55,.71],'cladding'),
      box([s*12.47,1.938,-.785],[.346,3.55,.354],team.trim),
      box([s*12.49,2.65,-.672],[.69,.294,.156],team.kit),
      box([s*12.49,3.903,-.831],[.68,1.221,.591],yellow),
      chevrons(1.07,team.kit,[s*6.58,3.98,.904],[0,0,s>0?180:0],'type'),
      lettering(team.name,.672,team.kit,[s*10.048,2.28,.784],undefined,'type'),
      box([s*10.048,2.282,.107],[4.054,1.352,1.31],coal),
      box([s*10.048,2.871,.766],[4.067,.11,.142],team.kit))
    for(let j=0;j<4;j++){
      const x=7.85+1.12*j
      a.push(box([(x+.56)*s,4,-.72],[.114,1.94,.17],j%2?iron:yellow,[0,0,s*(j%2?36:-36)]))
    }
  }
  for(let i=0;i<=16;i++)a.push(box([(i-8)*1.59,5.29,-.625],[.06,.842,.061],steel))
  return a
}

function clubhouse(){
  const a=[box([0,.18,-3.11],[35.4,6.64,4.97],'masonry'),
    box([0,2.384,-.47],[35,2.307,.32],'blue'),
    box([0,3.572,-2.63],[36.2,.261,6.23],'cladding'),
    box([0,1.297,-.394],[35.4,.256,.686],'deck'),
    box([0,3.468,.516],[36.2,.114,.092],yellow),
    box([0,4.789,-1.01],[35.3,.069,.081],iron)]
  for(let i=-8;i<=8;i++){
    a.push(box([i*2.173,4.22,-1.01],[.053,1.091,.073],steel),
      box([i*2.161,2.389,-.23],[.128,2.277,.224],iron))
    if(i%2)a.push(box([i*2.17,3.321,.03],[1.85,.057,.11],'luminaire'))
  }
  for(const s of [-1,1])a.push(box([s*13.8,4.31,-2.55],[4.68,1.277,2.402],'cladding'),
    box([s*13.8,4.99,-2.55],[4.97,.174,2.59],iron))
  return a
}

export function stadium(){
  const nodes=[box([0,-.649,0],[34,1.257,54],'deck'),box([0,-7.5,0],[32,13.2,52],'masonry')]
  for(const s of [-1,1]){
    nodes.push(group([0,0,24.48*s],barrier(7,4.14,true,s),[0,s<0?0:180,0]),
      group([14.49*s,0,0],barrier(12,4.08,false,s),[0,s<0?90:-90,0]),
      group([0,0,25.026*s],gateway(teams[+(s<0)]),[0,s<0?0:180,0]),
      group([16.08*s,0,0],clubhouse(),[0,s<0?90:-90,0]))
    for(const side of [-1,1]){
      nodes.push(lightingTower(15.94*side,21.68*s,(s<0?0:180)+s*side*32),
        flag(9.3*side,6.634,25.873*s,teams[+(s<0)],s+side*.95),
        flag(16.04*side,6.937,10.67*s,teams[+(s<0)],s-side*1.32))
    }
    nodes.push(lightingTower(s*15.943,0,-s*90))
  }
  return nodes
}

// Distant buildings use the native glazing shader. Close roofs get a
// parapet, setbacks, antennae, steel plant, vents and service enclosures.
function cityBlock(index,ring,radius,angle,rnd){
  const x=sin(angle)*radius,z=cos(angle)*radius
  const w=(9+rnd()*5)*(1+ring*.349),d=w*(.68+rnd()*.32)
  const along=(-.49*x-.9*z)/1.025,across=abs((.9*x-.49*z)/1.025)
  // Leave a valley in the skyline for the late sun to reach the field.
  const limit=along>0 && across<25+w*.7?max(3,(along-25-d*.5)*.347-1.4):85
  const h=min(limit,(6+ring*14)+(.25+rnd()**2)*(15+ring*19))
  const tall=h>31,glass=['glass','bronze','blue','glass'][index%4]
  const solid=ring===0 && index%3===0
  const out=[
    box([0,h/2-10,0],[w,h+20,d],solid?'masonry':glass),
    box([0,h+.213,0],[w+.24,.49,d+.283],'pier')
  ]
  if(solid){
    for(let y=h-1.67;y>-5;y-=3.25){
      out.push(box([0,y,d/2],[w-.86,1.729,.124],'blue'),
        box([0,y-1,d/2],[w-.574,.124,.394],iron))
    }
  }
  if(tall){
    const crown=(h>limit-1?1.3:3+rnd()*6)
    out.push(box([0,h+crown/2,0],[w*.681,crown,d*.712],index%3?'cladding':glass),
      box([0,h+crown+.191,0],[w*.724,.392,d*.746],steel))
    if(index%3){
      const radio=crown+4+rnd()*8
      out.push(box([0,h+radio/2,0],[.23,radio,.23],iron),
        box([0,h+radio,0],[.387,.662,.387],'signal'))
    }
    for(const s of [-1,1])out.push(box([s*(w*.5-.73),h/2-4,d/2],[1.06,h+8,.55],index%3?'pier':iron))
    if(index%3===0)for(let i=0;i<3;i++){
      out.push(box([0,h-2-i*1.16,0],[w+.064,.607,d+.074],steel))
    }
  }else{
    out.push(box([w*.13,h+.99,0],[w*.523,1.32,d*.44],'cladding'))
    if(index%2===0)for(const s of [-1,1]){
      out.push(cyl([s*w*.33,h+1.13,d*.29],.372,1.891,iron,7),
        cyl([s*w*.33,h+2.1,d*.29],.522,.178,steel,7))
    }
  }
  return group([x,0,z],out,[0,(PI+angle)*180/PI+8*(rnd()-.5),0])
}

function waterTower(x,z,h){
  const out=[box([0,-10,0],[11.9,18.8,10.8],'masonry'),
    box([0,-.321,0],[12.31,.67,11.12],'deck'),
    cyl([0,5.716,0],2.147,4.558,'cladding',20),
    {...cyl([0,8.53,0],2.35,1.387,'#914c2e',20),topRadius:.231},
    cyl([0,9.267,0],.293,.21,steel,12)]
  for(let j=0;j<5;j++)out.push(cyl([0,3.51+j*1.102,0],2.238,.147,iron,20))
  for(const s of [-1,1])for(const t of [-1,1]){
    out.push(box([1.342*s,1.738,1.342*t],[.245,3.587,.245],steel),
      box([0,1.712,1.342*t],[.132,4.021,.143],steel,[0,0,40*s]))
  }
  return group([x,h,z],out)
}

function chimney(x,z,h){
  return group([x,0,z],[
    {...cyl([0,h/2-9,0],2.125,h+18,'masonry',14),topRadius:1.111},
    cyl([0,h,0],1.26,.523,steel,14),
    cyl([0,h-1.649,0],1.199,1.351,cream,14),
    cyl([0,h-3.783,0],1.324,1.38,'#bf4924',14),
    cyl([0,h-5.832,0],1.425,1.382,cream,14),
    cyl([0,h+.341,0],.224,.27,'signal',8)
  ])
}

// Freight gantry. A suspended yellow truss and working cab distinguish
// the low industrial roofs from the stepped glass office towers.
function crane(x,z,h,heading){
  const a=[
    box([0,0,0],[1.36,2.18,1.398],yellow),
    box([-6.92,-.1,0],[3.04,1.66,2.684],'pier'),
    box([1.561,-.247,0],[1.511,1.95,1.698],yellow),
    box([1.585,-.051,0],[1.546,1.032,1.75],'blue'),
    box([0,3.95,0],[.372,5.984,.445],yellow),
    box([0,6.965,0],[.391,.332,.509],'signal'),
    box([7.91,.927,0],[33.21,.189,1.48],yellow),
    box([7.91,2.143,0],[33.209,.171,1.173],yellow)
  ]
  for(const s of [-1,1]){
    a.push(box([s*.787,-h/2,0],[.24,h+4,.66],yellow),
      pipe([[-8.09,2.108,s*.624],[0,6.834,s*.14],[22.09,2.109,s*.63]],.074,steel,4),
      box([18.6+s*.302,-2.88,0],[.051,7.61,.07],steel))
  }
  for(let i=0;i<28;i++)a.push(box([-8.07+1.18*i,1.531,0],[.133,1.725,.144],yellow,[0,0,i%2?44:-44]))
  for(let i=0;i<h/2;i++)a.push(box([0,-2*i,0],[.172,2.482,.183],yellow,[0,0,i%2?38:-38]))
  a.push(box([18.606,-6.989,0],[1.034,.716,.612],yellow))
  return group([x,h,z],a,[0,heading,0])
}

// Continue the city down to street level for the overhead broadcast camera.
// All road markings use one vertex-coloured mesh well below the player plane.
function streets(){
  const lane=mesh('woven'),out=[lane]
  function paint(x,z,w,d,tint,y=0){
    const h=-13.8+y
    quad(lane,[x-w/2,h,z+d/2],[x+w/2,h,z+d/2],[x+w/2,h,z-d/2],[x-w/2,h,z-d/2],tint)
  }
  paint(0,0,190,160,'#41464d')
  for(const side of [-1,1]){
    const x=side*21,z=side*31.5
    paint(x,0,9,105,'#252e39',.02)
    paint(0,z,150,9,'#252e39',.03)
    for(const sign of [-1,1]){
      paint(x+4.1*sign,0,.13,54,cream,.06)
      paint(0,z+4.1*sign,33,.13,cream,.06)
      paint(x+.16*sign,0,.085,54,yellow,.05)
      paint(0,z+.16*sign,33,.085,yellow,.05)
      for(let n=-4;n<=4;n++){
        paint(x+n*.83,sign*26.7,.42,1.61,'#ccc7ad',.08)
        paint(15.9*sign,z+n*.83,1.61,.42,'#ccc7ad',.08)
      }
    }
    for(let i=-4;i<=4;i++){
      const alt=i%2?-1:1
      paint(x+alt*2.7,i*5,1.8,4.2,'#18212b',.05)
      const car=[x+alt*2.69,-13.25,i*5+.21]
      out.push(group(car,[
        box([0,0,0],[1.61,.81,3.86],i%3?steel:yellow),
        box([0,.46,0],[1.48,.39,2.42],coal),
        box([0,.68,-.06],[1.43,.07,1.37],i%3?iron:yellow),
        box([0,.33,-1.93],[1.31,.16,.068],cream)]))
    }
    for(let row=-1;row<=1;row++){
      const top=-4.2+row*1.3
      out.push(box([side*34,top-5.8,row*15],[15,11.6,14],'masonry'),
        box([side*34,top,row*15],[15.3,.28,14.3],'deck'))
      for(let i=0;i<5;i++){
        out.push(box([side*32,top+.4,row*15+i*2-4],[4.2,.48,1.28],'cladding'),
          box([side*32,top+.67,row*15+i*2-4],[3.91,.06,.87],'blue'))
      }
    }
  }
  return out
}
export function skyline(rnd){
  const nodes=streets()
  for(const [ring,count] of [14,23,35].entries()){
    for(let i=0;i<count;i++){
      const theta=tau*(i+.07+ring*.387+rnd()*.186)/count
      nodes.push(cityBlock(i,ring,[50,88,139][ring]+rnd()*(5+ring*5),theta,rnd))
    }
  }
  nodes.push(crane(31,-46,22,12),crane(-36,37,24,-123),
    waterTower(11,-36,3.546),waterTower(-28,7,3.521),waterTower(23,31,4.24),
    chimney(-38,-24,25),chimney(-43,-28,29),chimney(37,9,23),chimney(40,17,21))
  return nodes
}
