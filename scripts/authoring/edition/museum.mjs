// The Gallery. All the reliefs, the atrium, even the distant view through the
// north lights are indexed geometry. Local drawings use +Z towards the viewer.
import {Tile} from '../native-stage/landscape.mjs'
const {sin,cos,PI,min,max,abs,hypot,exp}=Math
const tau=2*PI, floor=-2.24, top=3.65
const mul=(c,s)=>c.map(x=>x*s)
const mix=(a,b,t)=>a.map((x,i)=>x+(b[i]-x)*t)
const unit=a=>mul(a,1/(hypot(...a)||1))
const sub=(a,b)=>a.map((x,i)=>x-b[i])
const cross=([a,b,c],[d,e,f])=>[b*f-c*e,c*d-a*f,a*e-b*d]
const bell=x=>exp(-x*x)
const dust=(x,y)=>{const a=sin(x*37.7+y*53.03)*8221;return a-Math.floor(a)-.5}
const cream=[247,231,207], plaster=[228,213,194], brass=[244,179,96], walnut=[134,80,46]
const iron=[38,34,32], ink=[12,26,46], bone=[254,239,204], red=[254,65,21], blue=[23,80,198]
const glow=[255,252,236]
// Interpolate the baked wash in linear light in the native renderer.
function patch(tile,w,h,sample){
  const first=tile.points.length
  for(let j=0;j<=h;j++)for(let i=0;i<=w;i++){
    const k=first+(w+1)*j+i
    tile.point(...sample(i/w,j/h,i,j))
    if(i*j)tile.indices.push(k-w-2,k-w-1,k,k-w-2,k,k-1)
  }
}
function band(tile,a,b,r,c,count=10){
  const d=unit(sub(b,a)),e=unit(cross(d,abs(d[1])>.9?[0,0,1]:[0,1,0])),f=cross(d,e)
  patch(tile,count,1,(u,v)=>{
    const n=e.map((x,i)=>x*cos(tau*u)+f[i]*sin(tau*u))
    return [(v?b:a).map((x,i)=>x+n[i]*r),c,n]
  })
}
function circle(tile,x,y,z,rx,ry,c,segments=48,angle=0){
  const point=(u,v)=>tile.point([x+u*cos(angle)-v*sin(angle),y+u*sin(angle)+v*cos(angle),z],c,[0,0,1])
  const center=point(0,0)
  for(let i=0;i<segments;i++)point(rx*cos(tau*i/segments),ry*sin(tau*i/segments))
  for(let i=0;i<segments;i++)tile.indices.push(center,center+1+i,center+1+(i+1)%segments)
}
function arch(tile,x,y,z,r,width,depth,base,c){
  for(const side of [-1,1])
    tile.box([x+side*(r+width*.5),(base+y)*.5,z],[width,y-base,depth],c)
  const arc=(u,r,v)=>[x+r*cos(PI*u),y+r*sin(PI*u),z+depth*v*.5]
  for(const s of [-1,1]){
    const r0=r+width*(s+1)*.5
    patch(tile,56,1,(u,v)=>[arc(u,r0,s*(v*2-1)),mul(c,s>0?.84:.68),[s*cos(PI*u),s*sin(PI*u),0]])
    patch(tile,56,1,(u,v)=>[arc(u,r+width*(s>0?1-v:v),s),c,[0,0,s]])
  }
  if(width<.11)return
  for(let j=0;j<23;j++){
    const grain=dust(j,81)*.117+.942
    patch(tile,6,4,(u,v,i,k)=>{
      const edge=i===0||i===6||k===0||k===4
      const p=arc((j+.009+.982*u)/23,r+width*(1-v),1)
      p[2]+=edge?.003:.013
      return [p,mul(c,grain+.026*dust(i,j+k)-(edge?.104:0)),[0,0,1]]
    })
  }
  for(const s of [-1,1])for(let j=0;j<5;j++){
    const center=x+s*(r+width*.5),h=(y-base)/5
    tile.box([center,base+h*(j+.5),z+depth*.5],[width-.006,h-.007,.019],
      mul(c,.959+.091*dust(j,s)))
  }
}
function stoneDeck(tile,trim,wide,tall){
  // Honed limestone in a running course. The slanting bands follow the
  // rhythm of the roof and disappear in the shadow below the balcony.
  tile.box([0,floor-.055,3.78],[11.65,.098,13.34],[126,112,95])
  const X=1.45,Z=1.325
  const boxShadow=(a,b,w,d,k)=>exp(-k*hypot(max(0,abs(a)-w),max(0,abs(b)-d)))
  for(let j=0;j<10;j++)for(let i=0;i<8;i++){
    const tone=.99+.063*dust(i,j)
    // The illuminated centre matches the exact two sizes of the drum.
    // Its two inserts exchange places below the grout bed in portrait.
    const centre=i>=1&&i<=6&&j>=5&&j<=8
    for(const insert of centre?[wide,tall]:[tile]){
      const mobile=insert===tall
      const M=centre?23:17,N=centre?20:15
      patch(insert,M,N,(u,v,m,n)=>{
      const x=-5.8+X*i+.003+u*(X-.006),z=10.4-Z*j-.003-v*(Z-.006)
      const edge=min(5.8-abs(x),z+2.85,10.4-z)
      const day=bell((z-4.5)/4.2)*bell((x+.3)/3.26)
      const light=.58+day*(.41+.37*max(0,sin((z+x*.38)*6.63)))+.28*bell((z-1.2)/1.5)
      const stain=1+.032*dust(x,z)+.014*sin(33*x+sin(z*4)+z*3)
      const cx=mobile?.73:1.74,r=mobile?.615:.994
      const contact=exp(-max(0,hypot(x-cx,z-1.18)-r)*9)
      const penumbra=bell((x-cx-.19)/(1.27*r))*bell((z-1)/(1.18*r))
      const label=mobile?.15*boxShadow(x+.85,z-.18,.5,.1,2)
        :.72*boxShadow(x+1.92,z+.628,1.71,.11,6)
      const bench=.52*boxShadow(x+4.53,z-3.45,.2,1.69,3.25)
        +.37*boxShadow(x+4.53,abs(z-3.45)-1.42,.304,.16,12)
      const urn=.58*boxShadow(x-4.863,z-.69,.61,.61,9)+.21*boxShadow(x-4.94,z-.75,.68,.76,2.5)
      const stair=.39*boxShadow(x,z-9.81,6,.66,3)
        +.39*boxShadow(x+3.276,z-9.223,2.053,.19,8)
      const ao=(1-.62*exp(-edge*3))*(1-.52*contact-.33*penumbra)*(1-label)*(1-bench)*(1-urn)*(1-stair)
      const shade=light*ao*tone*stain*(m*n===0||m===M||n===N?.94:1)
      return [[x,floor-(mobile?.125:0),z],mul([201,190,176],shade),[0,1,0]]
      })
    }
  }
  for(const x of [-5.4,-5.36,5.36,5.4])trim.box([x,floor,3.775],[.015,.009,13.22],brass)
}
function wall(tile,trim,wood,start,end,spots,niche){
  const length=end-start,mid=(start+end)/2
  patch(tile,138,60,(u,v,i,j)=>{
    const x=start+u*length,y=floor+v*(top-floor)
    let wash=.61+.15*v+.26*bell((y-2.73)/.36)
    for(const [at,height,r] of spots){
      const d=2.9-y
      wash+=.84*bell((x-at)/(r*(.54+.27*d)))*bell((y-height)/1.92)
    }
    let occlude=1-.52*exp(-min(x-start,end-x,y-floor,top-y)*3.6)
    if(niche){
      const [cx,cy,r]=niche
      const a=hypot(x-cx,max(0,y-cy))
      occlude*=1-.32*exp(-abs(a-r)*4.5)
      if(a<r)wash*=.94-.22*bell((x-cx-.36)/.83)*bell((y+.92)/1.29)
    }
    const pore=1+.027*dust(i,j)+.013*sin(31*y+.34*sin(x*5))
    return [[x,y,0],mul(plaster,wash*occlude*pore),[0,0,1]]
  })
  const beam=(t,y,h,z,d,c)=>t.box([mid,y,z],[length,h,d],c)
  beam(wood,-2.146,.182,.026,.052,mul(iron,.6))
  beam(trim,-2.063,.019,.049,.03,brass)
  beam(wood,3.34,.6,.055,.11,iron)
  beam(wood,3.19,.126,.102,.097,walnut)
  beam(trim,3.10,.032,.116,.079,glow)
  for(let i=1;i<9;i++)beam(wood,3.26+i*.043,.029,.105,.054,mul(walnut,.9+.09*sin(i)))
}
function fins(wood,x,w,n,z=.145){
  wood.box([x,.5,z*.5],[w,5.49,z],mul(walnut,.43))
  for(let k=0;k<n;k++){
    const t=x+w*((k+.5)/n-.5)
    wood.box([t,.5,z],[w/n*.68,5.5,.123],mul(walnut,1+.235*dust(k,0)))
  }
}
function front(tile,trim,wood){
  wall(tile,trim,wood,-5.8,5.8,[[-2.8,1.37,1.3],[2.16,.86,1.8]],[2.29,.46,2])
  fins(wood,-2.53,5.26,50,.24)
  fins(wood,5.18,1.2,12)
  // Deep proscenium cut through a second layer of plaster, with a thin
  // light-catching edge and a bronze reveal.
  const x=2.29,y=.46,r=2.13
  arch(tile,x,y,.26,r,.29,.5,-2.24,cream)
  arch(trim,x,y,.45,r-.02,.026,.05,-2.24,brass)
  arch(trim,x,y,.035,r-.091,.03,.032,-2.24,glow)
  arch(tile,x,y,.082,r-.12,.047,.094,-2.24,mul(plaster,.81))
  for(const a of [-5.3,.068,4.55]){
    tile.box([a,.53,.205],[.19,5.54,.41],plaster)
    trim.box([a-.05,.53,.415],[.018,5.52,.019],brass)
  }
  // The two monitor assemblies project through this stone-backed opening.
  tile.box([-2.48,.08,.39],[4.93,4.59,.21],mul(iron,.72))
  patch(tile,62,36,(u,v,i,j)=>{
    const x=-2.48+4.84*(u-.5),y=.08+4.49*(v-.5)
    const wash=.65+.134*bell((x+2.5)/1.48)*bell((y-2.13)/.26)
    const occlusion=1-.235*exp(-min(u,1-u,v,1-v)*37)
    return [[x,y,.532],mul(plaster,occlusion*wash*(1+.035*dust(i,j))),[0,0,1]]
  })
  for(const a of [-4.89,-.07])trim.box([a,.08,.55],[.023,4.48,.03],brass)
}
function roof(wood,trim,lights){
  // Shallow segmental vault with bent laminated timber ribs. Each light
  // bay is recessed above the shadow line of its own frame.
  const R=7.45,A=.529
  const p=(u,z,r)=>[r*sin((2*u-1)*A),r*cos((2*u-1)*A)-3.37,z]
  for(let k=0;k<15;k++){
    const z=-2.85+k*13.25/14
    if(k<14)patch(lights,26,6,(u,v)=>{
      const shade=.99-.2*exp(-min(v,1-v)*10)-.34*exp(-min(u,1-u)*18)
      return [p(u,z+v*13.25/14,R+.05),mul([243,248,255],shade),[-.39,.79,.47]]
    })
    for(const s of [-1,1]){
      patch(wood,28,1,(u,v)=>[p(u,z+.054*s,R+.06-.24*v),walnut,[0,0,s]])
      patch(trim,28,1,(u,v)=>[p(u,z+.055*s,R-.131-.023*v),brass,[0,0,s]])
    }
    patch(wood,28,1,(u,v)=>{
      const a=(u*2-1)*A
      return [p(u,z+.054-.108*v,R-.18),mul(walnut,1.47),[-sin(a),-cos(a),0]]
    })
  }
  for(const side of [-1,1]){
    const run=(t,x,y,w,h,c)=>t.box([x*side,y,3.775],[w,h,13.25],c)
    run(wood,4.61,3.43,2.39,.28,iron)
    run(wood,3.62,3.16,.34,.52,walnut)
    run(trim,3.62,2.902,.31,.021,brass)
    run(lights,3.84,3.125,.12,.04,glow)
    for(let i=0;i<16;i++)run(wood,3.99+i*.112,3.24,.084,.14,mul(walnut,1+.25*dust(i,side)))
    run(trim,4.28,3.06,.077,.14,iron)
    for(let i=0;i<10;i++){
      const x=side*4.28,z=-2+i*1.265
      band(trim,[x,3.09,z],[x,2.831,z],.027,iron)
      band(trim,[x,2.96,z],[x,2.69,z],.092,iron,18)
      band(trim,[x,2.72,z],[x,2.687,z],.093,brass,18)
      for(let k=0;k<18;k++){
        const rim=a=>[x+.086*cos(a),2.69,z+.086*sin(a)]
        lights.tri([x,2.69,z],rim(k*tau/18),rim((k+1)*tau/18),glow,[-.46,.77,.59])
      }
    }
  }
}
// Coloured relief landscape shared by the long west wall and the view
// beyond the stair. Each ridge has a rolled top edge and its own depth.
function horizon(t,w,h,cy,z,day){
  const a=day?[117,184,248]:[255,122,63],b=day?[255,241,201]:[252,203,128]
  const bright=day?[.41,.76,-.5]:[0,0,1]
  patch(t,44,19,(u,v)=>{
    const flare=bell((u-.673)*5)*bell((v-.64)*3)
    return [[w*(u-.5),cy+(v-.5)*h,z],mix(mix(b,a,v),bone,.42*flare),bright]
  })
  const sun=day?glow:[255,232,169]
  circle(t,.173*w,cy+.157*h,z+.008,.189*h,.189*h,sun,66)
  if(day)for(const item of t.points.slice(-67))item.n=bright
  for(let j=0;j<6;j++){
    const line=(u)=>{
      let y=.61-j*.096+.09*cos(7*u+1.1*j)+.061*sin(15*u+j*2.4)
      for(let n=0;n<5;n++)y+=.024*sin((38<<n)*u-j*5-n*4.1)/(1+n)
      return max(.035,y)
    }
    const c=mix(day?[157,179,203]:[187,61,29],day?[36,78,99]:[12,33,67],j/5)
    patch(t,179,3,(u,v,i,k)=>{
      const y=line(u)
      const level=[0,.74,max(0,1-.005/y),1][k]
      const color=mul(k===3?mix(c,b,.17):c,.78+.23*v+.033*dust(i,k+j))
      return [[w*(u-.5),cy-h*.5+h*y*level,z+.015+j*.014],color,bright]
    })
  }
  for(let i=0;i<9;i++){
    const x=(-.31+i*.024)*w,y=cy+h*(.269+.04*sin(i*.8)+.01*i),d=z+.092
    const size=h*(.009+.006*sin(i*4.41))
    for(const s of [-1,1])t.tri([x,y,d],[x+s*size*.66,y+size*.57,d],[x+s*size*1.64,y+size*.76,d],ink,bright)
  }
}
function frame(wood,trim,tile,x,y,w,h){
  wood.box([x,y,.035],[w+.178,h+.178,.07],mul(ink,.37))
  wood.box([x,y,.103],[w+.143,h+.143,.075],mul(walnut,.71))
  trim.box([x,y,.144],[w+.114,h+.114,.018],brass)
  tile.box([x,y,.15],[w+.071,h+.071,.03],cream)
  const a=x+w/2-.17,b=y-h/2-.24
  tile.box([a,b,.035],[.42,.201,.07],cream)
  for(let i=0;i<5;i++)wood.box([a-.15+(i%2?.099:.123),b+.057-i*.026,.072],
    [i%2?.198:.246,i?.006:.015,.004],i?mul(iron,1.9):ink)
}
function west(tile,trim,wood,art){
  wall(tile,trim,wood,-6.625,6.625,[[-3,.92,1.32],[0,1.44,1.6],[3,.92,1.32]])
  for(const s of [-1,1])fins(wood,5.65*s,1.25,13)
  frame(wood,trim,tile,0,.36,8.22,3.12)
  horizon(art,8.22,3.12,.36,.176,false)
  const x=.325
  for(const s of [-1,1]){
    tile.box([x+s*1.42,-1.974,1.27],[.32,.532,.608],plaster)
    trim.box([x+s*1.42,-2.198,1.27],[.34,.052,.622],brass)
  }
  wood.box([x,-1.739,1.27],[3.85,.131,.752],mul(walnut,.55))
  for(let k=0;k<10;k++)
    wood.box([x,-1.628,1.27+.079*(k-4.5)],[4.03,.104,.071],mul(walnut,1.1+.245*dust(k,0)))
}
// Three studies in positive and negative space. Raised shapes overlap
// slightly, the cut-outs expose the colour underneath.
function print(t,x,y,i){
  const w=1.97,h=2.92
  const rect=(cx,cy,b,a,z,c)=>{
    const p=(m,n)=>[x+cx+b*m*.5,y+cy+a*n*.5,z]
    t.quad(p(-1,-1),p(1,-1),p(1,1),p(-1,1),c)
  }
  const dot=(a,b,r,c,z)=>circle(t,x+a,y+b,z,r,r,c)
  const bg=[bone,blue,[241,158,48]][i]
  rect(0,0,w,h,.171,bg)
  dot(.289,.83,.33,[red,bone,ink][i],.183)
  if(i===0){
    for(let n=0;n<6;n++){
      const r=.69-n*.077
      arch(t,x-.135,y+.12,.207,r,.044,.019,y-1.13,ink)
    }
    rect(-.135,-1.06,.488,.42,.229,blue)
    dot(-.135,-.84,.244,blue,.232)
  }else if(i===1){
    for(let k=0;k<3;k++){
      const a=-.51+.51*k,b=-.78+.351*k
      dot(a,b,.251,k===1?ink:red,.188)
      rect(a,(b-1.25)/2,.502,1.25+b,.19,k===1?ink:red)
      for(let n=0;n<5;n++)
        rect(a-.183+n*.091,(b-1.25)/2,.018,1.25+b,.205,bone)
    }
    for(let k=0;k<3;k++)rect(-.49,.89-k*.132,.45,.044,.222,bone)
  }else{
    dot(0,-.28,.823,red,.19)
    dot(0,-.28,.574,bone,.201)
    dot(.136,-.28,.438,ink,.213)
    for(let k=0;k<9;k++)rect(-.21+.034*k,-.95-.051*k,1.188-.065*k,.029,.22,blue)
    rect(-.546,.54,.127,1.31,.221,bone)
    rect(-.355,.54,.054,1.31,.221,bone)
  }
}
function east(tile,trim,wood,art,lacquer){
  wall(tile,trim,wood,-6.625,6.625,[[-3.38,.81,1.8],[.23,1.14,1.2],[2.61,1.14,1.2],[4.99,1.14,1.2]],[-3.085,.72,1.38])
  fins(wood,-5.9,.92,9)
  fins(wood,-1.36,.57,6)
  for(let k=0;k<3;k++){
    const x=.17+2.378*k
    frame(wood,trim,tile,x,.34,1.97,2.92)
    print(art,x,.34,k)
  }
  // Glossy cinnabar, turned on an off-axis, fluted profile.
  const x=-3.085
  arch(tile,x,.72,.137,1.44,.193,.275,-2.24,cream)
  arch(trim,x,.72,.201,1.402,.016,.028,-2.24,brass)
  tile.box([x,-1.786,.937],[1.217,.904,1.219],cream)
  trim.box([x,-2.162,.937],[1.226,.04,1.221],brass)
  trim.box([x,-1.318,.937],[.737,.036,.737],iron)
  const shape=(u,v)=>{
    const a=u*tau
    const r=.17+.55*sin(v*PI)**.66*(.7+.32*sin(v*PI*3.5-.78))
    const width=r*(1+.197*cos(5*a-9.45*v))
    return [x+width*cos(a)+.127*sin(tau*v),-1.302+2.91*v,.937+width*sin(a)]
  }
  patch(lacquer,151,76,(s,v)=>{
    const u=1-s
    const p=shape(u,v),du=sub(shape(u+.001,v),shape(u-.001,v))
    const dv=sub(shape(u,min(1,v+.001)),shape(u,max(0,v-.001)))
    const twist=5*tau*u-9.45*v
    let color=mix([111,8,11],[255,83,24],.5+.5*cos(twist))
    color=mix(color,[255,189,95],(.5+.5*cos(twist+.32))**18*.73)
    color=mul(color,(.79+.21*v+.047*sin(78*v+twist))*(1-.54*exp(-v*14)))
    return [p,color,unit(cross(dv,du))]
  })
  for(let k=0;k<151;k++){
    const a=shape(k/151,1),b=shape((k+1)/151,1)
    lacquer.tri([x,a[1],.937],b,a,red)
  }
}
function planter(t,trim,wood){
  const cx=-1.29,cz=.793
  wood.box([cx,-2.173,cz],[3.78,.133,.716],iron)
  trim.box([cx,-2.116,cz],[3.876,.036,.789],brass)
  t.box([cx,-1.997,cz],[3.916,.213,.804],mul(plaster,.78))
  wood.box([cx,-1.882,cz],[3.802,.036,.76],mul(iron,.51))
  for(const s of [-1,1])trim.box([cx,-1.871,cz+.396*s],[3.91,.046,.04],brass)
  // Fold each blade about its midrib. Long and short clumps follow the
  // raking soffit, with cooler colours in the shade against the glazing.
  for(let i=0;i<25;i++){
    const x=-3.016+i*.145,z=cz+.42*dust(i,0)
    const limit=min(1.65,.441+.41*(x+3.03))
    for(let k=0;k<7;k++){
      const a=k*2.4+i*4.85,r=.22+.23*dust(i,k)
      const height=limit*(.598+.22*sin(2*k)+.327*dust(k+2,i))
      const col=mix([23,60,49],[127,155,86],.5+dust(i+4,k+81))
      const w=.036+height*.058+.037*dust(k,i+9)
      function point(u,v){
        const span=.013+w*sin(.993*PI*v)**.71
        const reach=r*(v+.55*v*v)-.029*abs(u)*sin(v*PI)
        return [x+cos(a)*reach+u*span*sin(a),-1.874+height*(1.8*v-.85*v*v)
          -.077*v*v*sin(2*k),z+sin(a)*reach-u*span*cos(a)]
      }
      patch(t,4,7,(u,v)=>{
        const side=u*2-1,grad=.37+v*.74+.2*(u===.5)+.046*dust(i+v,k+u)
        const n=unit(cross(sub(point(side+.001,v),point(side-.001,v)),
          sub(point(side,min(v+.001,1)),point(side,max(v-.001,0)))))
        return [point(side,v),mul(col,grad),n]
      })
    }
  }
}
function north(tile,trim,wood,glass){
  horizon(glass,12.6,5.34,1.63,-.54,true)
  wood.box([0,-1.51,.023],[11.64,1.5,.144],mul(walnut,.71))
  for(let k=0;k<=10;k++){
    const x=(k-5)*1.153
    wood.box([x,1.739,-.018],[.081,5.01,.184],ink)
    trim.box([x+.028,1.739,.086],[.019,5.01,.022],brass)
  }
  for(const y of [-.726,1.13,2.82,3.76])wood.box([0,y,.011],[11.62,.082,.193],ink)
  for(const x of [-5.79,5.79])wood.box([x,1.56,-.284],[.148,5.91,.683],ink)
  // Cantilevered travertine steps and a low gallery landing. A pair of
  // folded steel stringers carries the treads clear of the window wall.
  const count=18,d=.337,h=.169,start=-5.46,y=i=>floor+(i+1)*h,at=i=>start+(i+.5)*d
  const end=start+d*count,landing=y(count-1)
  for(const z of [.374,1.189]){
    band(wood,[at(0),floor-.13,z],[at(count-1),landing-.17,z],.107,iron)
    band(trim,[at(0),y(0)+.817,z],[end,landing+.817,z],.034,brass)
    band(trim,[end,landing+.817,z],[5.8,landing+.817,z],.034,brass)
  }
  for(let i=0;i<count;i++){
    const x=at(i),v=y(i),post=.817-h*.5*i/(count-.5)
    tile.box([x,v-.067,.784],[d+.008,.134,1.24],mul(plaster,1+.063*dust(i,0)))
    trim.box([x,v-.021,1.407],[d,.023,.009],brass)
    for(const z of [.374,1.189])wood.box([x,v+post*.5,z],[.027,post,.027],ink)
  }
  const cx=(end+5.8)*.5
  tile.box([cx,landing-.173,.784],[5.8-end,.341,1.24],cream)
  trim.box([cx,landing-.038,1.411],[5.8-end,.03,.022],brass)
  for(let k=0;k<26;k++)wood.box([end+(5.8-end)*k/26,landing+.408,1.19],[.022,.817,.022],ink)
  wood.box([3.24,-.884,.112],[5.134,2.736,.17],mul(walnut,.4))
  for(let k=0;k<47;k++)wood.box([.705+.108*k,-.884,.193],[.07,2.736,.105],mul(walnut,.88+.268*dust(k,9)))
  for(const x of [1.224,5.33]){
    tile.box([x,-.89,1.176],[.243,2.71,.357],plaster)
    trim.box([x,-2.164,1.176],[.255,.115,.368],mul(iron,1.57))
    trim.box([x,-2.102,1.176],[.258,.017,.373],brass)
    trim.box([x,.429,1.176],[.258,.065,.373],brass)
  }
  for(let i=0;i<46;i++)wood.box([-5.631+.132*i,-1.51,.106],[.094,1.468,.063],
    mul(walnut,.56+.087*dust(i,77)))
  trim.box([-2.556,-.768,.116],[6.357,.046,.11],brass)
  wood.box([3.26,-.987,.247],[2.793,2.631,.076],iron)
  trim.box([3.26,.316,.276],[2.882,.045,.126],brass)
  for(const s of [-1,1]){
    const x=3.26+.627*s
    wood.box([x,-.99,.303],[1.241,2.49,.14],mul(ink,1.19))
    trim.box([x-.452*s,-1.064,.447],[.041,.793,.039],brass)
    for(const y of [-1.38,-.746])trim.box([x-.452*s,y,.414],[.043,.043,.08],brass)
    for(const j of [-1,1])trim.box([x-.529*j,-.99,.379],[.013,2.33,.012],mul(brass,.66))
    for(const y of [-2.146,.164])trim.box([x,y,.379],[1.06,.012,.012],mul(brass,.66))
  }
  planter(tile,trim,wood)
}
function mobile(t,metal){
  // Three brass balances, stacked over the low end of the stairs.
  const leaf=(x,y,rx,ry,a,c,z)=>{
    const p=(u,v)=>{
      const root=Math.PI*(v-.5),r=cos(root)
      const dx=rx*r*cos(tau*u),dy=ry*sin(root)*(1-.372*dx/rx)+.088*dx*dx
      return [x+dx*cos(a)-dy*sin(a),y+dy*cos(a)+dx*sin(a),z+.036*r*sin(tau*u)+dx*.158+.21*dx*dx]
    }
    patch(t,29,14,(s,v)=>{
      const u=1-s
      const du=sub(p(u+.001,.001+v*.998),p(u-.001,.001+v*.998))
      const dv=sub(p(u,v+.001),p(u,v-.001))
      return [p(u,v),mul(c,.79+.36*v-.073*cos(PI*14*v)),unit(cross(dv,du))]
    })
  }
  const z=1.384
  const balances=[
    [-2.12,3.93,2.765,-4.423,-.445],
    [-1.15,2.765,2.146,-2.675,.19],
    [-3.267,2.765,1.242,-4.227,-2.452]]
  for(const [x,ceiling,y,l,r] of balances){
    band(metal,[x,ceiling,z],[x,y,z],.012,iron)
    band(metal,[l,y,z],[r,y,z],.024,brass)
  }
  const petals=[
    [-4.423,2.765,2.041,.717,.347,.443,ink],
    [-.445,2.765,2.392,.514,.207,-.34,red],
    [-2.675,2.146,1.724,.422,.287,-.25,brass],
    [.19,2.146,1.763,.414,.231,.421,ink],
    [-4.227,1.242,.452,.898,.445,-.733,red],
    [-2.452,1.242,.811,.673,.32,.47,blue]]
  for(const [x,y,b,w,h,a,c] of petals){
    band(metal,[x,y,z],[x,b,z],.013,iron)
    leaf(x,b,w,h,a,c,z)
  }
}
export function room(){
  const objects=[]
  function material(name,roughness=.61,metallic=.018){
    const tile=new Tile('gallery-'+name,[0,0,0],4)
    objects.push({tile,roughness,metallic})
    return tile
  }
  const deck=material('limestone',.36,.036),walls=material('plaster'),walnut=material('slats',.43,.023)
  const trim=material('bronze',.29,.57),lights=material('roof-lights',.45,0)
  const art=material('reliefs',.46,0),silk=material('cinnabar',.19,.15),sky=material('horizon',.79,0)
  const wide=material('west-inlay',.36,.036),tall=material('centre-inlay',.36,.036)
  objects.at(-2).portrait=[0,-.125,0,wide.scale]
  objects.at(-1).portrait=[0,.125,0,tall.scale]
  stoneDeck(deck,trim,wide,tall)
  roof(walnut,trim,lights)
  // The end walls close the full height of the vault. An inset lintel
  // separates the timberwork and the spring of the arch.
  function place(x,z,s,c,draw){
    const start=objects.map(({tile})=>tile.points.length)
    draw()
    const rotate=([a,b,d])=>[c*a+s*d,b,c*d-s*a]
    for(const [k,{tile}] of objects.entries()){
      for(let i=start[k];i<tile.points.length;i++){
        const v=tile.points[i]
        v.p=rotate(v.p)
        v.p[0]+=x
        v.p[2]+=z
        v.n=rotate(v.n)
        // Plaster facing away from the key picks up indirect sky light.
        if((tile===walls||tile===art||tile===walnut)&&v.n[1]===0&&
           v.n[2]*.59-v.n[0]*.46<0.01)v.n=unit([v.n[0],.65,v.n[2]])
      }
    }
  }
  place(0,-2.85,0,1,()=>{
    front(walls,trim,walnut)
    walls.box([0,3.848,-.058],[11.61,1.015,.116],plaster)
  })
  place(-5.8,3.775,1,0,()=>west(walls,trim,walnut,art))
  place(5.8,3.775,-1,0,()=>east(walls,trim,walnut,art,silk))
  place(0,10.4,0,-1,()=>{
    north(walls,trim,walnut,sky)
    mobile(silk,trim)
  })
  return objects
}
