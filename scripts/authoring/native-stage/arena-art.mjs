// Switchyard · a repurposed freight terminal above the city.
import {stadium,skyline,roofMaterials} from './arena-art-roof.mjs'
import {group,mesh,quad,shell,tau,shade,randomSource,lettering,chevrons} from './arena-art-kit.mjs'
import {teams,playerActors,playerMaterials} from './arena-art-players.mjs'

const {sin,cos,abs,max,min,hypot}=Math
const cream='#fff0c5',black='#152431',gunmetal='#44596a'
const materials={
  ...playerMaterials,...roofMaterials,
  grass:{color:'#ffffff',roughness:.91,surface:'foliage',engraving:[.38,.38]},
  chalk:{color:'#ffffff',roughness:.91,surface:'concrete',engraving:[.38,.38]},
  vinyl:{color:'#ffffff',roughness:.55},
  badge:{color:'#ffffff',roughness:.48,emission:.07}
}

function field(cover,rnd){
  const turf=mesh('grass'),marks=mesh('chalk'),rub=mesh('grass')
  const nodes=[turf,marks,rub]
  // The turf wears out sooner on the five break lanes and along bunker
  // edges. A dark contact strip sets the base of each pad into the grass.
  const nx=48,nz=80
  for(let j=0;j<=nz;j++)for(let i=0;i<=nx;i++){
    const x=(i/nx-.5)*29,z=(j/nz-.5)*49
    const lane=abs(sin((x+.85*sin(.5*z))*.556))
    let dist=100
    for(const pad of cover){
      dist=min(dist,hypot(max(0,abs(x-pad.x)-pad.hx),max(0,abs(z-pad.z)-pad.hz)))
    }
    const color=(lane<.29 || dist<.67) && rnd()>.31?'#647850':'#45785d'
    const stripe=sin(z*Math.PI/3)>0 ? .96 : 1.036
    const k=turf.vertices.length
    turf.vertices.push([x,0,z])
    turf.colors.push(shade(color,stripe*(.91+.18*rnd())*(.67+min(.33,dist*.6))))
    if(i && j)turf.indices.push(k-nx-2,k-1,k,k-nx-2,k,k-nx-1)
  }
  // Short, irregular tufts along the grain. One triangle each, no alpha.
  for(let i=0;i<1900;i++){
    const x=rnd()*28-14,z=rnd()*48-24,d=(rnd()-.5)*.11
    const k=rub.vertices.length
    rub.vertices.push([x,0,z],[x+.018,0,z-.013],[x+d,.005+.018*rnd(),z-.029])
    rub.colors.push('#516841','#4d654e',rnd()>.54?'#b7c278':'#97ba7c')
    rub.indices.push(k,k+1,k+2)
  }
  function stripe(x,z,w,d,color=cream,y=.006){
    quad(marks,[x-w/2,y,z+d/2],[x+w/2,y,z+d/2],[x+w/2,y,z-d/2],[x-w/2,y,z-d/2],color)
  }
  function arc(r,width,start,end,count,color){
    const p=(a,rad)=>[cos(a)*rad,.009,-sin(a)*rad]
    for(let i=0;i<count;i++){
      const a=start+(end-start)*i/count,b=start+(end-start)*(i+1)/count
      quad(marks,p(a,r),p(a,r+width),p(b,r+width),p(b,r),color)
    }
  }
  arc(2.36,.112,0,tau,72,cream)
  for(let i=0;i<40;i++)arc(2.63,i%5 ? .072 : .165,i*tau/40,(i+.42)*tau/40,2,cream)
  for(const s of [-1,1]){
    const team=teams[+(s<0)],rot=[-90,s>0?0:180,0]
    stripe(0,23.91*s,28,.135)
    stripe(0,19.68*s,27.84,.104)
    stripe(0,23.626*s,27.84,.233,team.kit)
    stripe(13.91*s,0,.138,47.68)
    stripe(8.18*s,0,11.32,.12)
    for(let z=-23;z<=23;z++){
      stripe(s*(z%5?13.576:13.37),z,z%5 ? .386 : .799,.072)
      if(z && abs(z)<20)stripe(s*5.64,z,.28,.044,'#d2d7ac')
    }
    for(const x of [-11,-6,0,6,11]){
      stripe(x,20.42*s,1.37,.119,team.kit)
      for(const dx of [-.66,.66])stripe(x+dx,20.77*s,.046,.51,team.kit)
    }
    nodes.push(lettering(team.name,1.27,cream,[0,.01,22.25*s],rot,'chalk'))
    for(const side of [-1,1]){
      nodes.push(chevrons(.85,team.kit,[side*4.26,.01,22.25*s],[-90,side>0?180:0,0],'chalk'))
      for(let k=0;k<16;k++){
        const x=side*(5.31+k*.494),z=22.25*s
        const p=(u,v)=>[x+u+.23*v,.008,z-v]
        quad(marks,p(0,-.48),p(.176,-.48),p(.176,.48),p(0,.48),team.trim)
      }
      for(let row=1;row<=2;row++){
        nodes.push(lettering(row+'0',.61,cream,[12.32*side,.008,s*row*6],rot,'chalk'))
      }
    }
  }
  return nodes
}

