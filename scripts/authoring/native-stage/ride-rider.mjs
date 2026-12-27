// Wheelhouse. Albino field mouse on a grooved monowheel. Forward is -Z.
// The pivot of both actors is the axle, 320 mm above the road. Nothing
// here runs during playback: the native compiler bakes all of the poses.
const {PI,sin,cos,hypot,max,min}=Math
const turn=PI*2, white='#fffbeb', cream='#ffefd5', buff='#ead8bc'
const red='#ed1421',scarlet='#ff2728', wine='#a40c15', peach='#ffbdab'
export const riderMaterials={
 mouseFur:{surface:'fur',color:'#ffffff'},
 mouseEar:{surface:'membrane',color:'#ffffff'},
 mouseEye:{surface:'cornea',color:'#180f0f'},
 paw:{surface:'membrane',color:'#eea394'},
 nose:{surface:'membrane',color:'#ed817c'}
}
const range=(n,f)=>Array.from({length:n},(_,i)=>f(i))
const mix=(a,b,t)=>a+(b-a)*t
const unit=v=>v.map(x=>x/(hypot(...v)||1))
const sub=(a,b)=>a.map((x,i)=>x-b[i])
const cross=([a,b,c],[x,y,z])=>[b*z-c*y,c*x-a*z,a*y-b*x]
const tint=(color,k)=>'#'+color.slice(1).match(/../g).map(c=>
 min(255,max(0,Math.round(parseInt(c,16)*k))).toString(16).padStart(2,'0')).join('')
const group=(position,children,keyframes)=>({type:'group',position,children,...keyframes&&{keyframes}})
const oval=(position,scale,material,segments=10,rings=6,rotation=[0,0,0])=>
 ({type:'sphere',position,scale,radius:1,material,segments,rings,rotation})
const pipe=(path,radius,material,segments=6)=>({type:'tube',path,radius,material,segments,caps:false})
const keys=fn=>range(9,i=>({time:i/8,...fn(turn*i/8)}))
const swing=(position,children,fn)=>group(position,children,keys(t=>({rotation:fn(t)})))
const mesh=(id,material)=>({id,type:'mesh',material,vertices:[],indices:[],colors:[]})

// Stitch successive sections without duplicating the seam. Rows follow the
// growth axis, columns turn around it. The start and end rings are capped.
function shell(m,n,rows,fn){
 for(let j=0;j<rows;j++)for(let i=0;i<n;i++){
  const [p,c]=fn(i,j,turn*i/n)
  const k=m.vertices.push(p)-1,l=i===n-1?k-n+1:k+1
  m.colors.push(c)
  if(j)m.indices.push(k-n,l-n,l,l,k,k-n)
 }
 for(let i=1;i<n-1;i++){
  const j=(rows-1)*n
  m.indices.push(0,i+1,i,j,j+i,j+i+1)
 }
 return m
}

// Torus-like pneumatic tyre with a recessed hub, a machined bead and 24
// angled grooves concentrated at the shoulder of the contact patch.
function wheel(){
 const profile=[
  [-.111,.007,'#521218'],[-.111,.071,wine],[-.098,.083,'#710e15'],
  [-.086,.189,wine],[-.104,.201,scarlet],[-.115,.224,red],
  [-.115,.251,red],[-.11,.261,wine],[-.113,.273,red],
  [-.108,.296,scarlet],[-.086,.313,scarlet],[-.055,.319,red],[0,.32,red]
 ]
 const rows=[...profile,...profile.slice(0,-1).reverse().map(([x,r,c])=>[-x,r,c])]
 const side=s=>({type:'cylinder',height:.022,radius:.047,material:'#37161a',position:[s*.117,0,0],rotation:[0,0,90],segments:20})
 const tyre=shell(mesh('rubber','#ffffff'),144,rows.length,(i,j,t)=>{
  const [x,r,c]=rows[j],a=Math.abs(x)
  const cut=max(0,min(1,(r-.242)*18))*(a/.115)**.68*max(0,cos(t*24+a*10))**2
  return [[x*(1-.062*cut),(r-.019*cut)*cos(t),(r-.019*cut)*sin(t)],tint(c,1-.31*cut)]
 })
 return [tyre,side(-1),side(1)]
}

