// A static district is an indexed series of independently loadable clips.
// The first 16 KiB is the only data required for initial visibility checks.
import {digest} from './landscape.mjs'
const page=16384
export function packDistrict(src) {
  const v=src.readUInt32LE(), n=src.readUInt32LE(4)
  if(v<3||v>65535||!n||n>300000||n%3||src.readUInt32LE(8)!==1||src.length!==16+4*n+20*v)
    throw Error('Districts require single-pose meshes')
  const colors=16+4*n, pose=colors+4*v, index=Buffer.alloc(page), blocks=[index]
  let size=page,count=0
  index.write('PWS1')
  for(let start=0;start<n;start+=6144){
    const len=Math.min(6144,n-start), map=new Map(), order=[], ids=[]
    const lo=[32767,32767,32767],hi=[-32768,-32768,-32768]
    for(let k=0;k<len;k++){
      const j=src.readUInt32LE(16+(start+k)*4)
      if(j>=v) throw Error('Invalid district index')
      if(!map.has(j)){
        map.set(j,order.length);order.push(j)
        const at=pose+j*16
        if(src.readInt16LE(at+6)>=9)throw Error('Keep lamps and mirrors in the resident scene')
        for(let axis=0;axis<3;axis++){
          const x=src.readInt16LE(at+axis*2)
          lo[axis]=Math.min(lo[axis],x);hi[axis]=Math.max(hi[axis],x)
        }
      }
      ids.push(map.get(j))
    }
    const data=Buffer.alloc(page*Math.ceil((16+len*4+order.length*20)/page))
    ;[order.length,len,1,30].forEach((v,i)=>data.writeUInt32LE(v,4*i))
    ids.forEach((v,i)=>data.writeUInt32LE(v,16+4*i))
    const rgb=16+len*4, pos=rgb+order.length*4
    order.forEach((j,i)=>{
      src.copy(data,rgb+i*4,colors+4*j,colors+4*j+4)
      src.copy(data,pos+i*16,pose+16*j,pose+16*j+16)
    })
    const a=16+count++*64
    ;[size,data.length,len,order.length].forEach((v,i)=>index.writeUInt32LE(v,a+4*i))
    ;[...lo,...hi].forEach((v,i)=>index.writeInt16LE(v,a+16+2*i))
    Buffer.from(digest(data),'hex').copy(index,a+32)
    blocks.push(data);size+=data.length
  }
  index.writeUInt32LE(count,4);index.writeUInt32LE(size,8)
  const bytes=Buffer.concat(blocks)
  return {bytes,mesh:{streamClip:{digest:digest(bytes),directory:digest(index)}},pages:count,triangles:n/3}
}
