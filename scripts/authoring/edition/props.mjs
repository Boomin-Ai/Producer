// Original studio pieces, in a two-unit wide local frame. Y is up and the
// support surface is Y=0. Bake indexed geometry once, shade in native Metal.
import { Tile } from '../native-stage/landscape.mjs'

const {sin,cos,PI,abs,hypot,exp,pow}=Math, tau=2*PI
const add=(a,b)=>a.map((v,i)=>v+b[i]), sub=(a,b)=>a.map((v,i)=>v-b[i])
const mul=(a,s)=>a.map(v=>s*v), mix=(a,b,t)=>add(mul(a,1-t),mul(b,t))
const unit=v=>mul(v,1/(hypot(...v)||1))
const cross=([x,y,z],[a,b,c])=>[y*c-z*b,z*a-x*c,x*b-y*a]
const grain=(x,y)=>{const f=sin(x*18.13+y*43.71)*7623.56;return f-Math.floor(f)-.5}
const sq=x=>x*x
const axis=[0,0,1]
const brass=[226,157,83], copper=[239,139,76], black=[28,29,34]

// Shared indexed grids. Sample both directions cyclically on closed shapes.
function grid(tile,w,h,sample,wrap=true,loop=false) {
  const n=tile.points.length
  for(let j=0;j<h;j++)for(let i=0;i<w;i++) {
    tile.point(...sample(i,j))
    if((wrap||i+1<w)&&(loop||j+1<h)){
      const row=n+j*w,next=n+((j+1)%h)*w,k=(i+1)%w
      tile.indices.push(row+i,row+k,next+i,row+k,next+k,next+i)
    }
  }
}

// Bottom to top, then back down the interior of a hollow vessel. The third
// profile component bakes cavity occlusion and localized highlights at seams.
function lathe(tile,[x,y,z],profile,color,steps=48,flute=0){
  grid(tile,steps,profile.length,(i,j)=>{
    const [r,dy,shade=1]=profile[j],theta=i*tau/steps
    const before=profile[Math.max(j-1,0)],after=profile[Math.min(j+1,profile.length-1)]
    const d=unit(add(unit([r-before[0],dy-before[1]]),unit([after[0]-r,after[1]-dy])))
    const ripple=flute*Math.min(1,r*5)*Math.max(0,d[1])
    const radius=r+ripple*cos(24*theta), slope=-24*ripple*sin(24*theta)/Math.max(.01,radius)
    const s=sin(theta),c=cos(theta)
    const normal=unit([d[1]*(s-slope*c),-d[0],d[1]*(c+slope*s)])
    const rgb=typeof color==='function'?color(i,j,theta,r,dy):color
    return [[x+s*radius,y+dy,z+c*radius],mul(rgb,shade),normal]
  })
}
function disk(tile,center,r,h,c,steps=40,b=Math.min(.007,h*.22,r*.12)) {
  lathe(tile,center,[[0,0,.4],[r-b,0,.55],[r,b,.8],[r,h-b],[r-.3*b,h-.25*b,1.14],
    [r-b,h],[r-2*b,h],[0,h]],c,steps)
}
// Tangent frames parallel to the front of a curved cable or folded strip.
function sweep(tile,path,section,color,count,facets,loop=false,guide=axis){
  const rows=loop?count:count+1
  const knots=Array.from({length:rows},(_,i)=>{
    const t=i/count,p=path(t),T=unit(sub(path(t+.0001),path(t-.0001)))
    const u=unit(cross(guide,T)),v=unit(cross(T,u))
    return Array.from({length:facets},(_,j)=>{
      const [du,dv]=section(t,tau*j/facets)
      return add(p,add(mul(u,du),mul(v,dv)))
    })
  })
  grid(tile,facets,rows,(j,i)=>{
    const p=knots[i][j]
    const next=knots[i+1]??knots[loop?0:i],last=knots[i-1]??knots[loop?rows-1:i]
    const dx=sub(knots[i][(j+1)%facets],knots[i][(j+facets-1)%facets])
    const N=unit(cross(dx,sub(next[j],last[j])))
    return [p,typeof color==='function'?color(i/count,tau*j/facets,p,N):color,N]
  },true,loop)
}
function rod(tile,a,b,r,c,n=14){
  const delta=unit(sub(b,a))
  sweep(tile,t=>mix(a,b,t),(_,v)=>[r*cos(v),r*sin(v)],c,1,n,false,
    abs(delta[2])>.92?[0,1,0]:axis)
}

