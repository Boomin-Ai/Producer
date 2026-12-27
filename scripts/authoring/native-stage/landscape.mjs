// Deterministic author-time mesh builder. One metre per world unit. The
// runtime reuses indexed, quantized vertex buffers for the entire show.
import {conifer} from './vegetation.mjs'
import { createHash } from 'node:crypto'
import { crc32, deflateSync } from 'node:zlib'
const clamp = t=>Math.max(0,Math.min(1,t))
const ease = t=>(t=clamp(t),t*t*(3-2*t))
const mix = (a,b,t)=>a+(b-a)*t
const unit = v=>{const q=Math.hypot(...v)||1;return v.map(x=>x/q)}
const normal = ([x,y,z],[a,b,c],[u,v,w])=>
  unit([(b-y)*(w-z)-(c-z)*(v-y),(c-z)*(u-x)-(a-x)*(w-z),(a-x)*(v-y)-(b-y)*(u-x)])
function hash(x,z){
  let t=Math.imul(x,736891)^Math.imul(z,15485863)
  t=Math.imul(t^(t>>>16),0x45d9f3b)
  t=Math.imul(t^(t>>>16),0x45d9f3b)
  return ((t^(t>>>16))>>>0)/4294967296
}
function noise(x,z){
  const a=Math.floor(x),b=Math.floor(z),s=ease(x-a),t=ease(z-b)
  return mix(mix(hash(a,b),hash(a+1,b),s),mix(hash(a,b+1),hash(a+1,b+1),s),t)
}
export const digest=bytes=>createHash('sha256').update(bytes).digest('hex')
export class Tile {
  constructor(id,center,scale){
    this.id=id;this.center=center;this.scale=scale
    this.points=[];this.indices=[]
  }
  point(p,c,n){
    const index=this.points.length
    this.points.push({p,c,n})
    return index
  }
  tri(a,b,c,color,n=normal(a,b,c)){
    this.indices.push(...[a,b,c].map(p=>this.point(p,color,n)))
  }
  quad(a,b,c,d,color,n=normal(a,b,c)){
    const [i,j,k,l]=[a,b,c,d].map(p=>this.point(p,color,n))
    this.indices.push(i,j,k,i,k,l)
  }
  box([x,y,z],[w,h,d],color){
    const p=i=>[x+(i&1?w:-w)*.5,y+(i&2?h:-h)*.5,z+(i&4?d:-d)*.5]
    for(const face of [[0,2,3,1],[4,5,7,6],[0,4,6,2],[1,3,7,5],[2,6,7,3],[0,1,5,4]])
      this.quad(...face.map(p),color)
  }
  encode(){
    const v=this.points.length,n=this.indices.length
    if(v<3||v>65535||n<3||n>300000||n%3)throw Error('Mesh budget: '+this.id+' '+v+'/'+n)
    const bytes=Buffer.alloc(16+n*4+v*20)
    ;[v,n,1,30].forEach((x,i)=>bytes.writeUInt32LE(x,i*4))
    this.indices.forEach((x,i)=>bytes.writeUInt32LE(x,16+i*4))
    this.points.forEach(({p,c,n:dir},i)=>{
      const start=16+n*4+i*4,pose=start+v*4+i*12
      for(let j=0;j<3;j++){
        const val=Math.round((p[j]-this.center[j])*8192/this.scale)
        if(!Number.isFinite(val)||Math.abs(val)>32767||!Number.isFinite(dir[j])||!Number.isFinite(c[j]))
          throw Error('Vertex outside '+this.id+' '+[p,c,dir])
        bytes[start+j]=Math.round(clamp(c[j]/255)*255)
        bytes.writeInt16LE(val,pose+j*2)
        bytes.writeInt16LE(Math.round(dir[j]*32766),pose+8+j*2)
      }
      bytes[start+3]=255
    })
    return bytes
  }
}

