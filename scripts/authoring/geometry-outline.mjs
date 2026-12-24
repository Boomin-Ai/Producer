// Geometry is resolved once at authoring time. No canvas, font or external path
// dependency survives in the player. Keep the sampler in step with pack_path.
import {createRequire} from 'node:module'
import {resolve} from 'node:path'
const fail=message=>{throw Error('Geometry: '+message)}
export function drawing(){
  const host=process.env.PRODUCER_MOTION_HOST
  const require=createRequire(host?resolve(host,'package.json'):new URL('../producer-motion/package.json',import.meta.url))
  try{return require('@napi-rs/canvas')}
  catch(e){throw Error('Use the bundled Producer author CLI or install scripts/producer-motion dependencies: '+e.message)}
}
const xy=p=>[p.x,p.y]
function read(data){
  const tokens=data.match(/[A-Za-z]|[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?/g)??[]
  if(tokens.length>40000)fail('outline too complex')
  let i=0,row=[],prev
  const pieces=[]
  const number=()=>{
    const x=Number(tokens[i++])
    if(!Number.isFinite(x)||Math.abs(x)>1e6)fail('invalid outline coordinate')
    return x
  }
  function close(){
    if(!row.length)return
    const a=row[0],b=row.at(-1)
    if(a.x===b.x&&a.y===b.y){if(b.incoming)a.incoming=b.incoming;row.pop()}
    if(row.length>=2)pieces.push(row)
    row=[];prev=null
  }
  while(i<tokens.length){
    const op=tokens[i++]
    if(op==='M')close()
    else if(op==='Z'){close();continue}
    else if(!prev||!['Q','C','L'].includes(op))fail('unrecognized normalized path command')
    const q=op==='Q'||op==='C'?[number(),number()]:null
    const c=op==='C'?[number(),number()]:null
    const p={x:number(),y:number()}
    if(q){
      const handle=a=>xy(a).map((v,j)=>(2*q[j]+v)/3)
      prev.outgoing=c?q:handle(prev)
      p.incoming=c??handle(p)
    }
    row.push(p);prev=p
  }
  close()
  return pieces
}
function outline({path,text,font}){
  const {GlobalFonts,createCanvas,SvgExportFlag,Path2D}=drawing()
  if(path){
    // Parse raw SVG path data only. No document, references, scripts or external resources.
    if(!/^[MmLlHhVvZzQqTtCcSsAaEe0-9+.,\s-]+$/.test(path))fail('expected SVG path data')
    const commands=new Path2D(path).toSVGString()
    if(!commands)fail('empty or invalid SVG path data')
    return read(commands)
  }
  if(font&&!GlobalFonts.has(font))fail('font not installed: '+font)
  const ctx=createCanvas(4096,256,SvgExportFlag.ConvertTextToPaths).getContext('2d')
  const fonts=[font,'Arial Black','DejaVu Sans','Hiragino Sans','Geeza Pro','Arial Unicode MS','Arial Hebrew','Noto Sans'].filter(Boolean)
  ctx.font='100px '+fonts.map(s=>'"'+s+'"').join(', ')
  // Shape once, preserving ligatures, joining forms, kerning and combining marks.
  ctx.fillText(text,32,160)
  const svg=ctx.canvas.getContent().toString()
  return Array.from(svg.matchAll(/<path d="([^"]+)"/g),m=>read(m[1])).flat()
}
function sample(nodes,steps){
  return nodes.flatMap((a,i)=>{
    const b=nodes[(i+1)%nodes.length]
    if(!a.outgoing&&!b.incoming)return [a]
    const c=a.outgoing??xy(a),d=b.incoming??xy(b)
    return Array.from({length:steps},(_,j)=>{
      const t=j/steps,u=1-t
      const mix=(s,k)=>u*u*u*a[s]+3*u*u*t*c[k]+3*u*t*t*d[k]+t*t*t*b[s]
      return {x:mix('x',0),y:mix('y',1)}
    })
  })
}
function box(points){
  let l=Infinity,r=-Infinity,t=Infinity,b=-Infinity
  for(const {x,y} of points){l=Math.min(x,l);r=Math.max(x,r);t=Math.min(y,t);b=Math.max(y,b)}
  return {l,r,t,b}
}
// Approximate only when the native contour budget is exceeded. Remove the
// smallest triangles first and protect the final three vertices of every hole.
function simplify(parts){
  if(parts.length>8)fail('too many nested outlines for one native path')
  const rows=parts.map(row=>sample(row,4))
  let length=rows.flat().length+2*(rows.length-1)
  if(length>4096)fail('contour too detailed for a native layer')
  while(length>32){
    let area=Infinity,which,index
    for(const row of rows)if(row.length>3)for(let i=0;i<row.length;i++){
      const a=row.at(i-1),b=row[i],c=row[(i+1)%row.length]
      const size=Math.abs((a.x-c.x)*(b.y-c.y)-(b.x-c.x)*(a.y-c.y))
      if(size<area){area=size;which=row;index=i}
    }
    if(!which)fail('native outline budget exceeded')
    which.splice(index,1);length--
  }
  return rows.map(row=>row.map(({x,y})=>({x,y})))
}
// Producer fills a single closed, even-odd path. Retrace each bridge so a
// counter (P, O, B, …) stays transparent without adding an opaque matte.
function join(parts){
  const [outer,...holes]=parts
  if(!holes.length)return outer
  const nodes=outer.slice(1)
  const first=outer[0]
  nodes.unshift({...first,incoming:undefined})
  nodes.push({x:first.x,y:first.y,incoming:first.incoming})
  holes.forEach((hole,i)=>{
    if(i)nodes.push({x:first.x,y:first.y})
    const a=hole[0]
    nodes.push({...a,incoming:undefined},...hole.slice(1),{x:a.x,y:a.y,incoming:a.incoming})
  })
  return nodes.map(p=>Object.fromEntries(Object.entries(p).filter(([,v])=>v!==undefined)))
}
export function lettering(recipe){
  const parts=outline(recipe).map(nodes=>({nodes,...box(sample(nodes,10))})).filter(p=>p.r-p.l>1e-7&&p.b-p.t>1e-7)
  if(!parts.length||parts.length>128)fail('expected a nonempty filled outline with at most 128 contours')
  parts.sort((a,b)=>(b.r-b.l)*(b.b-b.t)-(a.r-a.l)*(a.b-a.t))
  const groups=[]
  for(const p of parts){
    const parent=groups.find(g=>g.l<=p.l&&g.r>=p.r&&g.t<=p.t&&g.b>=p.b)
    if(parent)parent.parts.push(p.nodes)
    else groups.push({...p,parts:[p.nodes]})
  }
  if(groups.length>16)fail('more than 16 independent contours. Use a shorter word or simpler path')
  groups.sort((a,b)=>a.l-b.l)
  const {l,r,t,b}=box(parts.flatMap(p=>[{x:p.l,y:p.t},{x:p.r,y:p.b}]))
  const scale=Math.min(recipe.width/(r-l),.165/(b-t))
  const origin=(l+r)/2
  const layers=[],edges=[],simplified=[]
  groups.forEach((g,i)=>{
    let nodes=join(g.parts)
    if(nodes.length>32||nodes.length<3){
      nodes=join(simplify(g.parts));simplified.push(i)
    }
    const curves=nodes.filter((p,j)=>p.outgoing||nodes[(j+1)%nodes.length].incoming).length
    const steps=Math.min(32,1+Math.floor(((recipe.finish?56:64)-nodes.length)/Math.max(1,curves)))
    const x0=(g.l+g.r)/2,y0=(g.t+g.b)/2
    const size=Math.max(.001,(g.b-g.t)*scale*.59,(g.r-g.l)*scale*.34)
    const local=([x,y])=>[(x-x0)*scale/size,(y-y0)*scale/size]
    const id='outline-'+(i+1)
    const x=(x0-origin)*scale,y=recipe.baseline+(y0-b)*scale
    layers.push({id,kind:'path',lockSpacing:true,x:.5+x,y:.5+y,size,finish:recipe.finish,
      color:recipe.color,accent:recipe.accent,detail:recipe.finish ? .34:0,width:recipe.finish ? .64:0,
      ...(recipe.finish?{environment:recipe.environment}:{}),
      nodes:nodes.map(p=>{
        const [x,y]=local(xy(p))
        return {x,y,...(p.incoming?{incoming:local(p.incoming)}:{}),...(p.outgoing?{outgoing:local(p.outgoing)}:{})}
      })})
    const pts=sample(nodes,steps).map(p=>({x:(p.x-origin)*scale,y:recipe.baseline+(p.y-b)*scale}))
    for(let j=0;j<pts.length;j++)edges.push({a:pts[j],b:pts[(j+1)%pts.length],id})
  })
  return {layers,edges,centers:groups.map(g=>((g.l+g.r)/2-origin)*scale),width:(r-l)*scale,simplified}
}

// Upper support of a circle against a piecewise linear mesh. Test endpoints
// plus any interior stationary point of y(x) - sqrt(radius² - (x-center)²).
export function support(edges,center,radius){
  let hit
  for(const {a,b,id} of edges){
    const dx=b.x-a.x,dy=b.y-a.y
    const consider=(x,y)=>{
      const rr=radius*radius-(x-center)**2
      if(rr<0)return
      const cy=y-Math.sqrt(rr)
      if(!hit||cy<hit.cy)hit={id,cx:center,cy,x,y}
    }
    consider(a.x,a.y);consider(b.x,b.y)
    if(!dx)continue
    const u=(center-a.x-radius*dy*Math.sign(dx)/Math.hypot(dx,dy))/dx
    if(u>0&&u<1)consider(a.x+u*dx,a.y+u*dy)
  }
  return hit
}