// Elliptic sections with a centreline that can shift fore and aft. The
// coat follows the same surface as the skin rather than an outer sphere.
// Row order is [Y, horizontal radius, depth radius, colour, X, Z].
function coat(id,rows,n,count,length,seed){
 const skin=mesh(id,'mouseFur'),tufts=mesh(id+'-guard-hair','mouseFur')
 const rand=()=>((seed=(Math.imul(seed,1664525)+1013904223)>>>0)/4294967296)
 const at=(j,t)=>{
  const [y,w,d,,x=0,z=0]=rows[j]
  return [x+w*cos(t),y,z-d*sin(t)]
 }
 shell(skin,n,rows.length,(i,j,t)=>[at(j,t),tint(rows[j][3],.947+.068*rand())])
 if(id==='ear')skin.indices.splice(-3*(n-2)*2)
 const area=[],normals=[]
 let total=0
 for(let i=0;i<skin.indices.length;i+=3){
  const [a,b,c]=skin.indices.slice(i,i+3).map(k=>skin.vertices[k])
  const v=cross(sub(b,a),sub(c,a))
  total+=hypot(...v)
  area.push(total)
  normals.push(unit(v))
 }
 tufts.normals=[]
 let face=0
 for(let i=0;i<count;i++){
  const t=total*(i+rand())/count
  while(face<area.length-1&&t>area[face])face++
  const [a,b,c]=skin.indices.slice(face*3,face*3+3)
  const [A,B,C]=[a,b,c].map(k=>skin.vertices[k])
  let u=rand(),v=rand()
  if(u+v>1){u=1-u;v=1-v}
  const p=A.map((x,k)=>x+(B[k]-x)*u+(C[k]-x)*v)
  const N=normals[face],w=length*(.052+.115*rand()),l=length*(.42+.87*rand())
  const comb=[.54*rand()-.27,-.7-rand()*.35,.54+rand()*.5]
  const W=unit(cross(N,comb)),T=cross(W,N)
  const color=tint(skin.colors[a],.91+.14*rand())
  const base=tufts.vertices.length
  // A triangular lock with a buried root. Custom normals keep the light
  // continuous across the hairline even in a grazing view.
  const flick=(rand()-.5)*.34
  for(const s of [-1,1,0]){
   const tip=s===0
   tufts.vertices.push(p.map((x,k)=>x+(tip?l*(T[k]+.58*N[k]+flick*W[k]):s*w*W[k]-.0007*N[k])))
   tufts.normals.push(unit(N.map((x,k)=>x+.15*s*W[k]-(tip?.17:0)*T[k])))
   tufts.colors.push(tip?tint(color,1.07):color)
  }
  tufts.indices.push(base,base+2,base+1)
 }
 return [skin,tufts]
}

function ear(s){
 // Fur on the convex back. The front lip rolls into a cupped translucent
 // inner ear. Tilt and flex independently at the base.
 const rows=[
  [-.054,.003,.003,buff],[-.05,.063,.069,cream],[-.042,.101,.113,white],
  [-.027,.129,.136,cream],[-.011,.143,.152,white],[.004,.144,.154,white],
  [.014,.141,.151,cream],[.02,.134,.145,buff],[.021,.121,.128,cream]
 ]
 const back=coat('ear',rows,26,390,.01,817+s)
 const membrane=[
  [.019,.123,.132,'#fad8c4'],[.016,.112,.12,peach],[-.002,.089,.096,'#ef9b8a'],
  [-.017,.058,.065,'#d68176'],[-.022,.021,.02,'#eea28d'],[-.023,.002,.002,'#f5b29c']
 ]
 // These rings travel inward from the rolled edge.
 const bowl=shell(mesh('concha','mouseEar'),30,membrane.length,(i,j,t)=>{
  const [y,w,d,c]=membrane[j]
  return [[w*cos(t),y,d*-sin(t)],tint(c,1+.045*sin(t*3+j*.4))]
 })
 // Leave the aperture open between skin and membrane.
 bowl.indices.splice(-3*(30-2)*2)
 const pad={...group([0,0,0],[...back,bowl]),rotation:[-90,0,0]}
 return swing([s*.251,.196,.01],[pad],t=>[-8+3*sin(t*2+s),-s*(19+4*cos(t)),s*(5+3*sin(t))])
}

