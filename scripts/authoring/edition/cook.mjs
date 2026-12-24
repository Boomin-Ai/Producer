// The limonaia. Each wall is authored in its own right-handed frame with
// local Z pointing into the kitchen. One world unit is a metre.
import {Tile} from '../native-stage/landscape.mjs'

const {PI,sin,cos,exp,hypot,abs,min,max}=Math
const tau=2*PI
const add=(a,b)=>a.map((v,i)=>v+b[i]), mul=(a,k)=>a.map(v=>v*k)
const mix=(a,b,t)=>a.map((v,i)=>v+t*(b[i]-v))
const unit=a=>mul(a,1/(hypot(...a)||1))
const sub=(a,b)=>add(a,mul(b,-1))
const cross=([a,b,c],[x,y,z])=>[b*z-c*y,c*x-a*z,a*y-b*x]
const gauss=x=>exp(-x*x)
const up=[0,1,0],front=[0,0,1],right=[1,0,0]
const cream=[246,233,212],milk=[255,252,227], plaster=[239,221,190],wood=[139,78,43]
const brass=[255,184,92],copper=[255,130,64],green=[42,90,83],ink=[19,28,30],clay=[179,60,33]
const cobalt=[24,70,124],ochre=[227,141,37]
const sun=unit([-.46,.77,.59])