function gallery(make){
  // A trefoil with a rolled hem. Two low folds touch the drum. The artist
  // can revolve the work around its own vertical without moving the stone.
  const stone=make('pedestal-travertine',.58,.04)
  const trim=make('pedestal-bronze',.28,.72)
  const silk=make('satin-knot',.25,.29)
  const plinth=.68
  disk(trim,[0,0,0],.799,.045,[73,55,41],92)
  const rings=[[0,.045,.45],[.83,.045,.6],[.85,.056,.72],[.856,.067,.89]]
  for(let j=0;j<24;j++)rings.push([.856,.071+.023*j,1])
  rings.push([.853,.615],[.848,.622],[.833,.626],[.833,.639],[.852,.642],[.856,.65],
    [.856,.665],[.85,.676,1.04],[.838,plinth])
  for(let i=31;i>=0;i--)rings.push([i*.026,plinth])
  lathe(stone,[0,0,0],rings,(i,j,a,r,y)=>{
    const wave=y*91+sin(a*4+y*4)*.89+cos(7*a)*.26
    const pores=grain(i,j),vein=Math.max(0,sin(wave))**9
    const contact=y>=plinth?1-.33*exp(-sq((r-.56)/.19)):1
    return mul([235,223,201],contact*(1+.056*pores-.043*vein-.04*(pores>.415)))
  },112)
  disk(trim,[0,.624,0],.845,.017,[178,123,72],92)
  const path=t=>{
    const a=t*tau
    return [.302*(sin(a)+2*sin(2*a)),.302*(2*cos(2*a)-cos(a)),.343*sin(3*a)]
  }
  const centers=Array.from({length:108},(_,i)=>path(i/108))
  const signed=(x,p)=>Math.sign(x)*pow(abs(x),p)
  function ribbon(t,v){
    const a=t*tau,twist=.91*sin(a)-.48*sin(3*a)
    const x=(.147+.034*cos(3*a))*signed(cos(v),.66)
    const y=.047*signed(sin(v),.68)+x*x*.64*sin(a*3)
    return [x*cos(twist)-y*sin(twist),y*cos(twist)+x*sin(twist)]
  }
  sweep(silk,path,ribbon,(t,v,p,n)=>{
    const a=t*tau
    let obstruction=0
    for(let i=0;i<centers.length;i+=2){
      const dt=abs(i/centers.length-t)
      if(dt<.058||dt>.942)continue
      const q=centers[i]
      const x=q[0]-p[0],y=q[1]-p[1],z=q[2]-p[2]
      const m=x*x+y*y+z*z+.005
      obstruction+=.0024*Math.max(0,n[0]*x+n[1]*y+n[2]*z)/(m*m)
    }
    const angle=.46+.27*sin(3*a+v)+.22*cos(v*2-.7)
    const lap=pow(abs(cos(v)),38),edge=pow(abs(cos(v)),6)
    let base=mix([17,22,158],[35,99,255],angle)
    base=mix(base,[10,33,130],edge*.76)
    base=mix(base,[108,187,255],lap*.79)
    return mul(base,(1+.039*sin(v*22+a*4))*Math.max(.54,1-obstruction))
  },264,32,true)
  const foot=Math.min(...silk.points.map(p=>p.p[1]))
  const spread=1/Math.max(...silk.points.map(p=>p.p[0]))
  for(const vertex of silk.points){
    vertex.p[0]*=spread
    vertex.n=unit([vertex.n[0]/spread,vertex.n[1],vertex.n[2]])
    vertex.p[1]+=plinth-foot-.001
    vertex.c=mul(vertex.c,.55+.45*Math.min(1,(vertex.p[1]-plinth)*8))
  }
}