export const tileResolution=52
const side=6
const height=(x,z)=>{
  const bend=100*(noise(x/380,z/380)-.5)
  const dist=Math.abs(x+bend+Math.sin(z/238)*50)
  const ridge=ease((dist-90)/810)
  const wall=ease((Math.abs(z)-705)/330)*(.18+.82*ease(Math.abs(x)/490))
  const flank=Math.max(ridge,wall)
  let sum=0,amp=1
  for(let i=0,size=293;i<7;i++,size*=.49,amp*=.53){
    const v=noise((x+bend)/size+42+i*9,z/size+i*3)
    sum+=amp*Math.pow(1-Math.abs(2*v-1),2)
  }
  const low=42+ease((z+390)/245)*34+ease((z-80)/740)*65
  const ledge=noise((x+.36*z)/42,z/110)
  const slope=low+(9+248*flank+37*ease(dist/300))*sum+flank*(100+57*ledge)
    +ease(dist/360)*8*(noise(x/8,z/11)-.5)
  const basin=Math.hypot(x/344,(z+585)/325)+.22*(noise(x/130,z/162)-.5)
  const h=mix(34+basin*9,slope,ease((basin-.72)/.63))
  const ceiling=37+Math.max(0,z+130)*.203
  // Close the basin behind the target, leaving the launch corridor open.
  const rear=ease((-z-815)/194)*(56+55*sum+44*noise(x/90,z/112))
  const bank=ease((z+337)/103)*(25+10*noise(x/67,z/71))*ease((-z-100)/82)
  return Math.min(690,Math.max(rear,mix(Math.min(h,ceiling)+bank,h,ease((Math.abs(x)-65)/167))))
}