function face(){
 const parts=[
  ...coat('cranium',[
   [-.246,.034,.037,buff],[-.229,.117,.127,buff],[-.196,.18,.178,cream],
   [-.154,.224,.21,cream],[-.101,.252,.24,white,0,-.016],
   [-.042,.268,.257,white,0,-.012],[.028,.265,.258,cream],
   [.091,.245,.245,cream],[.146,.209,.215,white],
   [.191,.169,.179,white],[.225,.108,.125,cream],[.246,.056,.062,white],
   [.252,.007,.008,white]
  ],30,2970,.018,499),
  ...coat('muzzle',[
   [-.19,.046,.038,cream,0,-.217],[-.156,.111,.074,white,0,-.249],
   [-.125,.133,.096,white,0,-.253],[-.095,.129,.091,cream,0,-.259],
   [-.046,.089,.063,cream,0,-.24],[.005,.031,.046,buff,0,-.197]
  ],20,320,.008,297),
  oval([0,-.111,-.352],[.04,.024,.029],'nose',16,9),
  oval([0,-.128,-.354],[.018,.014,.015],'nose'),
  pipe([[0,-.132,-.354],[0,-.146,-.34],[0,-.155,-.326]],.0026,'#ae716a'),
  ear(-1),ear(1)
 ]
 for(const s of [-1,1]){
  parts.push(
   oval([s*.021,-.111,-.375],[.008,.0045,.004],'#853d3c',9,5,[0,0,s*27]),
   oval([s*.05,-.144,-.293],[.078,.044,.042],white,14,7),
   pipe([[0,-.155,-.326],[s*.017,-.161,-.326],[s*.047,-.163,-.314]],.002,'#bf9184')
  )
  const eye=group([s*.159,.004,-.202],[
   oval([0,0,0],[.045,.05,.029],'#775e51',16,8),
   oval([0,0,-.004],[.041,.047,.037],'mouseEye',18,10),
   oval([.009,.017,-.036],[.007,.006,.003],white,8,5),
   oval([.017,.01,-.036],[.002,.002,.001],white,6,4)
  ],[{time:0,scale:[1,1,1]},{time:.6875,scale:[1,1,1]},
     {time:.75,scale:[1,.08,1]},{time:.875,scale:[1,1,1]}])
  eye.rotation=[0,-s*35,0]
  parts.push(eye)
  for(let i=0;i<8;i++){
   const angle=(i-3.5)*.024
   const shape=range(9,j=>{
    const t=j/8
    return [s*(.071+t*(.27-.0028*(i-3)**2)),-.119+angle*(.13+t)+.029*sin(3*t),
     -.324+.035*t+.127*t*t+.007*sin(i)]
   })
   parts.push(pipe(shape,.00105,i%3?'#efdebf':'#9b856e',4))
   parts.push(oval(shape[0],[.003,.002,.002],'#a1846b',5,3))
  }
 }
 return parts
}

