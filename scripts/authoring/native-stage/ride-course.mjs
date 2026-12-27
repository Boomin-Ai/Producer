// Wheelhouse — a maintenance run over a tidal pumping station. The input
// table is also the contact mesh. Do not maintain a second collision path.
import {readFileSync} from 'node:fs'
import {riderActors,riderMaterials} from './ride-rider.mjs'

export function rideRows(){
 const path=new URL('./ride-course.inc',import.meta.url)
 return readFileSync(path,'utf8').split(/\r?\n/).map(s=>s.replace(/\/\/.*/,'').trim()).filter(Boolean).map(line=>{
   const row=/^RIDE\(([^)]+)\)$/.exec(line)?.[1].split(',').map(Number)
   if(!row||row.length!==6||!row.every(Number.isFinite))throw Error('Bad wheelhouse section '+line)
   return row
 })
}
const rad=Math.PI/180
const {sin,cos,tan}=Math
const mix=(a,b,t)=>a+(b-a)*t
const range=(n,fn)=>Array.from({length:n},(_,i)=>fn(i))
const both=fn=>[-1,1].forEach(fn)
const finish=(color,surface='plain',roughness=.57,metallic=.12,emission=0)=>({color,surface,roughness,metallic,emission})
const materials={
  ...riderMaterials,
  deck:finish('#12847b','concrete',.52,.045),floor:finish('#16847a','concrete',.52,.045),
  iron:finish('#28201d','metal',.41,.36),steel:finish('#594235','metal',.41,.36),
  rust:finish('#994a27','metal',.41,.36),copper:finish('#b27343','metal',.41,.36),
  bolt:finish('#a89170','metal',.41,.36),rim:finish('#806246','metal',.41,.36),
  smoke:finish('#45352c','concrete'),tower:finish('#74553e','concrete'),
  clay:finish('#7a4932','brick'),soot:finish('#3b281d','brick'),
  stone:finish('#ac8054','concrete'),damp:finish('#493b2e','asphalt',.32,.17),
  shadow:finish('#100e10'),oxide:finish('#42625a','metal',.41,.36),
  sun:finish('#dc9d40'),safety:finish('#c55527'),paper:finish('#e6cd98'),
  pad:finish('#dec597','concrete',.79,.015),padBlue:finish('#273f65','concrete',.79,.015),
  dull:finish('#26222a'),brass:finish('#bf904d','metal',.41,.36),
  white:finish('#ffe1a6','plain',.45,.1,1.38),ember:finish('#ffa148','plain',.45,.1,1.38),
  bulb:{...finish('#ffbb76','lamp',.45,.1,1.78),engraving:[10,0]},
  warm:{...finish('#ffe2b5','lamp',.45,.1,1.42),engraving:[10,0]},
  deep:finish('#281e16','water',.51,.04),foam:finish('#7d6340','water',.25,.15)
}