export function terrain(add,{treeLine=300,detailed=false,density=detailed?.117:.194,seed=0,detailRadius=310}={}){
  if(![treeLine,density,seed,detailRadius].every(Number.isFinite)||density<0||density>1||detailRadius<0)
    throw RangeError('Invalid terrain parameters')
  const res=detailed?86:tileResolution,total=side*res,step=2000/total,span=total+1
  const grid=new Float32Array(span*span)
  const sample=(x,z)=>grid[Math.max(0,Math.min(total,z))*span+Math.max(0,Math.min(total,x))]
  const coord=i=>step*i-1000
  for(let j=0;j<span;j++)for(let i=0;i<span;i++)grid[j*span+i]=height(coord(i),coord(j))
  // Bake once across the complete ground grid, including shared edge vertices.
  const canopy=new Float32Array(grid.length),ground=[]
  let trees=0
  for(let row=0;row<side;row++)for(let col=0;col<side;col++){
    const tile=add('ridge-'+col+'-'+row,[coord((col+.5)*res),260,coord((row+.5)*res)],128)
    const stride=res+1
    ground.push({tile,row,col})
    const pines=[],tufts=[],outcrops=[]
    for(let j=0;j<=res;j++)for(let i=0;i<=res;i++){
      const u=col*res+i,v=row*res+j,x=coord(u),z=coord(v),y=sample(u,v)
      const n=unit([sample(u-1,v)-sample(u+1,v),2*step,sample(u,v-1)-sample(u,v+1)])
      const moss=noise(x/89,z/95), grain=hash(u,v)
      const cliffs=ease((.91-n[1])*4+.1*grain)
      const snow=ease((y-285+76*moss+48*grain)/86)*ease((n[1]-.16)*3.7)
      const meadow=noise(x/22,z/22)
      const dry=ease((noise(x/48,z/71)+.18*grain-.39)*3)
      const grass=[54+49*moss+26*meadow+44*dry,69+60*moss+30*meadow+18*dry,26+30*meadow+13*dry]
      const strata=noise((x+z)/36,(y+.14*x-.16*z)/9)
      const fracture=26*noise((x+.25*z)/7,y/19)+32*strata+60*grain
      const rock=[47+fracture,46+.97*fracture,48+.91*fracture]
      const scree=ease((noise(x/36,z/33)+.4*grain+n[1]*-.4-.47)*5)
      const stone=Math.max(cliffs,scree,ease((62-y)/6))
      const concavity=(sample(u-2,v)+sample(u+2,v)+sample(u,v-2)+sample(u,v+2)-4*y)/step
      let shade=1
      for(let d=2;d<100;d+=d<12?2:5){
        const horizon=sample(u-d,v-Math.round(.55*d))-y-.77*d*step
        if(horizon>0)shade=Math.min(shade,1-.67*ease(horizon/17))
      }
      const cloud=.68+.32*ease((noise(x/310,z/255)-.19)*2.5)
      const value=(.71+.43*grain)*shade*(1-.38*ease(concavity/2))*cloud
      const color=grass.map((g,c)=>mix(mix(g,rock[c],stone),[238,246,255][c],snow)*value)
      tile.point([x,y,z],color,n)
      if(i*j>0){
        const a=i+j*stride
        tile.indices.push(a-stride-1,a-1,a,a-stride-1,a,a-stride)
      }
      if(i<res&&j<res&&y>54&&y<500&&Math.abs(x)>66&&stone>.63&&
         hash(u+99,v)<(detailed?.12:.045)&&outcrops.length<310){
        outcrops.push([x,y,z,color,grain])
      }
      if(i<res&&j<res&&Math.abs(x)<(detailed?290:175)&&y>61&&n[1]>.88&&stone<.38&&grain>(detailed?.45:.68)){
        tufts.push([x,y,z,color,grain])
      }
      if(i<res&&j<res&&y>59&&y<treeLine&&n[1]>.83&&Math.abs(x)>58&&
        hash(u+62+seed,v+9)<density*ease((moss-.21)*2.1)){
        const h=7+grain*14
        const reach=Math.ceil(2*h/step)
        for(let dz=-1;dz<=reach;dz++)for(let dx=-1;dx<=reach;dx++){
          if(u+dx<0||u+dx>total||v+dz<0||v+dz>total)continue
          const k=(v+dz)*span+u+dx
          // Height where a ray from the ground toward the sun meets the trunk.
          const distance=(.8*dx+.45*dz)*step/(.8**2+.45**2)
          const t=(grid[k]-y+.66*distance)/h
          if(distance<0||t<0||t>1)continue
          const lateral=Math.abs(.45*dx-.8*dz)*step/Math.hypot(.8,.45)
          const width=h*.19*(1-t)+step*.72
          canopy[k]=Math.max(canopy[k],.52*ease(1-lateral/width)*(1-ease(t)))
        }
        pines.push([x,y-.7,z,grain,shade])
      }
    }
    // Broken scree and tilted rock shelves interrupt the smooth height field.
    for(const [x,y,z,c,g] of outcrops){
      const width=1.1+g*g*5.3
      const base=tile.points.length
      for(let k=0;k<5;k++){
        const angle=g*38+k*Math.PI*.4
        const r=width*(.62+.55*hash(k,x+z))
        const dx=r*Math.cos(angle),dz=r*Math.sin(angle)
        const p=[x+dx,y+width*(.12+.39*hash(z,k))+.23*dx,z+dz]
        tile.point(p,c.map(v=>v*(.63+.66*hash(k,z))),unit([dx,.54*r,dz]))
        tile.point([x+dx*1.28,y-width,z+dz*1.28],c.map(v=>v*.39),unit([dx,.1,dz]))
      }
      const peak=tile.point([x,y+width*.68,z],c.map(v=>v*1.07),[-.25,.95,.1])
      for(let k=0;k<5;k++){
        const a=base+2*k,b=base+2*((k+1)%5)
        tile.indices.push(peak,b,a,a,b,b+1,a,b+1,a+1)
      }
    }
    // Crossed, leaning clumps break the meadow silhouette along the flume.
    for(const [x,y,z,c,g] of tufts){
      const h=.55+g*.66
      for(let k=0;k<(detailed?3:2);k++){
        const a=g*111+k*2.1,dx=.56*Math.cos(a),dz=.56*Math.sin(a)
        const base=c.map(v=>v*.56)
        const i=tile.point([x-dx,y-.29,z-dz],base,[0,1,0])
        tile.point([x+dx,y-.29,z+dz],base,[0,1,0])
        tile.point([x+.4+dz,y+h*(1-k*.18),z-dx],c.map(v=>v*1.32),[0,1,0])
        tile.indices.push(i,i+1,i+2)
      }
    }
    for(const [x,y,z,grain,shade] of pines){
      const h=7+grain*14
      const near=Math.abs(x)<detailRadius
      const tint=noise(x/41,z/35)
      conifer(tile,{base:[x,y,z],height:h,seed:grain,
        color:[19+34*tint,49+53*tint,36+13*tint].map(c=>c*shade),
        tiers:detailed?(near?6:4):(near?4:2),branches:detailed?(near?7:5):(near?4:3)})
      trees++
    }
  }
  for(const {tile,row,col} of ground){
    for(let j=0;j<=res;j++)for(let i=0;i<=res;i++){
      const shadow=canopy[(row*res+j)*span+col*res+i]
      if(!shadow)continue
      const point=tile.points[j*(res+1)+i]
      point.c=point.c.map((v,k)=>v*(1-shadow*[1,.92,.71][k]))
    }
  }
  return trees
}