// Procedural deformations are vertex poses on a one-second clock. Phases
// line up at the loop, including the weight release on the final key.
function deform(surface,shape){
 const {vertices}=surface
 const poses={},keys=[{time:0}]
 for(let j=1;j<=8;j++){
  const weights={}
  if(j<8){
   poses['phase'+j]=vertices.map((v,i)=>shape(i,turn*j/8))
   weights['phase'+j]=1
  }
  if(j>1)weights['phase'+(j-1)]=0
  keys.push({time:j/8,weights})
 }
 return {...surface,poses,keyframes:keys}
}

function tail(){
 // The flexible tail follows a lazy upward hook, clear of the tread.
 // The ripple changes sign behind the pelvis and grows towards the tip.
 const sides=9,rings=65
 const spine=(u,t)=>[
  .19*sin(u*2.41)*u+.072*u*sin(5*u-t),
  .435+.35*u*u-.07*sin(u*turn)+.05*u*sin(t-3*u),
  .124+.41*u-.196*u**4+.064*u*sin(4*u-t)
 ]
 function point(i,t){
  const j=Math.floor(i/sides),u=j/(rings-1),angle=turn*i/sides
  const origin=spine(u,t),tangent=unit(sub(spine(u+.001,t),origin))
  const normal=unit(cross([1,0,0],tangent)),binormal=cross(tangent,normal)
  const r=(.016-.009*u)*(j===rings-1?.28:j%2?.96:1)
  return origin.map((v,k)=>v+r*(normal[k]*cos(angle)+binormal[k]*sin(angle)))
 }
 return deform(shell(mesh('tail','mouseEar'),sides,rings,(i,j)=>[
  point(j*sides+i,0),j%2?'#f6b49f':'#e89280'
 ]),point)
}

function scarf(){
 const out=[]
 // Folded upper and lower weft wound around the nape.
 for(const fold of [-1,1]){
  const rows=[[-.035,.175,.17,wine],[-.024,.198,.189,red],
   [-.001,.208,.201,scarlet],[.019,.207,.195,red],
   [.033,.185,.173,wine],[.038,.136,.14,wine]]
  const wrap=shell(mesh(fold===1?'upper-wrap':'lower-wrap','#ffffff'),36,rows.length,(i,j,a)=>{
   const [y,w,d,c]=rows[j]
   return [[w*cos(a),fold*.022+y+.012*sin(a*2+fold*.92),-d*sin(a)],c]
  })
  out.push(wrap)
 }
 out.push(oval([-.04,.003,.202],[.078,.049,.049],scarlet,14,7,[0,0,-21]))
 const sides=12,rings=42
 function point(i,t){
  const j=Math.floor(i/sides),u=j/(rings-1),angle=turn*i/sides
  const billow=sin(t-u*4),x=.055*cos(angle)*(.82+.18*u)
  return [-.042-.113*u+.066*u*billow+x,
    .023-.214*u-.055*u*cos(t-3*u)+.022*u*sin(7*u)-x*(.24+.45*billow),
    .211+.294*u+.068*u*sin(t-5*u)+.014*sin(angle)+x*.27*billow]
 }
 const ribbon=deform(shell(mesh('ribbon','#ffffff'),sides,rings,(i,j)=>{
  const c=(j>=27&&j<=29)||(j>=34&&j<=36)?white:scarlet
  return [point(j*sides+i,0),i%6?tint(c,.98):tint(c,.79)]
 }),point)
 out.push(ribbon)
 // Individual warp ends inherit the exact flutter pose of the hem.
 const fringe=mesh('fringe','#ffffff')
 function fringePoint(i,t){
  const n=Math.floor(i/4),q=i%4,f=(n+.5)/14
  const at=point((rings-1)*sides+3,t)
  const x=(f-.5)*.11+(q%2?.0027:-.0027),end=q>1?1:0
  return [at[0]+x,
    at[1]-x*(.24+.45*sin(t-4))-.012*end,
    at[2]+x*.27*sin(t-4)-.014+end*(.015+.005*sin(n*7+t))]
 }
 for(let n=0;n<14;n++){
  const k=n*4
  for(let i=k;i<k+4;i++){
   fringe.vertices.push(fringePoint(i,0));fringe.colors.push(white)
  }
  fringe.indices.push(k,k+1,k+2,k+1,k+3,k+2)
 }
 out.push(deform(fringe,fringePoint))
 return group([0,.804,-.061],out)
}