// Sew padded vinyl around rounded corners with shallow binding channels.
// The skin reaches the supplied half extents, including the rolled rim.
function pad({x,z,hx,hz,height:h},index,rnd){
  const r=min(.163,hx*.36,hz*.36,h*.168)
  const accent=z===0?'#ffbd28':teams[+(z<0)].kit
  const mid=z===0?'#304150':h<1.4?'#536575':index%2?'#385365':'#395263'
  const hem='#1e303d'
  const rows=[
    [0,.59,hem],[r*.29,.17,black],[r*.79,0,gunmetal],[r*.97,0,hem],
    [r*1.07,.084,black],[r*1.24,0,shade(mid,.76)],[h-r*1.98,0,mid],
    [h-r*1.85,.067,hem],[h-r*1.73,0,accent],[h-r*1.14,0,accent],
    [h-r*1.07,.053,black],[h-r*.92,0,cream],[h-r*.63,.018,cream],
    [h-r*.18,.286,mid],[h,.72,mid]
  ]
  const skin=shell(rows,16,([y,p,c],_,i)=>{
    const q=Math.floor(i/4),t=(q+(i%4)/3)*Math.PI/2
    const w=(q===1||q===2?-1:1)*(hx-r),d=(q>=2?-1:1)*(hz-r)
    return [[w+r*(1-p)*cos(t),y,-d-r*(1-p)*sin(t)],shade(c,.96+.058*rnd())]
  },'vinyl')
  const out=[skin]
  const detail=mesh('badge')
  for(let i=0;i<4;i++){
    const w=i%2?hz:hx,d=i%2?hx:hz,rot=[0,i*90,0]
    const panel=mesh('badge'),height=min(h*.33,(w-r)*.83)
    const stamp=(z===0 || w<1.22)?
      chevrons(height,cream,[0,h*.47,d+.006],undefined,'badge'):
      lettering(teams[+(z<0)].name,min(height*.855,(w-r)*.262),cream,[0,h*.47,d+.006],undefined,'badge')
    const face=[panel,stamp]
    function rect(x,y,a,b,c){
      const p=(u,v)=>[x+u*a,y+v*b,d+.005]
      quad(panel,p(-.5,-.5),p(.5,-.5),p(.5,.5),p(-.5,.5),c)
    }
    for(const side of [-1,1]){
      const off=side*(w-r)*.868
      rect(off,h*.48,(w-r)*.076,h*.511,hem)
      rect(off,h*.209,(w-r)*.081,h*.024,accent)
      rect(off,h*.754,(w-r)*.084,h*.014,cream)
      if(w>1.3){
        rect(off*.807,h*.51,.063,h*.355,black)
        rect(off*.681,h*.53,.024,h*.31,cream)
      }
    }
    // Sun-faded remnants of earlier rounds. Current hits use the much
    // brighter, wet splats provided by the moving actor set.
    if(w>.34 && h>.53)for(let j=0;j<3;j++){
      const u=(rnd()-.5)*(w-r)*1.66,v=h*(.26+rnd()*.39)
      const color=rnd()<.5?'#bd7043':'#56a1a0'
      const p=(x,y)=>[u+x,v+y,d+.009]
      const k=panel.vertices.length
      panel.vertices.push(p(0,0))
      panel.colors.push(color)
      for(let a=0;a<7;a++){
        const f=tau*a/7,b=.021+.045*rnd()
        panel.vertices.push(p(cos(f)*b,sin(f)*b))
        panel.colors.push(color)
        panel.indices.push(k,k+1+a,k+1+(a+1)%7)
      }
    }
    out.push(group([0,0,0],face,rot))
  }
  const y=h+.005,t=min(hx-r,hz-r)*.86
  out.push(chevrons(t,cream,[0,y,0],[-90,z<0?90:-90,0],'badge'))
  for(const s of [-1,1]){
    const a=(hx-r)*s*.82,b=min(.045,hx*.05)
    quad(detail,[a-b,y,hz-r],[a+b,y,hz-r],[a+b,y,-hz+r],[a-b,y,-hz+r],hem)
  }
  out.push(detail)
  return group([x,0,z],out)
}

export function arenaWorld(cover){
  const random=randomSource(27513)
  const nodes=field(cover,random)
  for(const [i,c] of cover.entries())nodes.push(pad(c,i,random))
  nodes.push(...stadium(),...skyline(random))
  return {
    format:'producer.world/1',id:'switchyard',title:'Switchyard',seed:27513,duration:20,
    light:{direction:[-.49,.37,-.9],color:[2.55,1.63,.91],ambient:[.315,.386,.476],haze:.0042},
    camera:[{time:0,eye:[0,1.57,21],target:[0,1.46,0],fov:68}],
    materials,nodes,actors:playerActors()
  }
}