// Red stores periodic cloud noise, green bathymetry, blue the lake horizon.
export function cloudMap(){
  const size=256,buf=Buffer.alloc(size*(3*size+1))
  // Store skyline elevation (sine) and range in adjacent rows. Duplicate
  // the wrap sample so linear filtering stays continuous at the azimuth seam.
  const horizon=Array.from({length:size},(_,i)=>{
    const angle=(i/(size-1)-.5)*2*Math.PI
    let elevation=0,range=0
    for(let d=90;d<=2000;d+=6){
      const x=Math.sin(angle)*d,z=Math.cos(angle)*d-585
      if(Math.max(Math.abs(x),Math.abs(z))>1000)break
      const dy=height(x,z)-55
      const sine=dy/Math.hypot(dy,d)
      if(sine>elevation){elevation=sine;range=d}
    }
    return [elevation,range/2000]
  })
  for(let z=0;z<size;z++)for(let x=0;x<size;x++){
    let c=0
    for(let f=4;f<=128;f*=2){
      const a=x/size*f,b=z/size*f
      const u=a|0,v=b|0,p=ease(a-u),q=ease(b-v)
      const n=(i,j)=>hash((u+i)%f,(v+j)%f)
      c+=mix(mix(n(0,0),n(1,0),p),mix(n(0,1),n(1,1),p),q)*2/f
    }
    const pos=z*(size*3+1)+1+x*3
    buf[pos+2]=Math.round(horizon[x][z<128?0:1]*255)
    buf[pos]=c*255;buf[pos+1]=Math.round(255*clamp((55-height((x/size-.5)*826,(z/size-.5)*735-582.5))/21))
  }
  return pngRGB(size,size,buf)
}

// Static equirectangular lighting probe at mid-course. Project each azimuth
// over the height field once, then shade the sky, cliff and road bands.
export function alpineProbe(){
  const w=512,h=w/2,buffer=Buffer.alloc((3*w+1)*h)
  for(let i=0;i<w;i++){
    const theta=((i+.5)/w-.5)*Math.PI*2
    const x=Math.sin(theta),z=Math.cos(theta)
    let crest=-1
    for(let r=30;r<1480;r+=8){
      if(Math.max(Math.abs(x*r),Math.abs(z*r))>1000)break
      crest=Math.max(crest,Math.atan2(height(r*x,r*z)-144,r))
    }
    for(let j=0;j<h;j++){
      const a=(.5-(j+.5)/h)*Math.PI
      const sun=Math.max(0,(.66*Math.sin(a)-(.8*x+.45*z)*Math.cos(a))/1.13)
      const grain=noise(i/13,j/10)*.6+noise(i/3,j/4)*.4
      const sky=[215,230,246].map((v,k)=>mix(v,[57,102,156][k],ease(a)) + 180*sun**64)
      const rock=[75,87,94].map(v=>v*(grain+.22)*(1+.35*x))
      const road=Math.abs(x/Math.min(-.001,Math.tan(a)))
      const color=a<-.1&&road<2 ? (road>1.8?[215,209,191]:[86,81,72]) : a>crest?sky:rock
      color.forEach((v,k)=>buffer[j*(3*w+1)+1+3*i+k]=Math.min(255,v))
    }
  }
  return pngRGB(w,h,buffer)
}
export function pngRGB(width,height,buf){
  const word=n=>{const b=Buffer.alloc(4);b.writeUInt32BE(n);return b}
  function chunk(tag,data){
    const bytes=Buffer.concat([Buffer.from(tag),data])
    return Buffer.concat([word(data.length),bytes,word(crc32(bytes))])
  }
  return Buffer.concat([Buffer.from('89504e470d0a1a0a','hex'),
    chunk('IHDR',Buffer.concat([word(width),word(height),Buffer.from([8,2,0,0,0])])),
    chunk('IDAT',deflateSync(buf)),chunk('IEND',Buffer.alloc(0))])
}