export function room(){
  const out=[]
  function make(id,roughness=.58,metallic=0){
    const tile=new Tile('kitchen-'+id,[0,0,0],4)
    out.push({tile,roughness,metallic})
    return tile
  }
  const shell=make('limewash',.81),stone=make('limestone',.47)
  const metal=make('brasswork',.24,.65),mill=make('joinery',.45,.035)
  const glaze=make('faience',.25,.08),herbs=make('orangery',.78)
  const sky=make('valley',.87),enamel=make('majolica',.27,.06)
  const contacts=[],lights=[]
  let seed=11435
  const random=()=>((seed=Math.imul(seed,1664525)+1013904223>>>0)/4294967296)
  let origin=[0,0,0],basis=front
  const frame=(p,n)=>{origin=p;basis=n}
  const rotate=([x,y,z])=>[basis[2]*x+basis[0]*z,y,basis[2]*z-basis[0]*x]
  const world=p=>add(origin,rotate(p))
  const point=(t,p,c,n)=>t.point(world(p),c,rotate(n))
  function face(t,pts,c,n){
    const v=t.points.length
    if(!n)n=unit(cross(sub(pts[1],pts[0]),sub(pts[2],pts[0])))
    pts.forEach((p,i)=>point(t,p,typeof c==='function'?c(p,i):c,n))
    for(let i=2;i<pts.length;i++)t.indices.push(v,v+i-1,v+i)
  }
  function box(t,x,y,z,w,h,d,c){
    const p=i=>[x+(i&1?w:-w)/2,y+(i&2?h:-h)/2,z+(i&4?d:-d)/2]
    for(const f of [[0,2,3,1],[4,5,7,6],[0,4,6,2],[1,3,7,5],[2,6,7,3],[0,1,5,4]])
      face(t,f.map(p),c)
  }
  function panel(t,x,y,z,w,h,c,n=front){
    face(t,[[x-w/2,y-h/2,z],[x+w/2,y-h/2,z],[x+w/2,y+h/2,z],[x-w/2,y+h/2,z]],c,n)
  }
  function patch(t,nx,ny,at,paint,n){
    for(let j=0;j<=ny;j++)for(let i=0;i<=nx;i++){
      const p=at(i/nx,j/ny),k=point(t,p,paint(p),typeof n==='function'?n(p):n)
      if(i&&j)t.indices.push(k-nx-2,k-nx-1,k,k-nx-2,k,k-1)
    }
  }
  function contact(p,rx,rz=rx){contacts.push([...world(p),rx,rz,basis[0]!==0])}
  function wall(x,w){
    patch(shell,Math.ceil(w*6),32,(u,v)=>[x+w*(u-.5),-2.24+5.89*v,0],
      ([a,b])=>mul(plaster,(.96+.023*sin(a*12+b*2)*sin(7*b-a))*
        (1-.28*gauss((b-3.1)/.31)-.46*gauss((b+1)/.46))),front)
  }
  function niche(x,y,w,h,z){
    patch(mill,16,36,(u,v)=>[x+w*(u-.5),y+h*(v-.5),z],([a,b])=>{
      const stain=.92+.052*sin(a*24+cos(b))+.04*sin(74*a+b)
      const ambient=1-.41*gauss((a-x)/(.44*w))**.2*(gauss((b+.27)/.21)+gauss((b-.67)/.21)+gauss((b-1.61)/.2))
      const falloff=1-.5*gauss((abs(a-x)-w*.48)/.28)-.27*gauss((b-2.74)/.38)
      return mul(wood,ambient*stain*falloff)
    },front)
  }
  // A turned profile can be placed on any axis, including the two sides
  // of a hanging pan. Profile stops carry the baked bounce and contact shade.
  function turn(t,at,profile,color,steps=16,axis=up){
    const u=unit(cross(axis,abs(axis[2])>.85?up:front)),v=cross(u,axis)
    for(let j=0;j<profile.length;j++){
      const [y,r,shade=1]=profile[j],a=profile[max(j-1,0)],b=profile[min(j+1,profile.length-1)]
      const [dr,dy]=unit(add(unit([r-a[1],y-a[0]]),unit([b[1]-r,b[0]-y])))
      const row=t.points.length
      for(let i=0;i<steps;i++){
        const angle=i*tau/steps,normal=add(mul(u,sin(angle)),mul(v,cos(angle)))
        const p=add(at,add(mul(normal,r),mul(axis,y)))
        const n=add(mul(normal,dy),mul(axis,-dr))
        const c=typeof color==='function'?color(angle,j):color
        point(t,p,mul(c,shade),n)
        if(j){
          const k=row+i,l=row+(i+1)%steps
          t.indices.push(k-steps,l-steps,k,k,l-steps,l)
        }
      }
    }
  }
  function rod(t,a,b,r,c,n=8){
    const dir=sub(b,a)
    turn(t,a,[[0,r],[hypot(...dir),r]],c,n,unit(dir))
  }
  function orb(t,p,r,c,h=r,n=12){
    turn(t,p,Array.from({length:9},(_,i)=>[-h*cos(i*PI/8),r*sin(i*PI/8)]),c,n)
  }
  function tube(t,path,r,c,n=14){
    for(let i=0;i<n;i++)rod(t,path(i/n),path((i+1)/n),r,c,6)
  }
  // Corner cabochons are inset into an octagonal stone pavement. Draw
  // light entering the casements and the island's penumbra per vertex.
  function pavement(){
    const tile=.64,x0=-9*tile,z0=3.775-10.5*tile
    function light([x,,z]){
      const edge=min(5-abs(x),z+1.83,9.4-z)
      const shadow=hypot(max(0,abs(x)-3.51),max(0,abs(z-1.45)-.72))
      // Intersect a ray to the west windows with muntins and arched heads.
      const u=abs((z+.33*(x+5.8)-3.775+12.495)%3.57-1.785),v=-2.24+.64*(x+5.8)
      const aperture=min(1.396-hypot(u,max(0,v-1.366)),v+.811,5.07-abs(z+.33*(x+5.8)-3.775))
      const frame=gauss((u-.698)/.076)+gauss(u/.11)+gauss((v-1.366)/.084)
      const sun=min(1,max(0,aperture*6+.15))*(1-frame*.44)
      const grain=.023*sin(17*x+z+sin(z*4)+.45*cos(32*x-z*11))+.015*random()
      return (.638+grain+.477*sun)*(1-.47*gauss(max(0,edge)/.44))*(1-.72*gauss(shadow/.37))
    }
    box(stone,0,-2.28,3.775,11.68,.065,13.4,[118,97,72])
    for(let i=0;i<18;i++)for(let j=0;j<21;j++){
      const x=x0+i*tile,z=z0+j*tile
      const base=mul(cream,.92+random()*.08)
      patch(stone,7,7,(a,b)=>{
        const k=.316-max(0,abs(b-.5)-.339)*.627
        return [x+.32+(2*a-1)*k,-2.24,z+.004+b*.632]
      },p=>mul(base,light(p)),up)
      face(stone,[[x-.1,-2.24,z],[x,-2.24,z+.1],[x+.1,-2.24,z],[x,-2.24,z-.1]],p=>mul(green,light(p)*.72),up)
    }
    for(const s of [-1,1])for(const [x,w,c] of [[4.28,.08,green],[4.36,.025,wood],[4.47,.14,green]]){
      box(stone,s*x,-2.24,3.775,w,.012,x*2.32,p=>mul(c,light(p)))
      box(stone,0,-2.24,3.775+s*x*1.16,x*2+w,.012,w,p=>mul(c,light(p)))
    }
  }
  function canopy(){
    box(shell,0,3.72,3.775,11.8,.14,13.55,plaster)
    for(let j=0;j<=6;j++){
      const z=-2.83+j*2.2
      for(const [y,w,c] of [[3.56,.28,wood],[3.44,.207,[114,69,38]],[3.372,.126,wood],[3.348,.025,brass]])
        box(shell,0,y,z,11.58,w===.025?.012:.071,w,c)
      if(!j)continue
      for(let i=-2;i<=2;i++){
        const x=i*2.26
        const shade=mul(cream,.94+.05*random())
        for(const side of [-1,1]){
          const p=[x+side*1.1,3.638,z-1.1],a=[x+side*1.1,3.638,z-1.1-side*1.08]
          const b=[x+side*1.1,3.638,z-1.1+side*1.08],d=[x-side*1.1,3.638,z-1.1+side*1.08]
          const o=[x,3.638,z-1.1]
          for(const edge of [[a,b],[b,d]])face(shell,[o,...edge],(_,i)=>mul(shade,i?.69:1),[0,-1,0])
        }
        for(const dx of [-.968,.968])box(shell,x+dx,3.595,z-1.1,.045,.072,1.84,cream)
        for(const dz of [-.895,.895])box(shell,x,3.595,z-1.1+dz,1.925,.072,.045,cream)
      }
    }
    for(let i=0;i<6;i++)box(shell,(i-2.5)*2.26,3.538,3.775,.143,.204,13.32,wood)
  }
  function pendant(x,z,y,r){
    const p=[x,y,z]
    const ceiling=z>4?3.294:3.55
    turn(metal,[x,ceiling,z],[[0,0],[0,.085],[.03,.125],[.09,.125],[.09,0]],brass)
    rod(metal,[x,ceiling+.03,z],[x,y+.8*r,z],.017,ink)
    turn(metal,p,[[r*.8,.13*r],[r*.85,r*.16],[r*1.12,r*.105],[r*1.24,r*.105],[r*1.26,0]],brass)
    turn(glaze,p,[[.02*r,r],[.16*r,.97*r],[.45*r,.83*r],[.74*r,.52*r],[.87*r,.24*r],[.87*r,0]],
      a=>mul(green,1+.14*cos(a*24)),48)
    turn(metal,p,[[-.047*r,.98*r],[0,1.015*r],[.075*r,1.012*r],[.094*r,.97*r]],brass,40)
    lights.push(world(p))
    turn(glaze,p,[[-.03*r,0],[-.03*r,.97*r]],milk,32)
    orb(glaze,p,.26*r,milk,.32*r,20)
  }
  function crown(w){
    for(const [y,h,d,c] of [[3.08,.09,.08,plaster],[3.141,.035,.106,wood],[3.206,.104,.145,cream],
      [3.295,.08,.204,cream],[3.355,.053,.244,wood],[3.507,.252,.27,plaster],[-2.128,.22,.083,wood]])
      box(shell,0,y,d/2,w,h,d,c)
  }
  // Pilasters and built-up archivolts line actual openings. Each jamb
  // returns the full depth of the plaster wall.
  function arch(x,r,y,base,depth=.32){
    const arc=(i,radius,z)=>[x+radius*cos(i*PI/28),y+radius*sin(i*PI/28),z]
    const bands=[[0,-depth,0,.015,plaster],[0,.015,.045,.077,cream],[.045,.077,.138,.077,milk],
      [.138,.077,.16,.109,plaster],[.16,.109,.195,.109,cream],[.195,.109,.2,0,plaster]]
    for(let i=0;i<28;i++){
      const a=arc(i,r,0),b=arc(i+1,r,0)
      face(shell,[a,[a[0],3.65,0],[b[0],3.65,0],b],p=>mul(plaster,p[1]>3?.74:.96),front)
      for(const [a,h,b,k,c] of bands)
        face(shell,[arc(i,r+a,h),arc(i,r+b,k),arc(i+1,r+b,k),arc(i+1,r+a,h)],mul(c,i%7===0?.935:1))
    }
    for(const s of [-1,1]){
      box(shell,x+s*(r+.083),(base+y)/2,-depth/2+.04,.166,y-base,depth+.08,cream)
      box(shell,x+s*(r+.17),(base+y)/2,.05,.05,y-base,.11,plaster)
      box(shell,x+s*(r+.095),y-.043,.072,.29,.086,.139,milk)
    }
    box(stone,x,base-.055,-.035,2*r+.46,.11,.535,cream)
    panel(shell,x,(base-2.24)/2,0,r*2,base+2.24,plaster)
  }
  function casement(x,r,y,base){
    const h=y-base
    for(let i=0;i<=4;i++){
      const dx=r*(i/2-1),w=i===2?.071:.044
      box(mill,x+dx,base+h/2,-.206,w,h,.079,ink)
      box(metal,x+dx+w*.5,base+h/2,-.163,.01,h,.02,brass)
    }
    for(let i=0;i<=4;i++)
      box(mill,x,base+i*h/4,-.19,r*2,i===4?.083:.041,.088,ink)
    const arc=(a,r)=>[x+r*cos(a),y+r*sin(a),-.191]
    for(const radius of [r,.48*r])tube(mill,t=>arc(t*PI,radius),.033,ink,24)
    for(let i=1;i<8;i++)rod(mill,arc(i*PI/8,.108),arc(i*PI/8,r),.017,ink)
    turn(metal,[x,y,-.236],[[0,.128],[.115,.128],[.129,.11],[.143,0]],brass,20,front)
    box(mill,x,base-.012,-.206,2*r,.086,.086,ink)
  }
  function garden(){
    // A stepped skyline wraps around both ends of the loggia so the
    // view is still closed when seen obliquely through a fanlight.
    const day=unit([.64,.76,-.4])
    const wash=([,y])=>mix([255,254,227],[91,191,255],min(1,max(0,(y-.25)/4)))
    box(sky,0,1,-7.73,22,18,.5,wash)
    for(const s of [-1,1])box(sky,s*9,1,-3.35,.2,18,8,wash)
    face(sky,[[-10,7,-8],[10,7,-8],[10,7,.3],[-10,7,.3]],[150,205,255],day)
    face(sky,[[-10,-2,-8],[10,-2,-8],[10,-2,.3],[-10,-2,.3]],[138,177,92],day)
    for(const p of sky.points)p.n=rotate(day)
    for(let j=0;j<4;j++){
      const z=-7+j*1.57
      const c=[[152,196,205],[135,172,151],[142,162,89],[162,186,90]][j]
      const hill=x=>[x,.83-.56*j+.29*sin(x*.79+j*5)+.095*cos(x*2)+random()*.09,z]
      let a=hill(-9)
      for(let i=1;i<=60;i++){
        const b=hill(i*.3-9)
        face(sky,[[a[0],-2.1,z],[b[0],-2.1,z],b,a],(_,k)=>mul(c,k<2?.61:1),day)
        a=b
      }
    }
    for(let i=0;i<21;i++){
      const x=-8+i*.8+random()*.5,z=-2-random()*3,y=-.58+random()*.63,w=.43+random()*.49
      box(sky,x,y-.77,z,w,1.54,.53,mix(plaster,milk,random()))
      for(const a of [-1,1])face(sky,[[x,y+.31,z-.35],[x+a*w*.56,y,z-.35],[x+a*w*.56,y,z+.35],[x,y+.31,z+.35]],clay,up)
      face(sky,[[x-w*.5,y,z+.266],[x+w*.5,y,z+.266],[x,y+.31,z+.266]],cream,day)
      for(const a of [-1,1])panel(sky,x+a*w*.241,y-.26,z+.271,.115,.23,green)
    }
    for(let i=0;i<37;i++){
      const x=-8+random()*16,z=-.65-random()*1.3,h=1.33+random()*1.52
      turn(sky,[x,-1.44,z],[[0,.073],[h*.26,.188],[h*.66,.132],[h*.97,.046],[h,0]],
        a=>mul([75,126,66],1+.27*sin(a)),9)
    }
  }
  function door(x,y,z,w,h,c,style='drawer'){
    const rect=(s,d)=>[[-1,-1],[1,-1],[1,1],[-1,1]].map(([a,b])=>[x+a*(w*.5-s),y+b*(h*.5-s),z+d])
    let rim=rect(0,0)
    for(const [s,d,val] of [[.017,.021,1.19],[.081,.021,1],[.11,-.004,.76]]){
      const inside=rect(s,d)
      for(let i=0;i<4;i++){
        const j=(i+1)%4
        face(mill,[rim[i],rim[j],inside[j],inside[i]],mul(c,val))
      }
      rim=inside
    }
    patch(mill,style==='oak'?15:4,style==='oak'?14:4,(a,b)=>[x+(a-.5)*(w-.22),y+(b-.5)*(h-.22),z-.004],
      ([a,b])=>{
        const grain=sin(a*59+sin(4*b+a))*.083+sin(113*a+cos(4*b-a))*.053
        const weight=1-.33*gauss((abs(a-x)-w/2+.11)/.067)-.29*gauss((b-y-h/2+.11)/.07)
        return mul(c,weight*(1+(style==='oak'?grain:grain*.18)))
      },front)
    if(style==='oak'){
      const u=x+Math.sign(4.56-abs(x))*Math.sign(x)*.296,k=h>2?y-.893:y+.599
      for(const s of [-1,1])rod(metal,[u,k+s*.155,z],[u,k+s*.155,z+.083],.022,brass)
      rod(metal,[u,k-.191,z+.078],[u,k+.191,z+.078],.031,brass)
      return
    }
    if(style==='panel')return
    const k=h>.49?y+h*.32:y
    for(const s of [-1,1])rod(metal,[x+s*.12,k,z],[x+s*.12,k,z+.085],.021,brass)
    rod(metal,[x-.147,k,z+.076],[x+.147,k,z+.076],.022,brass)
  }
  function counter(x,w,count,c=green){
    box(mill,x,-2.168,.378,w,.144,.756,ink)
    box(mill,x,-1.61,.437,w,.986,.874,mul(c,.57))
    const step=w/count
    for(let i=0;i<count;i++){
      const u=x-w/2+step*(i+.5)
      door(u,-1.767,.889,step-.021,.652,c)
      door(u,-1.278,.889,step-.021,.28,c)
    }
    box(metal,x,-1.115,.452,w,.028,.922,brass)
    box(stone,x,-1.067,.486,w,.082,.972,cream)
    box(stone,x,-1.02,.484,w+.018,.021,.988,cream)
    patch(stone,Math.round(w*11),11,(a,b)=>[x+(a-.5)*(w+.018),-1.006,.978-.988*b],
      ([a,,b])=>mul(milk,(.97+.025*sin(44*a+17*b+sin(a*18)))*(1-.22*gauss(b/.257))),up)
  }
  function pot(x,y,z,r,c){
    contact([x,y,z],r)
    turn(glaze,[x,y,z],[[0,.55*r,.47],[.07*r,.61*r,.71],[.76*r,.89*r],[.83*r,.98*r],
      [r,r],[r,.861*r],[.86*r,.825*r,.47],[.86*r,0,.15]],c,16)
    for(let i=0;i<42;i++){
      const a=i*2.4,len=r*(.58+random()),q=.5+random()*.53
      const radial=[sin(a),0,cos(a)],crosswise=mul([cos(a),0,-sin(a)],r*.24)
      const origin=[x,y+r*.86,z],base=add(origin,mul(radial,r*random()*.65))
      const mid=add(add(base,mul(up,len*.76)),mul(radial,q*len*.45))
      const tip=add(add(base,mul(up,len*(1.65-q))),mul(radial,q*len))
      const c=mix([32,87,38],[162,201,75],random())
      for(const s of [-1,1])face(herbs,[base,add(mid,mul(crosswise,s)),tip,add(mid,mul(up,r*.17))],
        (_,k)=>mul(c,[.44,.94,1.2,1][k]),unit(add(up,mul(crosswise,s*4/r))))
    }
  }
  function dishes(x,y,z,r,count){
    contact([x,y,z],r)
    for(let j=0;j<count;j++)turn(glaze,[x,y+j*r*.195,z],[[0,.59*r,.46],[r*.16,.87*r,.79],
      [r*.31,r],[r*.35,r,.85],[r*.39,.97*r],[r*.17,0]],j===count-1?milk:cream,16)
  }
  function bottle(x,y,z,h,c){
    contact([x,y,z],h*.247)
    turn(glaze,[x,y,z],[[0,.16*h,.51],[.04*h,.18*h],[.68*h,.18*h],[.75*h,.163*h],[.82*h,.068*h],
      [.94*h,.068*h],[.95*h,.081*h],[h,.081*h],[h,0]],c,12)
    turn(mill,[x,y+h,z],[[0,.057*h],[.08*h,.057*h],[.08*h,0]],wood,10)
    turn(glaze,[x,y,z],[[.21*h,.182*h],[.54*h,.182*h]],cream,12)
    for(const v of [.235,.51])turn(enamel,[x,y,z],[[v*h,.185*h],[(v+.022)*h,.185*h]],clay,12)
    turn(enamel,[x,y+h*.372,z+h*.176],[[0,h*.081],[.008,h*.081],[.008,0]],c===wood?green:clay,9,front)
  }
  function books(x,y,z){
    let u=x-.341
    for(const c of [green,cream,clay,wood,cobalt,ochre,green]){
      const h=.365+random()*.19,w=.064+random()*.068
      box(mill,u+w/2,y+h/2,z,w-.004,h,.363,c)
      for(const v of [.128,.795,.865])panel(enamel,u+w/2,y+h*v,z+.186,w*.92,.012,brass)
      panel(enamel,u+w/2,y+.574*h,z+.186,w*.55,.124,mix(cream,c,.13))
      u+=w
    }
  }
  function produce(x,y,z,fruit){
    const tomato=fruit===clay
    contact([x,y,z],.316)
    turn(enamel,[x,y,z],[[0,.109,.58],[.059,.116],[.08,.197],[.168,.31],[.227,.342],[.245,.337],
      [.245,.321],[.177,.287,.89],[.104,.156,.77],[.09,0,.44]],(_,j)=>j===4||j===1?cobalt:cream,20)
    for(let i=0;i<9;i++){
      const a=i*tau/6,r=i>=6?.09:.194,p=[x+r*sin(a),y+(i>=6?.335:.229),z+r*cos(a)]
      orb(enamel,p,.103,mix(fruit,ochre,.27*random()),tomato?.087:.118,8)
      const stem=add(p,[0,tomato?.09:.12,0])
      face(herbs,[stem,add(stem,[.078,.049,-.051]),add(stem,[.124,.043,.003]),add(stem,[.07,.022,.033])],green,up)
    }
  }
  function crock(x,y,z){
    contact([x,y,z],.149)
    turn(enamel,[x,y,z],[[0,.128,.54],[.026,.135],[.291,.133],[.308,.146],[.321,.143],
      [.321,.116],[.266,.109,.38],[.25,0,.1]],(_,j)=>j===3?cobalt:cream)
    for(let i=0;i<6;i++){
      const a=tau*i/6,h=.479+random()*.205
      const p=[x+.179*cos(a),y+h,z+.108*sin(a)],c=i%2?wood:[207,137,68]
      rod(mill,[x,y+.148,z],p,.018,c)
      orb(mill,p,.045,c,.085,8)
    }
  }
  function board(x,y,z,r){
    turn(mill,[x,y+r,z],[[0,r*.97,.58],[.028,r],[.078,r],[.088,r*.97],[.088,0]],wood,24,front)
    box(mill,x,y+2*r,z+.04,r*.33,.346,.061,wood)
    turn(mill,[x,y+2*r+.124,z+.066],[[0,.029],[.009,.029],[.009,0]],ink,12,front)
    for(let i=0;i<9;i++){
      const u=(i-4)*r*.193
      panel(mill,x+u,y+r,z+.091,.012,1.98*Math.sqrt(r*r-u*u),mul(wood,.85))
    }
  }
  function shelves(x,w,z,style){
    const direction=x>0?1:-1
    for(let j=0;j<3;j++){
      const y=-.2+j*.941
      box(mill,x,y,z,w,.09,.53,wood)
      box(metal,x,y+.015,z+.269,w+.026,.027,.019,brass)
      for(const s of [-1,1])rod(metal,[x+s*w*.38,y-.294,z-.22],[x+s*w*.38,y-.043,z+.15],.021,brass)
      const v=y+.045,a=x-direction*w*.26,b=x+direction*w*.26
      if(j===0){
        if(style===1){
          if(direction>0)books(a,v,z)
          else produce(a,v,z,clay)
        }else dishes(a,v,z,.203,direction>0?5:3)
        if(direction>0)pot(b,v,z,.207,clay)
        else crock(b,v,z)
      }else if(j===1){
        if(direction>0){
          for(let i=0;i<3;i++)bottle(x+(i-2.36)*.226,v,z,.417+.182*random(),i%2?green:wood)
          dishes(b,v,z,.186,5)
        }else{
          if(style===0)books(b,v,z)
          else dishes(b,v,z,.191,4)
          turn(enamel,[a,v,z],[[0,.143,.45],[.128,.202],[.337,.193],[.384,.159],[.425,.181],
            [.449,.184],[.47,.158],[.496,.041],[.546,.057],[.569,0]],(_,i)=>i===2||i===5?cobalt:cream,16)
        }
      }else{
        if(style===2)pot(a,v,z,.179,cream)
        else dishes(a,v,z,.189,3)
        for(let i=0;i<2;i++){
          const p=[x+i*direction*.43,v,z],shade=style===0?cobalt:green
          turn(glaze,p,[[0,.125,.55],[.17,.199],[.33,.19],[.467,.103],[.55,.117],[.55,.084],[.38,0,.34]],i?cream:shade)
          if(i===1)tube(metal,t=>[p[0]+direction*(.128+.11*sin(t*PI)),v+.327+.139*cos(t*PI),z],.017,brass,10)
        }
      }
    }
  }
  function sconce(x,y){
    lights.push(world([x,y+.35,.346]))
    turn(metal,[x,y,0],[[0,.151],[.04,.15],[.06,.115],[.08,0]],brass,16,front)
    rod(metal,[x,y,0],[x,y,.35],.03,brass)
    turn(metal,[x,y,.346],[[-.11,0],[-.084,.043],[.081,.04],[.124,.108],[.16,.108]],brass)
    orb(glaze,[x,y+.355,.346],.158,milk,.257)
    turn(metal,[x,y+.565,.346],[[0,.09],[.026,.09],[.073,0]],brass)
  }
  function splash(x,w,y,h,z,c){
    panel(shell,x,y,z,w,h,mul(c,.64))
    const m=Math.round(w/.24),n=Math.round(h/.24)
    for(let j=0;j<n;j++)for(let i=0;i<m;i++){
      const u=x+w*((i+.5)/m-.5),v=y+h*((j+.5)/n-.5)
      const shade=(.84+random()*.21)*(1-.35*gauss((v-y-h/2)/.22)-.18*gauss((v-y+h/2)/.12))
      panel(glaze,u,v,z+.008,w/m-.009,h/n-.008,(_,k)=>mul(c,shade*(k===2?1.15:1)),unit([random()*.27-.135,.29+random()*.09,1]))
    }
  }
  function pan(x,y,z,r){
    rod(metal,[x,y,z],[x,y+.52,z],.037,brass)
    tube(metal,t=>[x,y+.514+.064*sin(t*tau),z+.064*cos(t*tau)],.014,brass,10)
    turn(metal,[x,y,z],[[0,0],[0,r,.64],[.024,r,1.35],[r*.46,r],[r*.63,.89*r],[r*.66,.82*r],
      [r*.66,r*.64,.78],[r*.67,r*.59,1.34],[r*.67,0]],copper,20,front)
  }
  function clock(){
    turn(mill,[0,2.151,.582],[[0,.44],[.19,.464],[.213,.44],[.22,0]],green,52,front)
    turn(metal,[0,2.151,.785],[[0,.423],[.032,.431],[.06,.407],[.035,.398]],brass,52,front)
    turn(enamel,[0,2.151,.807],[[0,.406],[.014,.404],[.018,0]],milk,52,front)
    for(let i=0;i<60;i++){
      const a=i*tau/60,p=r=>[sin(a)*r,2.151+cos(a)*r,.833]
      rod(mill,p(.38),p(i%5?.361:.309),i%5?.004:.013,green,5)
    }
    for(const [a,r] of [[-1.047,.225],[1.048,.324]]){
      rod(mill,[0,2.151,.85],[r*sin(a),2.151+r*cos(a),.85],.018,ink)
    }
    orb(metal,[0,2.151,.862],.043,brass)
  }
  function cooker(){
    splash(0,4.69,-.014,2.1,.04,[111,158,145])
    // Hand-trowelled plaster flue with a curved bell and a brass skirt.
    const profile=[[.92,2.16,1.195],[1.21,2.16,1.195],[1.26,2.03,1.075],
      [1.38,1.945,1.01],[1.65,1.64,.796],[2,1.36,.669],[2.28,1.19,.594],[2.56,1.15,.56],[3.39,1.15,.56]]
    function ring([y,w,d]){return [[-w,y,0],[-w,y,d-.163],[.165-w,y,d],[w-.165,y,d],[w,y,d-.163],[w,y,0]]}
    for(let j=1;j<profile.length;j++){
      const a=ring(profile[j-1]),b=ring(profile[j])
      for(let i=0;i<5;i++)face(shell,[a[i],a[i+1],b[i+1],b[i]],p=>mul(cream,.98-.25*gauss((p[1]-3.4)/.36)))
    }
    clock()
    for(const s of [-1,1])for(let i=0;i<6;i++){
      const a=i*PI/6
      for(const z of [.277,.801]){
        const x=s*1.128
        const at=(r,h)=>[x+r*cos(a),h,z+r*sin(a)]
        rod(mill,at(-.234,-.932),at(.234,-.932),.017,ink,5)
      }
    }
    box(mill,0,.913,.601,4.32,.065,1.204,ink)
    for(const y of [.922,1.20])box(metal,0,y,.602,4.39,.052,1.225,brass)
    for(const x of [-1.46,-.74,0,.74,1.46])turn(glaze,[x,.875,.944],[[0,0],[0,.083],[.026,.083]],milk,14)
    for(const s of [-1,1]){
      rod(metal,[s*.671,.479,.24],[s*1.938,.479,.24],.024,brass)
      for(const x of [.68,1.91])rod(metal,[s*x,.479,0],[s*x,.479,.24],.039,brass)
      for(let j=0;j<3;j++)pan(s*(.846+j*.46),-.038,.24,.173+.026*j)
    }
    box(mill,0,-1.629,.56,3.36,1.222,1.12,ink)
    for(const x of [-1.128,0,1.128]){
      box(mill,x,-1.72,1.137,1.082,.739,.079,[36,65,61])
      box(metal,x,-1.749,1.188,.916,.478,.032,brass)
      box(glaze,x,-1.75,1.211,.881,.444,.022,[21,29,33])
      for(const s of [-1,1])rod(metal,[x+s*.399,-1.441,1.158],[x+s*.399,-1.441,1.299],.033,brass)
      rod(metal,[x-.472,-1.441,1.298],[x+.472,-1.441,1.298],.035,brass)
      for(const z of [.277,.801])turn(mill,[x,-1.018,z],[[0,.222],[.041,.222],[.049,.149],[.069,.149],[.069,0]],ink)
    }
    for(let i=-4;i<=4;i++){
      turn(metal,[i*.376,-1.188,1.114],[[0,.112],[.048,.112],[.053,.077],[.131,.077],[.154,.07],[.16,0]],brass,16,front)
      box(mill,i*.376,-1.158,1.274,.016,.058,.008,ink)
    }
    for(const y of [-1.021,-1.339,-2.093])box(metal,0,y,1.129,3.41,.041,.073,brass)
    turn(metal,[.08,-.951,.801],[[0,.286,.53],[.051,.307],[.302,.307],[.322,.323],[.348,.312],[.369,.28],[.404,.085],[.441,.075],[.466,0]],copper,30)
    for(const s of [-1,1])tube(metal,t=>[.08+s*(.292+.161*sin(t*PI)),-.735,.801+.116*cos(t*PI)],.021,brass,8)
  }
  function sink(){
    box(mill,0,-1.002,.52,1.83,.025,.67,ink)
    box(stone,0,-1.18,.902,1.85,.352,.227,milk)
    for(const s of [-1,1]){
      box(stone,s*.911,-.993,.518,.055,.041,.66,milk)
      rod(metal,[s*.29,-1.034,.142],[s*.29,-.739,.142],.044,brass)
      rod(metal,[s*.29-.089,-.739,.142],[s*.29+.089,-.739,.142],.024,brass)
    }
    rod(metal,[-.299,-.87,.142],[.299,-.87,.142],.036,brass)
    rod(metal,[0,-.879,.142],[0,-.374,.142],.037,brass)
    tube(metal,t=>[0,-.374+.182*sin(PI*t),.324-.182*cos(PI*t)],.036,brass,16)
    rod(metal,[0,-.374,.506],[0,-.433,.506],.051,brass)
  }
  function windowWall(){
    frame([-5.8,0,3.775],right)
    crown(13.25)
    for(const x of [-3.57,0,3.57]){
      arch(x,1.396,1.366,-.811)
      casement(x,1.396,1.366,-.811)
    }
    for(const s of [-1,1]){
      wall(s*5.795,1.662)
      wall(s*1.785,.778)
      sconce(s*1.785,.712)
    }
    garden()
    counter(0,11.12,12)
    sink()
    for(const s of [-1,1]){
      pot(s*4.59,-1.006,.541,.319,s===-1?clay:cream)
      if(s===1)produce(s*2.688,-1.006,.552,clay)
      else dishes(s*2.688,-1.006,.552,.29,6)
      pot(s*1.45,-1.006,.506,.191,cream)
    }
  }
  function pantryWall(){
    frame([5.8,0,3.775],[-1,0,0])
    crown(13.25)
    arch(0,1.273,1.446,-2.186)
    panel(mill,0,.399,-.255,2.61,5.51,[103,65,35])
    casement(0,1.273,1.446,-2.186)
    for(const s of [-1,1]){
      wall(s*3.949,5.352)
      box(mill,s*.626,-.381,-.117,1.238,3.591,.109,green)
      for(const [y,h] of [[-1.63,.952],[.123,2.43]])door(s*.618,y,-.043,1.109,h,green,'panel')
      turn(metal,[s*.17,-.478,-.089],[[0,.067],[.089,.067],[.113,.036],[.165,.041],[.204,0]],brass,12,front)
      box(mill,s*4.56,.319,.326,1.92,5.119,.652,mul(wood,.74))
      for(let i=0;i<2;i++){
        for(const y of [-1.296,1.204])door(s*(4.111+.902*i),y,.666,.872,y<0?1.714:3.183,wood,'oak')
      }
      box(mill,s*4.56,2.897,.393,2.009,.126,.786,wood)
      counter(s*2.571,2.018,2)
      splash(s*2.579,1.96,.681,3.47,.016,[235,210,173])
      shelves(s*2.57,1.936,.302,1)
      board(s*3.09,-1.006,.109,.261)
      if(s>0){
        produce(2.076,-1.006,.49,[255,207,32])
        crock(2.895,-1.006,.613)
      }else{
        pot(-2.079,-1.006,.535,.247,green)
        for(let i=0;i<2;i++)bottle(-(2.772+i*.245),-1.006,.641,.514+random()*.17,i?green:wood)
      }
    }
  }
  function rangeWall(){
    frame([0,0,10.4],[0,0,-1])
    crown(11.6)
    wall(0,5.856)
    cooker()
    for(const s of [-1,1]){
      wall(s*5.39,.82)
      arch(s*3.954,1.026,1.724,-.881,.514)
      niche(s*3.954,1.01,2.253,4.29,-.514)
      shelves(s*3.954,1.966,-.086,2)
      sconce(s*2.562,1.179)
      counter(s*3.737,4.09,4)
      pot(s*4.826,-1.006,.51,.401,clay)
      if(s>0){
        dishes(3.395,-1.006,.541,.263,4)
        for(let i=0;i<2;i++)bottle(1.985+.233*i,-1.006,.572,.51+.119*i,i===1?wood:green)
      }else{
        produce(-3.601,-1.006,.541,clay)
        board(-2.526,-1.006,.139,.339)
        crock(-2.159,-1.006,.521)
      }
    }
  }
  function showWall(){
    frame([0,0,-2.85],front)
    crown(11.6)
    wall(0,7.028)
    splash(0,7.021,.359,3.082,.021,[112,161,133])
    counter(0,11.534,12)
    for(const s of [-1,1]){
      wall(s*5.614,.372)
      arch(s*4.471,.957,1.801,-.835,.444)
      niche(s*4.471,1.026,2.04,4.23,-.444)
      shelves(s*4.471,1.888,-.078,0)
      pot(s*4.933,-1.006,.453,.343,cream)
      for(let i=0;i<2;i++)bottle(s*(3.855+i*.243),-1.006,.615,.583+i*.092,green)
      sconce(s*3.127,2.186)
      pendant(s*2.482,.95,2.086,.467)
    }
    box(mill,0,1.916,.159,7.019,.095,.319,wood)
    box(metal,0,1.934,.322,7.021,.023,.023,brass)
    // Layered frieze runs continuously above both monitor cabinets.
    for(let i=-4;i<=4;i++){
      const x=i*.423
      const c=i%2?cobalt:green
      turn(enamel,[x,2.587,.041],[[0,.154],[.05,.173],[.061,.156],[.043,.116],[.031,0]],(_,j)=>j%2?c:milk,20,front)
      for(let k=0;k<8;k++){
        const a=tau*k/8,p=(r,t)=>[x+r*cos(a+t),2.587+r*sin(a+t),.096]
        face(enamel,[p(.011,0),p(.072,-.363),p(.122,0),p(.072,.363)],i%2?clay:ochre,front)
      }
    }
  }
  pavement()
  canopy()
  for(const x of [-2.8,0,2.8])pendant(x,5.674,2.432,.508)
  windowWall()
  pantryWall()
  rangeWall()
  showWall()
  for(const {tile} of out)for(const v of tile.points){
    const [x,y,z]=v.p
    if(tile===stone&&abs(y+1.006)<.002){
      for(const [a,b,c,rx,rz,side] of contacts)if(abs(y-b)<.006&&abs(a-x)<.78&&abs(c-z)<.78){
        const d=hypot((a-x)/(side?rz:rx),(c-z)/(side?rx:rz))
        v.c=mul(v.c,1-.71*gauss(d/1.09))
      }
    }
    if(tile===shell||tile===glaze||tile===mill){
      for(const [a,b,c] of lights)if(abs(a-x)<1.1&&abs(b-y)<1.11&&abs(c-z)<1.13){
        const d=hypot(x-a,y-b,z-c)
        if(tile===glaze&&d<.26){
          v.n=unit(mix(v.n,sun,.78))
          v.c=[255,247,192]
        }else if(tile===shell){
          const glow=gauss(d/.63)
          v.c=mix(v.c,[255,242,146],glow)
          v.n=unit(mix(v.n,sun,.62*glow))
        }
      }
    }
  }
  return out
}
