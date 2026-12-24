// Deterministic author-time mesh builder. One metre per world unit. The
// runtime reuses indexed, quantized vertex buffers for the entire show.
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

export const tileResolution=56
const side=6,res=tileResolution,total=side*res,step=2000/total,span=total+1
const height=(x,z)=>{
  const bend=100*(noise(x/380,z/380)-.5)
  const dist=Math.abs(x+bend+Math.sin(z/238)*50)
  const ridge=ease((dist-90)/810)
  const wall=ease((Math.abs(z)-698)/328)
  const flank=Math.max(ridge,wall)
  let sum=0,amp=1
  for(let i=0,size=293;i<7;i++,size*=.49,amp*=.53){
    const v=noise((x+bend)/size+42+i*9,z/size+i*3)
    sum+=amp*Math.pow(1-Math.abs(2*v-1),2)
  }
  const low=42+ease((z+390)/245)*34+ease((z-80)/740)*65
  const slope=low+(9+262*flank+42*ease(dist/300))*sum+flank*119
  const basin=Math.hypot(x/344,(z+585)/325)+.22*(noise(x/130,z/162)-.5)
  const h=mix(34+basin*9,slope,ease((basin-.72)/.63))
  const ceiling=37+Math.max(0,z+130)*.203
  // Close the basin behind the target, leaving the launch corridor open.
  const rear=ease((-z-815)/194)*(115+146*sum)
  return Math.min(690,Math.max(rear,mix(Math.min(h,ceiling),h,ease((Math.abs(x)-65)/167))))
}

export function terrain(add){
  const grid=new Float32Array(span*span)
  const sample=(x,z)=>grid[Math.max(0,Math.min(total,z))*span+Math.max(0,Math.min(total,x))]
  const coord=i=>step*i-1000
  for(let j=0;j<span;j++)for(let i=0;i<span;i++)grid[j*span+i]=height(coord(i),coord(j))
  let trees=0
  for(let row=0;row<side;row++)for(let col=0;col<side;col++){
    const tile=add('ridge-'+col+'-'+row,[coord((col+.5)*res),260,coord((row+.5)*res)],128)
    const stride=res+1
    const pines=[]
    for(let j=0;j<=res;j++)for(let i=0;i<=res;i++){
      const u=col*res+i,v=row*res+j,x=coord(u),z=coord(v),y=sample(u,v)
      const n=unit([sample(u-1,v)-sample(u+1,v),2*step,sample(u,v-1)-sample(u,v+1)])
      const moss=noise(x/89,z/95), grain=hash(u,v)
      const cliffs=ease((.91-n[1])*4+.1*grain)
      const snow=ease((y-360+72*moss+49*grain)/88)*ease((n[1]-.31)*3.3)
      const grass=[68+63*moss,103+51*moss,53+10*moss]
      const rock=[118+17*moss,114+24*moss,108+35*moss]
      let shade=1
      for(let d=2;d<100;d+=d<12?2:5){
        const horizon=sample(u-d,v-Math.round(.55*d))-y-.77*d*step
        if(horizon>0)shade=Math.min(shade,1-.49*ease(horizon/17))
      }
      const value=(.91+.15*grain)*shade
      const color=grass.map((g,c)=>mix(mix(g,rock[c],cliffs),[238,246,255][c],snow)*value)
      tile.point([x,y,z],color,n)
      if(i*j>0){
        const a=i+j*stride
        tile.indices.push(a-stride-1,a-1,a,a-stride-1,a,a-stride)
      }
      if(i<res&&j<res&&y>59&&y<290&&n[1]>.83&&Math.abs(x)>58&&
        hash(u+62,v+9)<.19*ease((moss-.21)*2.1)){
        pines.push([x,y-.7,z,grain,shade])
      }
    }
    for(const [x,y,z,grain,shade] of pines){
      const h=7+grain*14,rad=h*.178
      const green=[27+grain*24,64+grain*23,53+grain*17].map(n=>n*shade)
      for(let k=0;k<2;k++){
        const base=y+h*(.095+k*.36), r=rad*(1-.28*k)
        const tip=[x,y+h*(.75+.25*k),z]
        const f=a=>[x+r*Math.cos(a+grain),base,z+r*Math.sin(a+grain)]
        for(let edge=0;edge<5;edge++)tile.tri(f(edge*1.256637),tip,f((edge+1)*1.256637),green)
      }
      trees++
    }
  }
  return trees
}

// Small periodic red/green noise field for cloud coverage and turbulence.
export function cloudMap(){
  const size=256,buf=Buffer.alloc(size*(3*size+1))
  for(let z=0;z<size;z++)for(let x=0;x<size;x++){
    let c=0
    for(let f=4;f<=128;f*=2){
      const a=x/size*f,b=z/size*f
      const u=a|0,v=b|0,p=ease(a-u),q=ease(b-v)
      const n=(i,j)=>hash((u+i)%f,(v+j)%f)
      c+=mix(mix(n(0,0),n(1,0),p),mix(n(0,1),n(1,1),p),q)*2/f
    }
    const pos=z*(size*3+1)+1+x*3
    buf[pos]=c*255;buf[pos+1]=hash(z,x)*255
  }
  const word=n=>{const b=Buffer.alloc(4);b.writeUInt32BE(n);return b}
  function chunk(tag,data){
    const bytes=Buffer.concat([Buffer.from(tag),data])
    return Buffer.concat([word(data.length),bytes,word(crc32(bytes))])
  }
  return Buffer.concat([Buffer.from('89504e470d0a1a0a','hex'),
    chunk('IHDR',Buffer.concat([word(size),word(size),Buffer.from([8,2,0,0,0])])),
    chunk('IDAT',deflateSync(buf)),chunk('IEND',Buffer.alloc(0))])
}