// A shallow fluted fruit bowl with a celadon glaze and two turned mills.
function kitchen(make){
  const glaze=make('porcelain',.19,.04),fruit=make('citron',.46,0)
  const green=make('foliage',.47,0),metal=make('mills',.26,.78)
  const base=[-.324,0,.039]
  lathe(glaze,base,[[0,0,.48],[.23,0,.44],[.244,.009,.5],[.242,.027,.71],
    [.227,.039,.59],[.232,.045,.62],[.297,.055,.76],[.376,.074,.83],[.47,.104,.92],
    [.527,.137],[.59,.187],[.63,.229],[.655,.276],[.659,.3],[.652,.313,1.05],
    [.64,.313],[.63,.305],[.62,.279],[.591,.235,.94],[.54,.19,.92],[.47,.151,.76],
    [.333,.108,.66],[.22,.089,.57],[0,.086,.52]],(i,j,a,r,y)=>{
    const c=j===13||j===14||j===3?[29,86,115]:j<15?[190,219,213]:[248,239,218]
    return mul(c,1+.042*grain(i,j)+.02*sin(24*a))
  },120,.009)
  lathe(metal,base,[[.656,.307],[.656,.311],[.652,.315],[.648,.315]],brass,96)

  function leaf(p,d,w,twist){
    const side=unit(cross(d,[0,1,0])),up=unit(cross(side,d))
    const pos=(t,u)=>add(add(p,mul(d,t)),add(
      mul(side,(w*u+.018*sin(PI*t))*sin(PI*t)),
      mul(up,.067*sin(PI*t)+w*sin(PI*t)*(.28*abs(u)+twist*u*t))))
    grid(green,7,13,(i,j)=>{
      const u=(i-3)/3,t=j/12
      const n=unit(cross(sub(pos(t,u+.01),pos(t,u-.01)),sub(pos(t+.01,u),pos(t-.01,u))))
      const c=i===3?[138,156,49]:mix([21,86,44],[57,116,32],t)
      return [pos(t,u),mul(c,.92+.27*grain(i,j)),hypot(...n)?n:up]
    },false)
  }
  function lemon(center,a,b,r,k,tip=false){
    const dir=[cos(a)*cos(b),sin(b),sin(a)*cos(b)]
    const e=unit(cross([0,1,0],dir)),f=cross(dir,e)
    const length=r*1.21,w=32,h=19
    grid(fruit,w,h,(i,j)=>{
      const t=tau*i/w,u=PI*(j/(h-1)-.5),s=sin(u),c=cos(u)
      const radial=add(mul(e,cos(t)),mul(f,sin(t)))
      const fleck=grain(i+k*9,j),v=.018*fleck+.014*sin(t*6+k)
      const p=add(center,add(mul(dir,length*(s+.084*pow(s,17))),mul(radial,r*c*(1+v-.18*pow(s,6)))))
      const normal=unit(add(mul(dir,.88*s),mul(radial,c*(1+.11*fleck))))
      const tint=.55+.25*normal[1]+.1*sin(k)+.095*sin(t+k)*c
      const rgb=mix([232,118,7],[255,239,37],tint)
      return [p,mul(rgb,(1+.113*fleck)*(.65+.35*Math.min(1,Math.max(0,(p[1]-.13)*5)))),normal]
    })
    if(tip){
      const stem=add(center,mul(dir,length))
      const bud=add(stem,mul(dir,.05))
      rod(green,stem,bud,.011,[120,89,42],8)
      leaf(bud,[k%2?.235:-.26,-.047,.17],.077,.42)
      leaf(bud,[k%2?-.166:.14,.002,.154],.05,-.62)
    }
  }
  lemon(add(base,[0,.26,0]),-.3,.22,.177,8)
  for(let k=0;k<6;k++){
    const a=k*tau/6-.26
    lemon(add(base,[.39*cos(a),.322+.021*cos(2*a),.39*sin(a)]),a+PI/2,.16*sin(k*3.7),.156+.008*sin(k),k)
  }
  for(let k=0;k<3;k++){
    const a=k*tau/3-.2
    lemon(add(base,[.212*cos(a),.554+.013*sin(a),.212*sin(a)]),a+PI/2,.21+.38*sin(k*4),.151,k+9,k!==2)
  }
  leaf([-.53,.413,.48],[-.27,-.167,.115],.083,.72)
  leaf([.074,.401,.45],[.212,-.11,.124],.067,-.37)

  // Turned walnut, copper collars, fine grooves and a knurled adjuster.
  function mill(x,z,h,r){
    const at=[x,0,z]
    const rings=(tile,profile,color,n=44)=>lathe(tile,at,profile.map(([a,b,c])=>[a*r,b*h,c]),color,n)
    rings(metal,[[0,0,.39],[.92,0,.51],[1,.013,.69],[1,.041],[.97,.05],
      [.94,.052,.67],[.94,.068],[.93,.083],[.9,.094],[.93,.098,.74],[.91,.109],
      [.832,.17],[.831,.19],[.81,.201],[.77,.207,.59]],copper)
    const grainWood=(_,j,a)=>mul([92,49,31],.95+.1*sin(24*a+.46*cos(j*.61))+.14*grain(sin(a),j*.06))
    rings(green,[[.8,.182,.69],[.819,.201,.67],[.79,.236,.91],[.706,.313],[.622,.434],
      [.57,.512],[.574,.57],[.63,.608],[.735,.651],[.781,.663],[.783,.679,.74]],grainWood)
    rings(metal,[[.74,.663],[.817,.675],[.84,.685],[.821,.71],[.73,.72],[.63,.727,.47],
      [.626,.735,.36],[.682,.741,.48],[.824,.764,.72],[.903,.79],[.947,.837],[.938,.867],
      [.85,.902],[.74,.923],[.56,.943],[.27,.952],[.16,.952,.7],[.16,.967,.6],[.245,.971],
      [.25,.987],[.219,.997],[0,1]],copper)
    for(const dy of [.057,.069,.682,.744,.975])
      rings(metal,[[dy>.97?.254:dy>.74?.71:dy>.68?.842:.952,dy],
        [dy>.97?.254:dy>.74?.74:dy>.68?.842:.952,dy+.006]],brass)
  }
  mill(.572,-.238,.946,.169)
  mill(.861,.086,.704,.139)
}