export function rideCourse(){
 const rows=rideRows(),nodes=[]
 const push=o=>{nodes.push(o);return o}
 const box=(x,y,z,w,h,d,material,rotation=[0,0,0])=>push({type:'box',size:[w,h,d],position:[x,y,z],material,rotation})
 const cyl=(x,y,z,r,h,material,segments=12,rotation=[0,0,0])=>push({type:'cylinder',position:[x,y,z],radius:r,height:h,material,segments,rotation})
 const tube=(path,radius,material,segments=6)=>push({type:'tube',path,radius,material,segments,caps:false})
 const quad=(a,b,c,d,material)=>push({type:'mesh',vertices:[a,b,c,d],indices:[0,1,2,0,2,3],material})
 const ring=(x,y,z,r,width,m,n=28)=>tube(range(n+1,i=>[x+r*sin(i*2*Math.PI/n),y+r*cos(i*2*Math.PI/n),z]),width,m)
 const axle=[90,0,0]
 function surface(a,b,u,t,h=0){
   // Split from the near left to the far right vertex, just like the wheel.
   const x=mix(a[0],b[0],t)+u*mix(a[3],b[3],t)
   const ka=tan(rad*a[4]),kb=tan(rad*b[4])
   const dx=x-mix(a[0]-a[3],b[0]+b[3],t)
   const y=mix(a[1]-a[3]*ka,b[1]+b[3]*kb,t)+dx*(dx<0?kb:ka)
   return [x,y+h,mix(a[2],b[2],t)]
 }
 // Rounded rubberized pads. The top loop follows the same two contact
 // triangles as the riding surface. Recessing the bevel keeps the wheel on
 // the bearing face and avoids a separate collision for every individual tile.
 function tread(a,b,n,m,start,end){
   const vertices=[],indices=[],colors=[]
   const width=.83,step=width*2/n
   const depth=(end-start)/m
   for(let j=0;j<m;j++)for(let i=0;i<n;i++){
     const blue=(j%6===3||j%6===4)
     const dye=blue?'#2b4166':'#e6cd9e'
     const k=vertices.length,du=-width+step*(i+.5),dt=start+depth*(j+.5)
     for(const [h,f,col] of [[-.11,.988,'#1c2020'],[-.025,.977,blue?'#28324c':'#b89870'],[.004,.864,dye]]){
       for(let r=0;r<4;r++)for(let arc=0;arc<=2;arc++){
         const ang=(r*90+arc*45)*rad
         const x=(r<2?1:-1)*.78+.22*sin(ang)
         const z=(r===0||r===3?1:-1)*.78+.22*cos(ang)
         vertices.push(surface(a,b,du+x*f*step*.5,dt+z*f*depth*.5,h))
         colors.push(col)
       }
     }
     for(let q=0;q<24;q++){
       const c=k+q,d=q%12===11?c-11:c+1
       indices.push(c,d,c+12,d,d+12,c+12)
     }
     for(let q=1;q<11;q++)indices.push(k+24,k+24+q,k+24+q+1)
   }
   push({type:'mesh',vertices,indices,colors,material:'pad'})
 }
 function road(a,b,i){
   const p=(u,t,h=0)=>surface(a,b,u,t,h)
   const len=a[2]-b[2],ramp=Boolean(b[5]&1)
   const line=(u,v,t=0,q=1,h=.014,m='paper')=>quad(p(u,t,h),p(v,t,h),p(v,q,h),p(u,q,h),m)
   const pads=i===1||ramp
   if(pads){
     const start=i===1 ? .147:0,end=i===1 ? .871:1
     line(-1,1,0,1,-.116,'shadow')
     if(start)line(-1,1,0,start,0,'floor')
     if(end<1)line(-1,1,end,1,0,'deck')
     both(s=>line(s*.83,s,start,end,0,'deck'))
     tread(a,b,7,i===1?12:6,start,end)
   }else line(-1,1,0,1,0,i%2?'deck':'floor')
   // Perimeter channels frame the bearing plate without covering the road.
   both(s=>{
     const lane=s>0 ? .932 : -.994
     line(lane,lane+.062,0,1,.012,'oxide')
     quad(p(s,0),p(s,1),p(s,1,-.56),p(s,0,-.56),'steel')
     tube([p(s,0,-.119),p(s,1,-.119)],.071,'rim',5)
     tube([p(s,0,-.51),p(s,1,-.51)],.061,'iron',5)
     for(let j=0,n=Math.ceil(len/2.7);j<n;j++){
       const t=(j+.5)/n
       const [x,y,z]=p(s*.966,t)
       cyl(x,y+.02,z,.058,.04,'bolt',6)
       line(lane,lane+.062,t-.17/len,t-.108/len,.026,'steel')
       if(j%2===0)line(s*.885,s*.915,t-.13/len,t+.13/len,.016,ramp?'ember':'paper')
     }
   })
   if(!pads){
     // The bearing surface has recessed expansion joints and wear bars.
     line(-1,1,0,.037/len,.009,'iron')
     line(-1,1,.039/len,.058/len,.01,'rim')
     for(let j=0,n=Math.ceil(len/2.65);j<n;j++){
       const start=(j+.176)/n,end=(j+.47)/n
       for(let k=0;k<2;k++)line(-.012,.012,mix(start,end,k*.5),mix(start,end,(k+1)*.5),.018,'paper')
     }
   }
   if(ramp){
     // Serif-free enamel arrows mark the last two meters of a takeoff.
     both(s=>{for(let k=0;k<4;k++){
       const t=.56+.105*k
       quad(p(s*.836,t,.02),p(s*.88,t+.027,.02),p(s*.923,t,.02),p(s*.88,t+.082,.02),'sun')
     }})
   }
   if(a[5]&4)pipe(a,b)
 }
 function sill([x,y,z,w,angle]){
   box(x,y-.3,z,2*w+.05,.53,.192,'iron',[0,0,angle])
   box(x,y-.38,z+.105,2*w,.082,.048,'brass',[0,0,angle])
   both(s=>{
     const x0=x+s*(w-.21),h=y+(x0-x)*tan(angle*rad)
     cyl(x0,h+.21,z,.107,.51,'iron',9)
     cyl(x0,h+.43,z,.118,.182,'ember',9)
     cyl(x0,h+.549,z,.138,.052,'rim',9)
   })
 }
 function gate([x,y,z,w,,flags],number){
   const finish=flags&8
   if(z===0)return
   // The checkpoint is a split pair of air-pressure towers. No overhead
   // bar in the chase camera path, even on the landing after a jump.
   both(s=>{
     const dx=x+s*(w+.44)
     cyl(dx,y+1.4,z,.166,4.55,'iron')
     cyl(dx,y+.54,z,.302,2.65,'oxide')
     for(const h of [0,1.73,2.4,3.43])cyl(dx,y+h,z,.328,.093,'copper')
     cyl(dx,y+3,z,.235,.88,'white')
     cyl(dx,y+3.73,z,.247,.178,'brass')
     const fx=dx+s*.688
     box(fx,y+2.34,z,1.25,.792,.14,'iron')
     box(fx,y+2.34,z+.09,1.12,.682,.08,'rust')
     for(let i=0;i<number;i++)box(fx+.188*(i-(number-1)/2),y+2.34,z+.14,.099,.406,.026,'white',[0,0,-14])
   })
   const count=finish?18:22
   for(let j=0;j<(finish?3:1);j++)for(let k=0;k<count;k++){
     box(x+2*w*((k+.5)/count-.5),y+.009,z-.4*j,2*w/count,.015,finish ? .399:.127,(k+j)%2?'paper':'iron')
   }
 }
 function pipe(a,b){
   const [x,y,z]=a,cy=y+1.48,r=5.52
   const q=(u,h)=>[x+r*sin(u),cy+r*cos(u),h]
   for(let i=0;i<24;i++){
     const u=i*Math.PI/12,v=u+Math.PI/12
     quad(q(u,z),q(u,b[2]),q(v,b[2]),q(v,z),i%4?'iron':'steel')
     if(i%3===0)tube([q(u,z),q(u,b[2])],.115,'rust')
   }
   for(let j=0;j<3;j++){
     const zz=mix(z,b[2],j/3)
     ring(x,cy,zz,5.47,.216,'steel')
     ring(x,cy,zz+.2,5.38,.051,j===0?'brass':'rim')
     both(s=>{
       const xx=x+s*4.992
       box(xx,y+2.94,zz,.37,.53,.82,'iron')
       box(xx-s*.2,y+2.94,zz,.047,.286,.62,j===0?'bulb':'white')
     })
   }
   if(!(b[5]&4))ring(x,cy,b[2],r,.34,'rust')
 }
 let marker=0
 rows.forEach((a,i)=>{
   const b=rows[i+1]
   if(a[5]&10)gate(a,marker++)
   if(a[5]&1){sill(a);sill(b);return}
   if(!b)return
   road(a,b,i)
   if(i%2===0){
     const [x,y,z,w]=a
     box(x,y-1.03,z,w*1.97,.42,.55,'steel')
     cyl(x,(y-18)*.5,z,.89,17+y,'oxide',10)
     cyl(x,y-1.5,z,1.143,.26,'sun',10)
     both(s=>tube([[x,y-5,z],[x+s*(w-.18),y-1.1,z]],.19,'rust'))
   }
 })
 // Cast-iron barrel vault. Profiles run from one springline to the other.
 // Use a rolled I section on the main ribs and a doubled rim at each outlet.
 function band(x,y,z,r,depth,thickness,m,n=26,start=-90,end=90){
   const vertices=[],indices=[]
   for(let i=0;i<=n;i++){
     const t=mix(start,end,i/n)*rad
     for(const [radius,h] of [[r,-depth/2],[r,depth/2],[r+thickness,depth/2],[r+thickness,-depth/2]])
       vertices.push([x+radius*sin(t),y+radius*cos(t),z+h])
     if(i)for(let j=0;j<4;j++){
       const a=(i-1)*4+j,b=(i-1)*4+(j+1)%4
       indices.push(a,a+4,b,b,a+4,b+4)
     }
   }
   push({type:'mesh',vertices,indices,material:m})
 }
 const beam=(a,b,r,m)=>tube([a,b],r,m,5)
 function fixture(x,y,z,suspended,pool){
   if(suspended)beam([x,y+.23,z],[x,18.4,z],.027,'iron')
   const hat=cyl(x,y+.14,z,.42,.28,'steel',10)
   hat.topRadius=.172
   cyl(x,y+.32,z,.137,.14,'iron',8)
   cyl(x,y-.04,z,.306,.093,pool,10)
   cyl(x,y-.176,z,.17,.198,'white',8)
 }
 // Put a work light above the takeoff side of each gap. The receiving lip
 // remains a warm silhouette against the darker channel beneath it.
 for(const [x,y,z,,,flags] of rows)if(flags&1)fixture(x-2.8,y+7.36,z+2.1,true,'warm')
 // A longitudinal opening in the roof acts as a daylight monitor. The
 // brighter central route alternates with moving bands of shadow under ribs.
 for(const [lo,hi] of [[-90,4],[39,90]]){
   const n=Math.ceil((hi-lo)/6)
   for(let i=0;i<n;i++){
     const u=rad*mix(lo,hi,i/n),v=rad*mix(lo,hi,(i+1)/n)
     const point=(a,z)=>[4+19.3*sin(a),-.3+19.3*cos(a),z]
     quad(point(u,21),point(u,-206),point(v,-206),point(v,21),i%3?'soot':'smoke')
   }
 }
 for(let i=0;i<=7;i++){
   const t=(4+5*i)*rad
   const x=4+19.15*sin(t),y=-.3+19.15*cos(t)
   box(x,y,-92,.18,.33,226,'steel',[0,0,-(4+5*i)])
 }
 for(let i=0;i<=14;i++){
   const z=16-15.5*i
   band(4,-.3,z,17.3,.98,1.97,'tower')
   band(4,-.3,z,17.024,1.19,.31,'stone')
   band(4,-.3,z+.027,16.94,.827,.12,'steel')
   if(i!==14)band(4,-.3,z-7.75,18.78,.31,.545,'steel')
   both(s=>{
     const x=4+18.02*s
     box(x,-4.8,z,2,9.23,1.08,'smoke')
     box(x,-.31,z,2.64,.66,1.68,'stone')
     // Threaded sockets on the longitudinal services.
     for(let j=0;j<2;j++)cyl(4+s*(14.7-j*1.61),5.1+j*1.96,z,.767-j*.34,.34,'rim',10,axle)
   })
 }
 // Low arched culverts separated by stepped buttresses down each wall.
 both(s=>{
   const x=4+s*15.92
   box(x+2.21*s,-4.18,-91,1.32,15.6,226,'clay')
   for(let j=0;j<2;j++){
     const y=5.1+j*1.96
     cyl(4+s*(14.7-j*1.61),y,-91,.68-.326*j,226,j?'iron':'rust',14,axle)
   }
   for(let j=0;j<14;j++){
     const z=8.25-15.5*j
     const base=nodes.length
     // Build jambs and voussoirs in local XY, then turn toward the water.
     box(0,-4.83,-.75,10.9,8,.55,'shadow')
     cyl(0,-1.473,-.85,5.43,1.7,'shadow',18,axle)
     band(0,-1.47,0,5.39,.75,.661,'stone',16)
     band(0,-1.47,.15,6.02,.488,.279,'steel',16)
     both(p=>{
       box(p*5.711,-5.78,0,.66,8.62,.752,'stone')
       box(p*5.711,-1.59,0,1.034,.52,.98,'rim')
       box(p*7.21,-2.3,-.24,1.52,13,.91,'tower')
     })
     for(let k=-3;k<=3;k++)box(k*1.33,-2.07,-.02,.13,9.22,.16,'steel')
     push({type:'group',position:[x,0,z],rotation:[0,-90*s,0],children:nodes.splice(base)})
   }
   // Cantilevered inspection galleries. Closest railing remains outside the
   // playable surface, even beside the widest point of the banked turn.
   const left=s<0
   const cx=4+s*12.9
   for(let j=0;j<12;j++){
     const z=8-16*j,h=left?2.26:3.82
     box(cx,h,z,3.25,.343,16,'damp')
     box(cx-1.6*s,h-.21,z,.23,.61,16,'steel')
     for(const y of [h+.729,h+1.38])box(cx-1.53*s,y,z,.073,.074,16,'rim')
     for(let k=0;k<8;k++)box(cx-1.53*s,h+.749,z+7-2*k,.059,1.31,.067,'iron')
     for(const q of [-4,4]){
       beam([cx+2*s,h-4.34,z+q],[cx-1.48*s,h-.21,z+q],.167,'steel')
       beam([cx+1.33*s,h-.25,z+q],[cx-1.48*s,h-.25,z+q],.139,'iron')
     }
     box(cx-.15*s,h+2,z,.104,3.8,.083,'iron')
     box(cx-.66*s,h+3.83,z,1.083,.122,.12,'steel')
     fixture(cx-1.13*s,h+3.48,z,false,'bulb')
     // Lit windows immediately below the edge of the service walk.
     box(cx-1.74*s,h-.33,z,.06,.133,2.18,'white')
   }
 })
 // Open transverse pressure arches flank the transitions. The inner profiles
 // surround a clear 16 m span, with no bar in the orbit camera's view.
 for(const [x,z] of [[0,-26.5],[8,-58],[8,-101.8],[0,-135],[0,-172]]){
   band(x,-.33,z,8.35,1.84,1.87,'tower')
   band(x,-.33,z+1,8.26,.29,.633,'stone')
   band(x,-.33,z+.92,9.94,.46,.5,'steel')
   both(s=>{
     box(x+9.21*s,-4.1,z,1.88,8.34,1.92,'tower')
     box(x+9.21*s,.029,z,2.51,.74,2.42,'stone')
     fixture(x+s*7.93,1.75,z+1.08,false,'bulb')
   })
 }
 // Ribbed floodgates fill the foreground beside the narrow riding deck.
 // The steel bands follow a horizontal drum, with a bolted bearing on its end.
 function drum(x,z,r,size){
   const y=.17-r*.34
   cyl(x,y,z,r,size,'steel',32,axle)
   for(let i=0;i<24;i++){
     const t=i*15*rad
     box(x+r*sin(t),y+r*cos(t),z,.42*r/2,.129,size-.07,i%3?'iron':'rim',[0,0,-i*15])
   }
   for(const h of [-.48,-.32,0,.33,.48]){
     const zz=z+h*size
     cyl(x,y,zz,r+.11,.223,'copper',32,axle)
     cyl(x,y,zz+.16,r+.12,.053,'iron',32,axle)
   }
   const front=z+size/2
   cyl(x,y,front+.02,r*.799,.28,'iron',28,axle)
   cyl(x,y,front+.18,r*.51,.353,'rust',22,axle)
   cyl(x,y,front+.433,r*.203,.601,'brass',14,axle)
   for(let k=0;k<12;k++)cyl(x+r*.64*sin(k*Math.PI/6),y+r*.64*cos(k*Math.PI/6),front+.22,.154,.201,'rim',6,axle)
 }
 drum(9.49,-6.4,4.16,14)
 drum(10.86,-116.8,3.77,9.49)
 drum(-3.48,-62.7,5.19,16)
 // Ventilation rotors sit in deep layered housings. Only the blades use
 // animated clips. Their guards and radial castings remain shadow casters.
 function fan(x,y,z,r){
   const base=nodes.length
   cyl(0,0,-.57,4.71,1.11,'shadow',36,axle)
   band(0,0,.13,3.92,.7,.716,'steel',36,-180,180)
   band(0,0,.58,4.39,.21,.14,'copper',36,-180,180)
   const blades=range(9,i=>({type:'extrude',profile:[[.53,-.19],[3.63,-.67],[3.91,-.27],[3.435,.569],[.61,.074]],depth:.127,material:'rim',rotation:[0,0,40*i]}))
   push({type:'group',position:[0,0,.183],fps:12,loopSeconds:2,children:blades,keyframes:[{time:2,rotation:[0,0,360]}]})
   cyl(0,0,.364,.909,.521,'iron',14,axle)
   cyl(0,0,.702,.486,.16,'brass',12,axle)
   for(let i=0;i<6;i++)box(0,0,.81,.051,8.43,.083,'steel',[0,0,30*i])
   for(const rr of [1.89,3.51])ring(0,0,.811,rr,.052,'iron')
   push({type:'group',position:[x,y,z],scale:r/4.71,children:nodes.splice(base)})
 }
 fan(12.09,5.12,-21.68,6.92)
 fan(-6,4.52,-76.19,6.87)
 fan(14.97,5.29,-151.21,6.31)
 fan(0,4.13,-192.1,13.85)
 // Suspended pipes across the vast headspace. A smaller gallery and lamps
 // are staggered to retain different depth planes in a vertical frame.
 for(let i=0;i<8;i++){
   const z=-7.91-i*24,h=9.321+1.19*sin(i*2.064)
   cyl(4,h,z,.832,32,'rust',16,[0,0,90])
   for(let j=0;j<8;j++)cyl(-10+j*4,h,z,.96,.205,'steel',14,[0,0,90])
   both(s=>{
     const cx=4+s*6.76
     beam([cx,h,z],[cx,17.2,z],.083,'iron')
     fixture(cx,h-1.19,z,false,'warm')
   })
 }
 // Rippling sump below the wheel, with dark brickwork and a distant grille
 // at each end to avoid any view of the outside sky through the raceway.
 box(4,-3.81,-91,39,.19,225,'deep')
 for(const z of [-200.6,19.5]){
   box(4,4.3,z,41,34,1.3,'soot')
   for(let j=0;j<14;j++)box(-15.5+3*j,2,z+(z<0?1:-1),.27,25,1.6,'steel')
 }
 const camera=rows.filter(r=>r[2]<=0&&r[2]>=-162).map(([x,y,z])=>({
   time:-z*20/162,eye:[x,y+2.52,z+4.82],target:[x,y+1.05,z-2],fov:57
 }))
 return {format:'producer.world/1',id:'wheelhouse',title:'Wheelhouse',duration:20,seed:1948,camera,
   light:{direction:[.332,.836,.41],color:[2.22,1.66,1.14],ambient:[.51,.418,.351],haze:.0037},
   nodes,materials,actors:riderActors()}
}
