// Mercer Street. A shoebox loft in metres. Local wall coordinates read left
// to right, up and toward the room. Every surface is indexed stage geometry.
import {Tile} from '../native-stage/landscape.mjs'

const {cos,sin,PI,abs,exp,max,min,hypot}=Math, turn=2*PI
const tone=(c,t)=>c.map(x=>x*t)
const add=(a,b)=>a.map((x,i)=>x+b[i])
const blend=(a,b,t)=>add(tone(a,1-t),tone(b,t))
const cross=([x,y,z],[a,b,c])=>[y*c-z*b,z*a-x*c,x*b-y*a]
const unit=v=>tone(v,1/(hypot(...v)||1))
const glow=t=>exp(-t*t)
const ink=[18,19,23],oak=[122,64,34],gold=[215,142,62],lamp=[255,214,132]
const colors=[[187,49,25],[247,173,50],[229,197,139],[20,93,101],[36,41,67],[239,107,58],[58,119,114],[252,231,185]]
const floor=-2.24, top=3.65
export function room(){
  let seed=18309
  const rand=()=>((seed=Math.imul(seed,1664525)+1013904223>>>0)/4294967296)
  const pick=a=>a[Math.floor(a.length*rand())]
  const parts=[]
  function make(id,roughness=.58,metallic=.04,scale=4){
    const tile=new Tile('mercer-'+id,[0,0,0],scale)
    parts.push({tile,roughness,metallic})
    return tile
  }
  const boards=make('boards',.18,.09), brick=make('masonry',.57)
  const timber=make('timber'), iron=make('foundry',.29,.43)
  const city=make('rooftops',.39,0,14), lights=make('opal',.13,0)
  const wood=make('joinery',.44,.09), records=make('library',.47)
  const art=make('pressings',.35), decor=make('lounge',.54)
  let origin=[0,0,0],C=1,S=0
  const face=(x,z,q=0)=>{origin=[x,0,z]; C=cos(q*PI/2);S=sin(q*PI/2)}
  const rot=([x,y,z])=>[C*x+S*z,y,C*z-S*x]
  const pos=p=>add(origin,rot(p))
  function quad(t,p,c,n=[0,0,1]){
    const i=t.points.length
    p.forEach((a,j)=>t.point(pos(a),Array.isArray(c[0])?c[j]:c,t===lights?[0,1,0]:rot(n)))
    t.indices.push(i,i+1,i+2,i,i+2,i+3)
  }
  const plate=(t,x,y,z,w,h,c,n)=>quad(t,[[x-w/2,y-h/2,z],[x+w/2,y-h/2,z],[x+w/2,y+h/2,z],[x-w/2,y+h/2,z]],c,n)
  function box(t,x,y,z,w,h,d,c){
    const i=t.points.length
    t.box(pos([x,y,z]),[abs(w*C)+abs(d*S),h,abs(d*C)+abs(w*S)],c)
    for(let j=i;j<i+24;j++){
      const v=t.points[j]
      if(t===lights)v.n=[0,1,0]
      else v.c=tone(c,(v.p[1]>y?1:.78)*(v.n[1]>.5?1.15:1))
    }
  }
  // Axially symmetric profiles along an arbitrary axis. Rings share vertices.
  function turner(t,a,b,rings,c,count=14){
    const axis=unit(add(b,tone(a,-1)))
    const u=unit(cross(abs(axis[1])<.9?[0,1,0]:[0,0,1],axis)),v=cross(axis,u)
    for(let j=0;j<rings.length;j++){
      const [at,r,shade=1]=rings[j],o=blend(a,b,at),k=t.points.length
      const before=rings[max(0,j-1)],after=rings[min(rings.length-1,j+1)]
      const slope=(before[1]-after[1])/(.00001+(after[0]-before[0])*hypot(...add(b,tone(a,-1))))
      for(let i=0;i<count;i++){
        const theta=i*turn/count,rad=add(tone(u,cos(theta)),tone(v,sin(theta)))
        const n=unit(add(rad,tone(axis,slope)))
        t.point(pos(add(o,tone(rad,r))),tone(c,shade),t===lights?[0,1,0]:rot(n))
        const x=k+i,y=k+(i+1)%count
        if(j)t.indices.push(x-count,y-count,x,y-count,y,x)
      }
    }
  }
  const pipe=(t,a,b,r,c,n=9)=>turner(t,a,b,[[0,r,.86],[1,r]],c,n)
  function disc(t,x,y,z,r,c,N=32){
    const k=t.points.length,n=t===lights?[0,1,0]:rot([0,0,1])
    for(let i=0;i<N;i++){
      const a=i*turn/N
      t.point(pos([x+cos(a)*r,y+sin(a)*r,z]),c,n)
      if(i>=2)t.indices.push(k,k+i-1,k+i)
    }
  }
  // Bake penumbrae at the dimensions of the supporting feet. The second,
  // broader lobe on the room side of each foot is the cast shadow.
  const rect=(u,v,a,b,r)=>glow(max(0,abs(u)-a)/r)*glow(max(0,abs(v)-b)/r)
  const circle=(u,v,a,r)=>glow(max(0,hypot(u,v)-a)/r)
  function contact(X,Z){
    const W=3.775-Z,E=-W,U=abs(X)
    let o=1-.73*glow(min(5.8-U,Z+2.85,10.4-Z)/.44)
    o*=1-.85*rect(X,Z-1.45,3.02,.751,.141)
    o*=1-.36*rect(X-.14,Z-1.49,3.03,.762,.416)
    o*=1-.88*rect(X,Z+1.719,3.77,.642,.27)
    o*=1-.86*rect(X-4.64,Z+2.46,1.08,.308,.259)
    o*=1-.82*rect(X,Z-10.13,5.74,.449,.223)
    o*=1-.44*rect(X,Z-10.13,5.74,.424,.718)
    o*=1-.96*rect(U-3.772,Z-9.86,.454,.404,.237)
    for(const depth of [-1.15,9.16]){
      o*=1-.9*circle(U-4.01,Z-depth,.256,.166)
      o*=1-.39*circle(U-4.18,Z-depth,.226,.481)
    }
    const couch=abs(E)-2.106
    o*=1-.78*rect(X-4.96,couch,.58,1.73,.32)
    o*=1-.23*rect(X-4.82,couch,.636,1.74,.601)
    o*=1-.98*circle(X-4.723,abs(E)-4.341,.321,.163)
    o*=1-.98*circle(X+4.80,W-1.761,.439,.178)
    for(const [z,x,r] of [[5.328,-4.91,.392],[-4.726,-4.983,.297]]){
      o*=1-.95*circle(X-x,W-z,r,.156)
      o*=1-.46*circle(X-x-.154,W-z,r,.451)
    }
    for(const seat of [3.272,-2.683]){
      o*=1-.69*rect(X+4.88,W-seat,.515,.564,.338)
      o*=1-.66*circle(abs(X+4.92)-.556,abs(W-seat)-.656,0,.14)
    }
    return o
  }
  // Wide, staggered boards. Subdivide along the grain for the blue side
  // light, the contact shadow of the counter and the amber reading lamps.
  box(boards,0,floor-.048,3.775,11.8,.08,13.4,[27,16,9])
  for(let j=0;j<53;j++){
    const z=-2.85+j*.25
    for(let x=-5.8;x<5.79;){
      let end=min(5.8,x+(x===-5.8?.6:2.2)+rand()*2)
      if(5.8-end<.134)end=5.8
      const base=tone([103,64,40],.819+rand()*.32)
      const steps=Math.ceil((end-x)*11.5)
      for(let i=0;i<=steps;i++)for(const dz of [.002,.091,.247]){
        const X=x+.002+(end-x-.004)*i/steps,Z=z+dz
        const occlusion=contact(X,Z)
        const cold=glow((X+4.29)/2.01)*(.88-.24*cos(3.149*(Z-3.775)+X*.09))
        const amber=glow((X-4.75)/.81)*glow((abs(Z-3.775)-4.341)/1.09)
        const pool=.4*glow((X+4.67)/.82)*glow((Z-2.081)/.763)
        const grain=.943+.066*rand()+.047*cos(X*2.52+Z*381)+.026*cos(X*13+Z*93)
        const c=add(tone(base,grain*(1+.96*amber+pool-.42*cold)),tone([5,49,117],cold))
        const m=boards.point([X,floor,Z],tone(c,occlusion*(i&&i<steps?1:.79)),[0,1,0])
        if(i&&dz!==.002)boards.indices.push(m-4,m-3,m,m-4,m,m-1)
      }
      x=end
    }
  }
  // Recessed mortar bed. Each fired brick has its own setback, rough arris,
  // top bevel and warm scallop from the track lighting above.
  function wallWash(x,y){
    const u=abs(x)
    let a=1-.57*glow(min(y-floor,top-y)/.44)
    if(S<-.5){
      // A short throw from the picture lights and a spill behind each shade.
      a*=1-.69*rect(u-2.106,y+1.43,1.82,.63,.39)
      for(const mark of [-2.89,0,2.89]){
        a*=1-.67*rect(x-mark,y-.797,1.30,1.319,.201)
        a+=.54*rect(x-mark,y-2.246,.733,.089,.373)
      }
      a+=1.35*circle(u-4.341,y-.234,0,.733)
    }else if(C<-.5){
      for(let j=-2;j<=2;j++)a*=1-.61*rect(x-j*1.36,y-1.955,.6,.625,.161)
      a*=1-.59*rect(x,y+.64,3.182,1.709,.25)
      a*=1-.62*rect(u-3.772,y+1.22,.473,1.084,.228)
      a+=.81*glow((u-4.873)/.531)*glow((y-1.614)/.71)
    }else if(C>.5){
      a*=1-.51*rect(x,y-.12,3.78,2.43,.41)
      a+=.55*glow((x+4.87)/.61)*glow((y-.79)/1.221)
    }else{
      a*=1-.62*rect(x,y+1.508,6.07,.059,.171)
    }
    return a
  }
  function masonry(lo,hi,bottom=floor,ceiling=top){
    box(brick,(lo+hi)/2,(bottom+ceiling)/2,-.11,hi-lo,ceiling-bottom,.22,[49,29,26])
    const rows=Math.ceil((ceiling-bottom)/.155),pitch=(ceiling-bottom)/rows
    for(let row=0;row<rows;row++){
      let x=lo,y=bottom+pitch*row+.006
      while(x<hi-.01){
        let end=min(hi,x+.398+rand()*.068-(x===lo&&row%2?.213:0))
        if(hi-end<.09)end=hi
        const depth=.016+.023*rand(),h=pitch-.013-.006*rand(),r=end-.006
        const warm=.51+.51*glow((y-1.2)/1.53)*(.72+.5*cos(2.44*x))+.24*glow((y+1.48)/.57)
        const c=tone(pick([[146,60,33],[148,76,51],[171,76,44],[131,59,37],[116,61,43],[178,91,54]]),warm*(.85+.34*rand()))
        const a=[x+.005,y,depth],b=[r,y+.004*rand(),depth],d=[x+.006,y+h,depth],e=[r,y+h+.005*rand(),depth]
        const colors=[a,b,e,d].map(([u,v],i)=>tone(c,wallWash(u,v)*[.67,.79,1.16,1][i]))
        quad(brick,[a,b,e,d],colors)
        quad(brick,[d,e,[r,e[1]+.009,0],[d[0],d[1]+.009,0]],tone(colors[3],1.08),[0,.88,.475])
        x=end
      }
    }
  }
  // Underside of the industrial timber deck, transverse joists, iron trusses,
  // copper supply and return, suspended theatre tracks and pin spots.
  box(timber,0,3.71,3.775,11.8,.1,13.5,[37,23,15])
  for(let i=0;i<55;i++){
    const x=i*.214-5.8
    const c=tone([111,61,33],.73+rand()*.37)
    for(let j=0;j<10;j++){
      const z=-2.85+1.325*j,m=z+.664
      quad(timber,[[x,top,z],[x+.209,top,z],[x+.209,top,m],[x,top,m]],
        [tone(c,.32),tone(c,.51),tone(c,1.19),c],[0,-1,0])
      quad(timber,[[x,top,m],[x+.209,top,m],[x+.209,top,z+1.325],[x,top,z+1.325]],
        [c,tone(c,1.19),tone(c,.51),tone(c,.32)],[0,-1,0])
    }
  }
  for(let i=0;i<=10;i++){
    const z=-2.79+1.312*i
    box(timber,0,3.5,z,11.65,.31,.156,[105,58,29])
    box(timber,0,3.338,z,11.65,.025,.178,[160,91,51])
    for(const x of [-4.01,4.01])box(iron,x,3.39,z,.36,.14,.205,ink)
  }
  for(const x of [-4.01,4.01]){
    for(const y of [3.03,3.31])box(iron,x,y,3.775,.33,.052,13.25,[64,58,53])
    box(iron,x,3.17,3.775,.095,.28,13.25,ink)
    box(lights,x,2.996,3.775,.021,.012,13.18,[245,158,62])
    for(const z of [-1.15,9.16]){
      turner(iron,[x,floor,z],[x,3.045,z],[[0,.242,.45],[.024,.242],[.027,.187,1.4],[.038,.181],[.042,.217],[.051,.211],[.063,.154],[.105,.124],[.906,.116],[.914,.135],[.926,.134],[.934,.117],[.954,.137],[.981,.224],[1,.224]],[66,62,61],22)
      for(const y of [-2.03,-1.93,2.64,2.928])pipe(iron,[x,y,z],[x,y+.023,z],y>2.85?.212:.177,gold,20)
    }
  }
  for(const x of [2.55,2.81,-3.25]){
    pipe(iron,[x,3.19,-2.85],[x,3.19,10.4],.072,x<0?ink:[147,80,44],14)
    for(let j=0;j<7;j++)pipe(iron,[x,3.19,j*2-2],[x,3.19,j*2-1.92],.093,gold)
  }
  for(const z of [-.84,3.9,8.63]){
    box(iron,0,2.89,z,10.7,.065,.071,ink)
    for(const x of [-5,-3.2,-1.6,0,1.6,3.2,5]){
      pipe(iron,[x,2.89,z],[x,3.52,z],.012,ink)
      const a=[x,2.87,z],b=[x,2.612,z+(z<1?-.161:.153)]
      turner(iron,a,b,[[0,.034],[.24,.034],[.29,.083],[.92,.096],[1,.096,1.8]],[48,43,40])
      turner(lights,blend(a,b,1.01),blend(a,b,1.02),[[0,.093],[1,0]],lamp)
    }
  }
  // West windows. A deep blue hour sky behind three receding blocks of
  // masonry buildings. Pitched roof tanks sit on individual steel trestles.
  face(-5.8,3.775,1)
  for(const [b,h,c,d] of [[-40,0,[55,68,108],[216,151,119]],[0,4,[216,151,119],[90,105,164]],[4,15,[90,105,164],[20,43,93]],[15,36,[20,43,93],[12,22,43]]]){
    quad(city,[[-46,b,-23],[46,b,-23],[46,h,-23],[-46,h,-23]],[c,c,d,d],[0,1,0])
  }
  for(let row=0;row<3;row++){
    const w=[2.05,2.44,3.2][row],span=[18,10,6][row]
    for(let i=-span;i<=span;i++){
      const x=i*w,z=[-17,-10,-4.65][row]+rand(),y=([1.2,.06,-1.21][row]+rand()**2*[4,3,1.8][row])
      const c=pick([[37,49,77],[45,55,85],[60,54,65],[47,48,66]])
      box(city,x,y/2-10,z-1,w-.06,y+20,2,blend(c,[94,113,158],.21*(2-row)))
      box(city,x,y+.04,z-.42,w+.03,.094,1,[36,42,59])
      if(rand()<.26)box(city,x-.29,y+.271,z-.58,.67,.46,.74,c)
      for(let k=0;k<(row===2?8:4);k++){
        const Y=y-.45-k*.61
        if(row===2)box(city,x,Y-.22,z,w-.072,.072,.126,[85,76,79])
        for(let j=-2;j<=2;j++){
          if(row!==2&&rand()<.46)continue
          const X=x+j*w*.18
          const color=rand()<.36?pick([lamp,[252,150,84],[195,204,234]]):[16,27,51]
          plate(city,X,Y,z+.021,w*.082,.31,color,[0,1,0])
          if(row===2){
            plate(city,X,Y,z+.027,.021,.32,ink)
            plate(city,X,Y+.066,z+.027,w*.084,.021,ink)
            plate(city,X,Y+.189,z+.028,w*.115,.04,[108,94,83])
          }
        }
      }
      if(row===2&&i%3===0){
        for(const sign of [-1,1]){
          pipe(city,[x+sign*.38,y,z-.35],[x+sign*.27,y+.76,z-.35],.031,ink)
          pipe(city,[x+sign*.31,y+.18,z-.35],[x-sign*.3,y+.68,z-.35],.019,ink)
        }
        turner(city,[x,y+.71,z-.35],[x,y+2.08,z-.35],[[0,.433],[.05,.433],[.07,.405],[.73,.405],[.74,.48],[1,0]],[69,45,36],16)
        for(let k=0;k<4;k++)pipe(city,[x,y+.87+k*.241,z-.35],[x,y+.903+k*.241,z-.35],.42,ink,16)
      }
    }
  }
  // Side returns and deep reveals keep the horizon enclosed at grazing angles.
  for(const side of [-1,1]){
    box(city,side*22,0,-12,.6,44,23,[70,85,137])
    masonry(side<0?-6.625:5.985,side<0?-5.985:6.625)
  }
  masonry(-5.985,5.985,floor,-1.51)
  masonry(-5.985,5.985,2.94,top)
  for(let j=-3;j<=3;j++){
    const x=j*1.995
    if(j%2!==0){
      box(brick,x,.72,-.109,.29,4.55,.494,[129,65,38])
      box(iron,x,.72,.124,.112,4.54,.13,ink)
    }
  }
  for(let j=-9;j<=9;j++){
    box(iron,j*.665,.70,.042,j%3?.039:.071,4.51,.119,ink)
    box(iron,j*.665+.019,.70,.103,.009,4.51,.011,[91,110,137])
  }
  for(let j=0;j<=6;j++)box(iron,0,-1.51+j*.742,.041,12.14,j%3?.036:.082,.11,ink)
  box(wood,0,-1.514,.117,12.4,.103,.492,[137,92,57])
  // Large pressed sleeves composed of cut-paper circles and overprinted bands.
  function sleeve(x,y,z,r,k){
    const a=colors[(k*3+2)%8],b=colors[(k*3+5)%8],c=colors[(k*3+4)%8]
    const disk=(u,v,d,t,g)=>disc(art,x+r*u,y+r*v,z+d*.005,r*t,g,36)
    const mark=(u,v,d,w,h,g)=>plate(art,x+r*u,y+r*v,z+d*.005,r*w,r*h,g)
    box(art,x,y,z-.024,r,r,.048,a)
    switch(k%5){
      case 0:
        disk(-.068,.055,1,.363,b)
        for(let j=0;j<9;j++)mark(.07,-.05-.038*j,2,.86-.022*j,.018,c)
        disk(.183,-.174,3,.15,ink)
        break
      case 1:
        for(let j=0;j<6;j++)disk(-.093+j*.033,.03,1+j,.356-j*.048,j%2?c:b)
        disk(.15,.19,7,.078,ink)
        break
      case 2:
        for(let j=0;j<8;j++)mark((j-3.5)*.098,.104*sin(j*1.17),1,.058,.481+.185*cos(j),j<3?c:b)
        disk(.147,.225,2,.118,ink)
        break
      case 3:
        disk(0,0,1,.39,b)
        disk(-.115,.115,2,.216,c)
        mark(.171,-.129,3,.476,.42,ink)
        disk(.171,-.129,4,.147,a)
        break
      case 4:
        for(let j=0;j<3;j++){
          disk(-.183*j+.186,.14*j-.14,1+j,.21,j===1?ink:b)
          mark(.186-.183*j,.124+.088*j,4+j,.028,.511-j*.127,c)
        }
        break
    }
    mark(-.288,-.433,8,.289,.018,c)
    mark(.388,-.433,8,.087,.018,c)
  }
  // Recessed listening library. Vary each jacket's lean as a group, leaving
  // a wedge of shadow above each run. Ash edging catches the shelf lights.
  function library(x,z,w,bays,rows,bottom,display=false){
    const pitch=w/bays,h=rows*.66
    box(wood,x,bottom+h/2,z-.276,w,h,.18,[29,16,10])
    box(wood,x,floor+.039,z,w,.078,.467,[59,30,18])
    for(let i=0;i<=bays;i++)box(wood,x-w/2+i*pitch,bottom+h/2,z,.057,h,.51,oak)
    for(let j=0;j<=rows;j++){
      const y=bottom+j*.66
      box(wood,x,y,z,w+.12,.057,.56,[141,81,41])
      plate(wood,x,y+.019,z+.283,w+.12,.009,[205,127,66])
      if(j===rows)break
      for(let i=0;i<bays;i++){
        const X=x-w/2+(i+.5)*pitch
        if(display&&j>=rows-2){
          sleeve(X,y+.333,z+.158,.57,i+j*bays)
          box(wood,X,y+.062,z+.206,pitch-.08,.051,.044,gold)
          continue
        }
        const count=Math.floor(pitch*24),dx=(pitch-.153)/count,lean=(rand()-.5)*.176
        for(let k=0;k<count;k++){
          const l=X+(k-count/2)*dx-lean*.5,Y=y+.551+rand()*.076,Z=z+.112+rand()*.061
          const c=tone(pick([...colors,[172,149,125],[127,95,67],ink,ink]),.48+rand()*.59)
          // The jacket runs from the back of the bay to the spine. Share
          // the inner four corners, keeping hard normals along the top lip.
          const profile=[[0,.31],[.37,1.13],[1,.58]]
          const m=records.points.length
          for(const [t,falloff] of profile)for(let e=0;e<=1;e++){
            records.point(pos([l+dx*.908*e+lean*t,y+.029+(Y-y-.029)*t,Z]),
              tone(c,falloff*(e?1:.82)),rot([0,0,1]))
          }
          records.indices.push(m,m+1,m+2,m+1,m+3,m+2,m+2,m+3,m+4,m+3,m+5,m+4)
          for(let e=0;e<=1;e++){
            const x=l+dx*.908*e
            quad(records,[[x,y+.029,Z],[x,y+.029,z-.188],[x+lean,Y,z-.188],[x+lean,Y,Z]],
              [tone(c,.44),tone(c,.12),tone(c,.16),tone(c,.67)],[2*e-1,0,0])
          }
          quad(records,[[l+lean,Y,Z],[l+lean+dx*.908,Y,Z],[l+lean+dx*.908,Y,z-.188],[l+lean,Y,z-.188]],
            [tone(c,.65),tone(c,.77),tone(c,.12),tone(c,.14)],[0,1,0])
          const tag=.16+rand()*.24
          const tagX=t=>l+dx*.453+lean*(t-.029)/(Y-y-.029)
          const h=.021+rand()*.049
          quad(records,[[tagX(tag)-.33*dx,y+tag,Z+.003],[tagX(tag)+.33*dx,y+tag,Z+.003],
            [tagX(tag+h)+.33*dx,y+tag+h,Z+.003],[tagX(tag+h)-.33*dx,y+tag+h,Z+.003]],pick([ink,lamp]))
        }
      }
    }
  }
  function speaker(x,z,h){
    const y=floor+h/2
    box(wood,x,y,z-.37,.86,h,.74,[85,46,28])
    box(wood,x,y,z,.78,h-.088,.061,ink)
    for(const [size,dy] of [[.315,.48],[.275,1.17],[.134,1.73]]){
      if(dy+size>h)continue
      turner(iron,[x,floor+dy,z+.037],[x,floor+dy,z+.137],
        [[0,size],[.71,size*.98,1.91],[.9,size*.931],[.94,size*.85,.38],[.19,size*.42],[.27,size*.291,1.3],[1,0,.55]],[51,52,55],32)
      if(size<.2)disc(wood,x,floor+dy,z+.141,.063,gold)
    }
    plate(wood,x,floor+.092,z+.04,.129,.026,gold)
  }
  function pendant(x,y,z,r){
    pipe(iron,[x,3.51,z],[x,y,z],.011,ink)
    turner(iron,[x,y,z],[x,y+r*1.37,z],[[0,r,1.45],[.085,r],[.11,r*.967],[.51,r*.87],[.697,r*.66],[.80,r*.291],[1,r*.22]],gold,24)
    turner(lights,[x,y-r*.446,z],[x,y+.009,z],[[0,0],[.09,r*.358],[.65,r*.834],[1,r*.96]],lamp,24)
  }
  face(0,-2.85)
  masonry(-5.8,-3.54)
  masonry(3.54,5.8)
  masonry(-3.54,3.54,2.58)
  box(timber,0,.213,-.085,7.24,4.906,.195,ink)
  for(let j=-48;j<=48;j++){
    const x=j*.074
    const c=tone([82,48,30],(.79+.37*rand())*(.93+.37*cos(x*3.93)))
    box(timber,x,.229,.057,.057,4.94,.151,c)
  }
  // A braced monitor support wall, deep enough to accept both layout mounts.
  box(wood,0,.186,1.03,7.52,4.85,1.33,[26,23,23])
  for(let j=0;j<32;j++)for(let k=0;k<16;k++){
    const x=-3.744+j*.234,y=-2.225+k*.301
    function cloth(u,v){
      const spot=glow((v-2.133)/.871)*(.73+.53*cos(u*3.93))
      return add([24,23,25],tone([74,41,12],spot))
    }
    quad(wood,[[x,y,1.699],[x+.234,y,1.699],[x+.234,y+.301,1.699],[x,y+.301,1.699]],
      [cloth(x,y),cloth(x+.234,y),cloth(x+.234,y+.301),cloth(x,y+.301)])
  }
  for(const y of [-2.08,2.548])box(iron,0,y,1.715,7.54,.046,.089,gold)
  for(let i=-4;i<=4;i++){
    const x=i*.841
    for(const [y,h] of [[2.04,.924],[-1.723,.577]])
      box(wood,x,y,1.704,.013,h,.011,[37,27,21])
  }
  library(4.636,.427,2.113,3,6,floor+.058)
  for(const [x,y,z,r] of [[4.83,1.821,2.51,.293],[5.31,2.181,2.84,.199],[5.371,1.43,2.58,.159]])pendant(x,y,z,r)
  // North wall. Framed print series and two full-height loudspeakers.
  face(0,10.4,2)
  masonry(-5.8,5.8)
  library(0,.406,6.31,9,5,floor+.044,true)
  for(const sign of [-1,1]){
    speaker(sign*3.772,.92,2.139)
    library(sign*4.965,.406,1.34,2,5,floor+.049)
    pendant(sign*4.873,1.743,1.07,.318)
  }
  // Record relief with an off-centre paper label and continuous groove rings.
  const vinyl=[19,21,29]
  for(let i=-2;i<=2;i++){
    const x=i*1.36,y=2.02
    box(wood,x,y,.082,1.228,1.218,.093,ink)
    plate(wood,x,y,.14,1.153,1.143,[177,126,85])
    disc(art,x,y,.151,.529,vinyl,52)
    for(let j=0;j<5;j++){
      const r=.46-j*.045
      turner(art,[x,y,.158],[x,y,.161],[[0,r],[1,r-.011]],[65,56,54],52)
    }
    disc(art,x,y,.169,.184,colors[i+2])
    disc(art,x,y,.182,.024,ink)
  }
  // East wall. Floating triptych, upholstered benches, lit reading lamps.
  face(5.8,3.775,-1)
  masonry(-6.625,6.625)
  for(let i=-1;i<=1;i++){
    const x=i*2.89
    box(wood,x,.867,.14,2.575,2.65,.142,ink)
    plate(wood,x,.867,.223,2.475,2.55,[245,212,168])
    sleeve(x,.867,.291,2.157,5+i)
    for(const s of [-1,1])pipe(iron,[x+.63*s,2.349,0],[x+.63*s,2.349,.438],.018,gold)
    box(iron,x,2.339,.447,1.474,.073,.094,gold)
    box(lights,x,2.296,.447,1.39,.017,.08,lamp)
  }
  for(const side of [-1,1]){
    const x=side*2.106
    for(const i of [-1,1])for(const j of [.42,1.26])pipe(iron,[x+i*1.648,floor,j],[x+i*1.602,-1.84,j],.034,gold)
    box(wood,x,-1.913,.829,3.598,.159,1.187,oak)
    for(let i=-1;i<=1;i++){
      pad(x+i*1.106,-1.641,.959,1.092,.395,1.018,[142,62,34])
      pad(x+i*1.106,-1.307,.398,1.092,1.107,.379,[163,72,42],true)
    }
    for(const i of [-1,1])pad(x+i*1.73,-1.494,.84,.186,.765,1.183,[107,49,26])
    const l=4.341*side
    turner(iron,[l,floor,1.077],[l,.47,1.077],[[0,.35],[.034,.346],[.049,.032],[1,.032]],gold,20)
    turner(lights,[l,-.043,1.077],[l,.598,1.077],[[0,.446,.91],[.52,.388],[1,.302,.75]],lamp,26)
  }

  // Soft furnishings. The end rolls and piping are part of each cushion's
  // radial profile, leaving a narrow line of contact shade at every seam.
  function pad(x,y,z,w,h,d,c,back=false){
    const ax=back?[x,y,z-d*.5]:[x,y-h*.5,z]
    const bx=back?[x,y,z+d*.5]:[x,y+h*.5,z]
    const rows=[[0,.884,.58],[.073,.967,.78],[.17,.989,.98],[.21,.997,1.28],
      [.247,.991,1],[.747,.991,1.05],[.791,.997,1.32],[.83,.989,1.07],
      [.925,.969,1],[.99,.876,.96],[1,.53,1],[1,.003,1]]
    const n=32,H=back?h:d
    for(const [j,[t,s,shade]] of rows.entries()){
      const k=decor.points.length,base=blend(ax,bx,t)
      for(let i=0;i<n;i++){
        const a=turn*i/n,A=cos(a),B=sin(a)
        const shape=b=>Math.sign(b)*abs(b)**.281
        const X=w*.5*s*shape(A),Y=H*.5*s*shape(B)
        const end=t>.845?min(1,(t-.83)*8):t<.16?-1:0
        const lateral=unit([Math.sign(A)*abs(A)**1.72,Math.sign(B)*abs(B)**1.72,0])
        const [u,v]=tone(lateral,1-abs(end))
        const normal=unit(back?[u,v,end]:[u,end,-v])
        const falloff=(.86+.14*(back?shape(B):.5-B*.5))*(.96+.06*rand())
        decor.point(pos(add(base,back?[X,Y,0]:[X,0,-Y])),tone(c,falloff*shade),rot(normal))
        const p=k+i,q=k+(i+1)%n
        if(j)decor.indices.push(p-n,q-n,p,q-n,q,p)
      }
    }
  }
  // Split trunks with tapering boughs and folded leaves. The plant at the
  // steel window takes a cool highlight along the outer edge of its crown.
  const botany=make('conservatory',.44,.02)
  function ficus(x,y,z,s,count){
    const P=(u,v,w)=>[x+s*u,y+s*v,z+s*w]
    const ceramic=[166,126,92]
    turner(botany,P(0,0,0),P(0,.732,0),
      [[0,.318,.43],[.037,.342,.68],[.095,.366,.85],[.804,.452],[.92,.438],[.956,.441,.61],[.968,.453],[1,.455,1.23],[1,.395],[.92,.391,.45],[.91,0,.13]],ceramic,30)
    for(let i=0;i<7;i++)pipe(botany,P(0,.162+i*.059,0),P(0,.174+i*.059,0),s*(.384+.0097*i),tone(ceramic,.86),30)
    const trunk=[P(0,.67,0),P(.046,.957,.005),P(-.051,1.353,.048),P(.042,1.608,0),P(.067,2.14,-.043),P(-.079,2.61,.083),P(-.052,2.938,.103)]
    for(let i=1;i<trunk.length;i++){
      const r=.062-i*.007
      turner(botany,trunk[i-1],trunk[i],[[0,s*(r+.012),.61],[1,s*r]],[102,66,37],9)
    }
    for(let j=0;j<count;j++){
      const a=2.4*j,step=2+Math.floor(j/count*4)
      const len=(.5+.31*rand())*(step==5?.57:1)
      const A=trunk[step],D=add(A,tone([len*cos(a),.18+.64*rand(),len*sin(a)],s)),B=blend(A,D,.42)
      B[1]-=.084*s
      pipe(botany,A,B,.019*s,[96,55,31],6)
      pipe(botany,B,D,.009*s,[96,60,36],6)
      for(let k=0;k<15;k++){
        const t=rand(),theta=a+2.41*k,l=s*(.134+.146*rand()),w=l*(.145+.129*rand())
        const root=blend(B,D,t),tip=add(root,tone([cos(theta),rand()*1.67-.8+.42*t,sin(theta)],l))
        const side=tone([-sin(theta),0,cos(theta)],w)
        const center=add(blend(root,tip,.57),[0,.038*s,0])
        const E=add(center,side),F=add(center,tone(side,-1))
        const ridge=add(center,[0,.028*s,0])
        const color=tone(pick([[77,103,48],[94,120,46],[42,87,48],[76,119,67],[101,147,79]]),.63+.56*rand()+.34*t)
        const n=unit([cos(theta),.75,sin(theta)])
        const idx=botany.points.length
        for(const [v,g] of [[root,.36],[E,.83],[ridge,1.24],[tip,1.11],[F,.68]])
          botany.point(pos(v),tone(color,g),rot(n))
        botany.indices.push(idx,idx+1,idx+2,idx+1,idx+3,idx+2,idx+2,idx+3,idx+4,idx,idx+2,idx+4)
      }
    }
  }
  face(-5.8,3.775,1)
  ficus(5.328,floor,.89,1.11,38)
  ficus(-4.726,floor,.817,.868,25)
  function chair(x,c){
    for(const sign of [-1,1]){
      const u=x+sign*.606
      for(const dir of [-1,1])pipe(wood,[u+.05*sign,floor,.88+.556*dir],[u,-1.384,.914+.346*dir],.037,[121,61,30],12)
      box(wood,u,-1.346,.878,.127,.073,1.141,[135,75,39])
      box(wood,u,-1.307,.878,.108,.011,1.105,[199,113,59])
      pipe(iron,[u+sign*.037,-1.434,1.291],[u+sign*.066,-1.434,1.291],.028,gold)
    }
    box(wood,x,-1.748,.837,1.32,.118,1.047,oak)
    pad(x,-1.547,.949,1.104,.337,1.044,c)
    pad(x,-1.229,.403,1.197,1.05,.372,tone(c,1.14),true)
  }
  chair(3.272,[153,65,21])
  chair(-2.683,[30,93,87])
  // Low reading table with turned brass stretcher and a folio of prints.
  turner(iron,[1.761,floor,1],[1.761,-1.438,1],[[0,.472,.5],[.06,.466],[.1,.084],[.97,.054],[1,.291]],gold,24)
  turner(wood,[1.761,-1.478,1],[1.761,-1.38,1],[[0,.624],[.66,.619],[.84,.61,1.37],[1,0]],[157,82,33],32)
  for(let i=0;i<3;i++){
    const x=1.795+.025*cos(i*4),Y=-1.343+.077*i
    box(decor,x,Y,1,.596,.075,.465,colors[i])
    plate(decor,x,Y,1.235,.577,.051,[211,177,135])
  }
  turner(lights,[1.499,-1.377,.657],[1.499,-.995,.657],[[0,.127],[.16,.215,.72],[.51,.236],[.89,.184],[1,.113,1.23],[1,0]],lamp,20)
  turner(iron,[1.499,-1.016,.657],[1.499,-.964,.657],[[0,.139],[1,.139],[1,0]],gold,20)
  // Train the crown away from the projecting cast-iron window catches.
  for(const {p} of botany.points){
    if(p[0]<-5.42)p[0]=-5.42+.219*Math.tanh((p[0]+5.42)/.219)
  }
  return parts
}