export function props(id){
  const meshes=[]
  const make=(name,roughness,metallic)=>{
    const tile=new Tile(id+'-'+name,[0,0,0],1)
    meshes.push({tile,roughness,metallic})
    return tile
  }
  const design={gallery,kitchen,mercer}[id]
  if(!design)throw Error('Unknown prop '+id)
  design(make)
  if(id!=='gallery')contact(make,id==='kitchen')
  return meshes
}

function mercer(make){
  const chassis=make('chassis',.34,.34),vinyl=make('vinyl',.23,.09)
  const bronze=make('copper',.26,.77),steel=make('aluminium',.22,.84)
  const silver=[198,202,207]
  const deck=(tile,y0,y1,w,d,r,bevel,rgb)=>{
    const s=9
    // Quarter-round corners and micro bevels catch the softbox reflection.
    const rings=[[bevel,y0,.44,-1],[0,y0+bevel,.7,0],[0,y1-bevel,1,0],
      [.24*bevel,y1-.28*bevel,1.14,.48],[bevel,y1,1,.91],[2*bevel,y1,1,1],[r,y1,1,1]]
    grid(tile,s*4,rings.length,(i,j)=>{
      const q=Math.floor(i/s),a=(q+i%s/(s-1))*PI/2
      const [inset,y,shade,up]=rings[j]
      const x=(q<2?1:-1)*(w/2-r),z=(q===0||q===3?1:-1)*(d/2-r)
      const n=unit([(1-abs(up))*sin(a),up,(1-abs(up))*cos(a)])
      return [[x+(r-inset)*sin(a),y,z+(r-inset)*cos(a)],mul(rgb,shade),n]
    })
    tile.quad([r-w/2,y1,r-d/2],[r-w/2,y1,d/2-r],[w/2-r,y1,d/2-r],[w/2-r,y1,r-d/2],rgb)
  }
  for(const x of [-.809,.809])for(const z of [-.555,.555]){
    disk(chassis,[x,0,z],.121,.075,[18,16,18],24)
    disk(bronze,[x,.025,z],.118,.018,copper,24)
  }
  deck(chassis,.059,.13,1.95,1.441,.084,.007,[21,19,20])
  deck(bronze,.115,.142,1.982,1.488,.1,.004,copper)
  deck(chassis,.132,.231,2,1.501,.102,.012,[31,32,36])
  const cx=-.206,cz=-.044
  disk(chassis,[cx,.229,cz],.67,.026,[13,13,17],104)
  lathe(bronze,[cx,0,cz],[[.64,.248,.44],[.649,.255],[.65,.26],[.649,.295],
    [.644,.305],[.626,.309],[.61,.307],[.609,.29,.32]],copper,104)
  for(let n=0;n<136;n++){
    const a=tau*n/136
    const vertex=(v,y)=>[cx+.651*sin(a+v),y,cz+.651*cos(a+v)]
    const y=n%4?.283:.29
    steel.quad(vertex(-.01,.268),vertex(.01,.268),vertex(.01,y),vertex(-.01,y),silver)
  }
  // Lacquer grooves interleaved with wider silent bands between tracks.
  const record=[[.632,.3,.41],[.63,.311,.43],[.625,.315],[.615,.317],[.609,.319],[.603,.317]]
  for(let i=0;i<52;i++)record.push([.599-.0075*i,.317+.00042*(i%2),i%13?.8+(i%2)*.39:.41])
  record.push([.2,.317,.51],[.183,.317,.8],[0,.317])
  lathe(vinyl,[cx,0,cz],record,(i,j,a)=>{
    const streak=pow(abs(cos(a+.62)),42)*.58+pow(abs(sin(a-.36)),25)*.26
    return mix([15,16,21],[86,91,115],streak)
  },112)
  disk(bronze,[cx,.317,cz],.19,.003,copper,72)
  lathe(chassis,[cx,.32,cz],[[.174,0],[.171,.0005],[.168,0]],black,68)
  disk(chassis,[cx,.32,cz],.084,.002,[19,22,27],48)
  disk(steel,[cx,.321,cz],.017,.039,silver,28)
  for(let i=0;i<6;i++){
    const w=i<2?.112:[.08,.121,.076,.046][i-2]
    chassis.box([cx,.321,cz+(i<2?-.134+i*.016:.097+(i-2)*.012)],[w,.0012,i<2?.01:.005],black)
  }

  // Gimballed S arm, counterweight, headshell, finger lift and sapphire tip.
  const pivot=[.718,.228,-.356]
  disk(chassis,pivot,.186,.03,black,56)
  disk(bronze,add(pivot,[0,.026,0]),.16,.049,copper,48)
  disk(chassis,add(pivot,[0,.069,0]),.14,.046,[17,17,19])
  disk(steel,add(pivot,[0,.112,0]),.094,.069,silver)
  disk(bronze,add(pivot,[0,.169,0]),.101,.028,copper)
  disk(chassis,add(pivot,[0,.192,0]),.073,.02,black)
  disk(steel,add(pivot,[0,.21,0]),.033,.012,silver)
  rod(steel,[.718,.381,-.356],[.754,.381,-.634],.025,silver)
  rod(chassis,[.741,.381,-.537],[.758,.381,-.674],.079,black,32)
  rod(bronze,[.742,.381,-.542],[.744,.381,-.563],.083,copper,32)
  rod(steel,[.755,.381,-.65],[.757,.381,-.67],.08,silver,32)
  const tip=[.758,.381,-.674]
  for(let i=0;i<32;i++){
    const rim=t=>add(tip,[.079*sin(t),.079*cos(t),.0097*sin(t)])
    chassis.tri(tip,rim(tau*i/32),rim(tau*(i+1)/32),black)
  }
  sweep(steel,t=>[.718-.52*t+.093*sin(tau*t),.381+.008*sin(PI*t),-.356+.669*t],
    (_,v)=>[.017*cos(v),.017*sin(v)],silver,44,18,false,[0,1,0])
  chassis.box([.198,.383,.345],[.098,.041,.155],black)
  bronze.box([.198,.36,.37],[.073,.026,.102],copper)
  rod(steel,[.25,.393,.329],[.333,.427,.345],.008,silver)
  rod(steel,[.198,.349,.391],[.198,.317,.397],.004,silver,8)
  for(const s of [-1,1])disk(steel,[.198+s*.028,.403,.345],.009,.006,silver,12)
  // Pitch fader, speed selector and backlit transport key.
  chassis.box([.852,.234,.29],[.12,.012,.548],[17,17,19])
  steel.box([.847,.241,.29],[.01,.003,.476],[103,99,95])
  for(let i=0;i<21;i++)
    bronze.box([.807,.242,.059+i*.023],[i%5?.015:.029,.004,.004],i===10?[255,217,99]:brass)
  steel.box([.847,.258,.251],[.092,.031,.055],silver)
  chassis.box([.847,.274,.251],[.082,.002,.007],black)
  disk(bronze,[-.842,.232,.55],.101,.032,copper,40)
  disk(chassis,[-.842,.263,.55],.078,.009,black,36)
  bronze.box([-.842,.272,.551],[.065,.004,.012],brass)
  for(const x of [-.632,-.535]){
    steel.box([x,.241,.642],[.077,.02,.058],silver)
    bronze.box([x,.252,.642],[.038,.004,.01],x<-.6?[255,177,64]:black)
  }
  for(const x of [.59,.707]){
    disk(chassis,[x,.232,.593],.051,.032,black,24)
    disk(bronze,[x,.256,.593],.047,.019,copper,24)
    chassis.box([x,.275,.569],[.005,.003,.03],black)
  }
}