function limb(s){
 const forearm=[
  ...coat('foreleg',[
   [-.196,.023,.023,buff,.044*s,.018],
   [-.158,.04,.039,cream,.042*s,.029],
   [-.097,.049,.044,white,.038*s,.036],
   [-.049,.058,.052,white,.022*s,.033],
   [.001,.059,.052,cream,.001*s,.013],
   [.03,.032,.031,buff,-.014*s,0]
  ],12,199,.012,27+s),
  oval([s*.044,-.222,.012],[.022,.044,.024],'paw',10,6)
 ]
 for(let i=-1;i<=2;i++){
  const d=(i-.5)*.011
  forearm.push(pipe([[s*.045,-.237,.016+d],[s*.047,-.264+.003*i*i,.012+d],
    [s*.039,-.278+.004*i*i,.005+1.16*d]],.0055,'paw',6))
 }
 return swing([s*.213,.709,-.078],forearm,t=>[11+9*sin(t+s),0,s*(3+6*sin(t+s))])
}

function thigh(s){
 const out=coat('haunch',[
  [.365,.031,.053,buff,s*.127,-.044],
  [.392,.059,.089,buff,s*.144,-.053],
  [.429,.077,.119,cream,s*.162,-.048],
  [.499,.094,.143,white,s*.17,-.018],
  [.548,.088,.132,cream,s*.169,.013],
  [.592,.063,.086,white,s*.16,.033],
  [.643,.033,.052,buff,s*.148,.02]
 ],16,390,.017,1339+s)
 out.push(oval([s*.134,.352,-.045],[.046,.024,.089],'paw',12,7))
 for(let i=-2;i<=2;i++){
  const x=s*.133+i*.014
  out.push(pipe([[x,.355,-.097],[x,.333,-.135+.002*i*i],[x,.32,-.158+.004*i*i]],.0075,'paw'))
 }
 return group([0,0,0],out)
}

function rider(){
 const body=coat('torso',[
  [.349,.052,.078,buff,0,.045],[.362,.128,.121,buff,0,.045],
  [.391,.194,.162,cream,0,.048],[.459,.23,.205,white,0,.043],
  [.54,.246,.224,white,0,.029],[.622,.238,.213,cream,0,.009],
  [.711,.216,.202,white,0,-.027],[.769,.189,.177,buff,0,-.043],
  [.803,.134,.131,buff,0,-.063],[.844,.071,.089,buff,0,-.079]
 ],28,2560,.021,36)
 const head=swing([0,1.034,-.104],face(),t=>[-4+2.1*cos(2*t),4.7*sin(t),-2.1*cos(t+.4)])
 const gear=[
  // A short leather cradle and the pressed-metal hub cheeks sit below the haunches.
  oval([0,.345,0],[.162,.022,.145],'#452728',14,6),
  ...body,head,scarf(),tail()
 ]
 for(const s of [-1,1]){
  gear.push(pipe([[s*.129,0,0],[s*.131,.263,0],[s*.115,.338,0],[s*.086,.349,0]],.012,'#492828'),
   limb(s),thigh(s))
 }
 const pose=group([0,0,0],gear,keys(t=>({rotation:[.7*cos(t*2),1.3*sin(t),2.1*sin(t)]})))
 return [{...pose,pivot:[0,.345,0],loopSeconds:1,fps:16}]
}

export function riderActors(){
 return [
  {id:'rider',position:[0,.32,0],nodes:rider()},
  {id:'wheel',position:[0,.32,0],nodes:[{...group([0,0,0],wheel(),[{time:0}]),loopSeconds:1,fps:2}]}
 ]
}
