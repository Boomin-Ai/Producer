// Construction primitives shared by the Switchyard field and its players.
// All dimensions are metres. Lettering and stripes are actual in-world geometry.
export const range = (n, fn) => Array.from({length:n}, (_,i)=>fn(i))
export const tau = 2*Math.PI
export const group = (position,children,rotation=[0,0,0]) => ({type:'group',position,children,rotation})
export const box = (position,size,material,rotation=[0,0,0],bevel=0) =>
  ({type:'box',position,size,material,rotation,...bevel && {bevel,segments:1}})
export const oval = (position,scale,material,segments=8,rings=5,rotation=[0,0,0]) =>
  ({type:'sphere',position,scale,material,segments,rings,rotation})
export const pipe = (path,radius,material,segments=6,caps=false) =>
  ({type:'tube',path,radius,material,segments,caps})
export const cyl = (position,radius,height,material,segments=12,rotation=[0,0,0]) =>
  ({type:'cylinder',position,radius,height,material,segments,rotation})
export const mesh = (material='#ffffff') =>
  ({type:'mesh',material,vertices:[],indices:[],colors:[]})
export const shade = (c,k) => '#'+c.slice(1).match(/../g).map(v=>
  Math.max(0,Math.min(255,Math.round(parseInt(v,16)*k))).toString(16).padStart(2,'0')).join('')
export function randomSource(seed){
  return ()=>((seed=(Math.imul(1664525,seed)+1013904223)>>>0)/4294967296)
}
export function quad(m,a,b,c,d,color){
  const k=m.vertices.length
  m.vertices.push(a,b,c,d)
  m.colors.push(color,color,color,color)
  m.indices.push(k,k+1,k+2,k+2,k+3,k)
}

// Consecutive sections have matching samples. Share vertices to keep curved
// surfaces smooth. Optional caps are separate, with sharp transitions.
export function shell(rows,n,sample,material='#ffffff',caps=true){
  const m=mesh(material)
  for(const [j,row] of rows.entries())for(let i=0;i<n;i++){
    const [p,c]=sample(row,tau*i/n,i,j)
    const k=m.vertices.length,l=i===n-1?k-n+1:k+1
    m.vertices.push(p)
    m.colors.push(c)
    if(j)m.indices.push(k-n,l-n,l,k-n,l,k)
  }
  if(caps)for(const top of [false,true]){
    const start=top?n*(rows.length-1):0,k=m.vertices.length
    m.vertices.push(...m.vertices.slice(start,start+n))
    m.colors.push(...m.colors.slice(start,start+n))
    for(let i=1;i<n-1;i++){
      if(top)m.indices.push(k,k+i,k+i+1)
      else m.indices.push(k,k+i+1,k+i)
    }
  }
  return m
}

// A slanted sports stencil. Adjacent ink cells form a run of solid paint.
const alphabet={
  A:[14,27,27,31,27,27,27],B:[30,27,27,30,27,27,30],
  C:[15,24,24,24,24,24,15],D:[30,27,27,27,27,27,30],
  E:[31,24,24,30,24,24,31],F:[31,24,24,30,24,24,24],
  H:[27,27,27,31,27,27,27],I:[31,14,14,14,14,14,31],
  L:[24,24,24,24,24,24,31],M:[17,27,31,31,21,17,17],
  O:[14,27,27,27,27,27,14],R:[30,27,27,30,28,30,27],
  S:[15,24,24,14,3,3,30],T:[31,14,14,14,14,14,14],
  W:[17,17,21,31,31,27,17],Y:[27,27,27,14,14,14,14],
  0:[14,27,27,27,27,27,14],1:[6,14,6,6,6,6,15],
  2:[30,3,3,14,24,24,31],3:[30,3,3,14,3,3,30],
  4:[27,27,27,31,3,3,3],5:[31,24,24,30,3,3,30]
}
export function lettering(word,height,color,position,rotation=[0,0,0],material){
  const m=mesh(material),u=height/7
  for(const [index,char] of [...word].entries()){
    if(char===' ')continue
    const rows=alphabet[char]
    const point=(i,j)=>[(index*6-(word.length*6-1)/2+i+(3.5-j)*.17)*u,(3.5-j)*u,0]
    for(let j=0;j<7;){
      let last=j+1
      while(rows[last]===rows[j])last++
      for(let i=0;i<5;){
        if(!(rows[j]&(16>>i))){i++;continue}
        const at=i++
        while(i<5 && (rows[j]&(16>>i)))i++
        quad(m,point(at,last),point(i,last),point(i,j),point(at,j),color)
      }
      j=last
    }
  }
  return {...m,position,rotation}
}

// Three offset rails form the field crest, repeated in vinyl on the bunkers.
export function chevrons(height,color,position,rotation=[0,0,0],material){
  const m=mesh(material)
  for(let i=-1;i<=1;i++){
    const x=i*.39
    const p=(a,b)=>[(x+a)*height,b*height,0]
    for(const s of [-1,1]){
      const points=[p(-.03,0),p(.24,0),p(-.055,.5*s),p(-.32,.5*s)]
      quad(m,...(s===1?points:points.reverse()),color)
    }
  }
  return {...m,position,rotation}
}