// Shading on the common counter. Use the same albedo and BRDF as the cabinet,
// then attenuate it by distance to each foot, the broad body above it and a
// soft cast shadow opposite the room key. The mask fades inside both tops.
function contact(make,kitchen){
  const tile=make('contact',.34,.11)
  const top=mul(kitchen?[220,207,182]:[65,44,29],1.1)
  const half=kitchen?1.29:1.31,back=kitchen?-.755:-.694,front=kitchen?.79:.733
  const w=97,h=57
  const fade=t=>t<=0?0:t>=1?1:t*t*(3-2*t)
  const falloff=(d,r)=>exp(-sq(Math.max(0,d)/r))
  grid(tile,w,h,(i,j)=>{
    const x=half*(2*i/(w-1)-1),z=front-(front-back)*j/(h-1)
    let light=1
    if(kitchen){
      for(const [cx,cz,r,breadth] of [[-.324,.039,.23,.45],[.572,-.238,.161,.19],[.861,.086,.132,.162]]){
        const d=hypot(x-cx,z-cz)-r
        const shade=falloff(hypot(x-cx-.105,z-cz+.112)-r,breadth)
        light*=1-.58*falloff(d,.057)-.24*falloff(d,breadth*.63)
        light*=1-.29*shade
      }
    }else{
      const body=(u,v)=>hypot(Math.max(0,abs(u)-.91),Math.max(0,abs(v)-.63))-.046
      light*=1-.64*falloff(body(x,z),.11)
      light*=1-.31*falloff(body(x-.119,z+.127),.138)
      light*=1-.66*falloff(hypot(abs(x)-.809,abs(z)-.555)-.119,.042)
    }
    const seam=fade(Math.min(half-abs(x),z-back,front-z)/.069)
    return [[x,.0049,z],mul(top,1-(1-light)*seam),[0,1,0]]
  },false)
}
