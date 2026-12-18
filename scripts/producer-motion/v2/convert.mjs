// Sample the trusted package inside the same offline preview as render.mjs.
// Emit ordinary author/1 cues. No DOM, code, or frame cache reaches the project.
import {readFile,writeFile} from 'node:fs/promises'
import {join} from 'node:path'
import {createRequire} from 'node:module'
import {pathToFileURL} from 'node:url'
import {loadPackage,previewHTML} from './pack.mjs'
import {applyMotion} from '../../authoring/motion.mjs'

function sampleNodes({layers,n}) {
  return layers.map(({selector,start,end})=>{
    if(n<start||n>=end)return null
    function expect(ok,why){if(!ok)throw Error(selector+' at frame '+n+': '+why+' (use the web renderer)')}
    const nodes=document.querySelectorAll(selector),node=nodes[0]
    expect(nodes.length===1&&node instanceof HTMLElement&&!node.childElementCount&&
      !node.matches('img,video,canvas,iframe,input,object,embed,audio'),'expected one HTML leaf')
    let opacity=1,m=new DOMMatrix()
    for(let p=node;p;p=p.parentElement){
      const s=getComputedStyle(p)
      expect(s.display!=='none'&&s.visibility==='visible'&&s.filter==='none'&&s.clipPath==='none'&&
        s.maskImage==='none'&&s.mixBlendMode==='normal'&&s.perspective==='none'&&
        s.rotate==='none'&&s.scale==='none'&&s.offsetPath==='none'&&s.backdropFilter==='none',
        'unsupported visibility, filter, mask or transform')
      m=new DOMMatrix(s.transform==='none'?undefined:s.transform).multiply(m)
      opacity*=Number(s.opacity)
    }
    const sx=Math.hypot(m.a,m.b),sy=Math.hypot(m.c,m.d)
    expect(m.is2D&&Math.abs(m.a*m.c+m.b*m.d)<1e-5&&m.a*m.d-m.b*m.c>0,'skew, reflection or zero scale')
    const s=getComputedStyle(node)
    expect(s.backgroundImage==='none'&&s.boxShadow==='none'&&s.textShadow==='none'&&
      ['Top','Right','Bottom','Left'].every(k=>!parseFloat(s['border'+k+'Width']))&&
      ['::before','::after'].every(k=>['none','normal'].includes(getComputedStyle(node,k).content)),
      'gradient, shadow, border or pseudo element')
    const text=node.innerText.trim()
    const rgba=(text?s.color:s.backgroundColor).match(/^rgba?\((\d+), (\d+), (\d+)(?:, ([\d.]+))?\)$/)
    expect(rgba,'expected solid sRGB')
    opacity*=Number(rgba[4]??1)
    const color='#'+rgba.slice(1,4).map(c=>Number(c).toString(16).padStart(2,'0')).join('').toUpperCase()
    const center=b=>({x:(b.x+b.width/2)/innerWidth,y:(b.y+b.height/2)/innerHeight,opacity})
    if(text){
      const range=document.createRange()
      range.selectNodeContents(node)
      expect(s.backgroundColor==='rgba(0, 0, 0, 0)'&&range.getClientRects().length===1&&
        !text.includes('\n')&&m.a>0&&Math.abs(m.b)<1e-6&&Math.abs(sx-sy)<1e-5,
        'text needs one line, transparent background, uniform scale and no rotation')
      const font=/mono/i.test(s.fontFamily)?'mono':s.fontStyle==='italic'?'italic':
        Number(s.fontWeight)>=600?'bold':/^(serif|times|georgia)/i.test(s.fontFamily)?'serif':'sans'
      return {text,color,font,values:{...center(range.getBoundingClientRect()),size:parseFloat(s.fontSize)*sy/innerHeight}}
    }
    expect(rgba[4]!=='0'&&node.offsetWidth&&node.offsetHeight,'expected a filled shape')
    const radius=s.borderTopLeftRadius
    expect([s.borderBottomLeftRadius,s.borderBottomRightRadius,s.borderTopRightRadius].every(r=>r===radius)
      &&!radius.includes(' '),'uneven corners')
    const w=node.offsetWidth*sx,h=node.offsetHeight*sy
    const disc=radius==='50%'
    expect(!radius.includes('%')||disc,'unsupported corner percentage')
    expect(disc||!parseFloat(radius)||Math.abs(sx-sy)<1e-5,'nonuniform rounded corner scale')
    const detail=disc?0:Math.min(1,parseFloat(radius)*sx*2/Math.min(w,h))
    const kind=disc?'disc':detail?'capsule':'box'
    return {kind,color,values:{...center(node.getBoundingClientRect()),size:Math.max(w,h)/2160,
      width:Math.min(w,h)/Math.max(w,h),angle:Math.atan2(m.b,m.a)*180/Math.PI+(w<h?90:0),detail}}
  })
}

// Reduce each property independently. Keep exact frame indices, including
// discontinuities. Do not relax the tolerance when we hit the native budget.
export function reduce(samples) {
  const last=samples.length-1,points=new Map()
  let keys=0
  for(const property of Object.keys(samples[0])){
    const tolerance=property==='angle'?.1:property==='opacity'?.002:.0005
    const v=samples.map(p=>p[property])
    if(!v.every(Number.isFinite))throw Error('Invalid '+property)
    if(v.every(n=>Math.abs(n-v[0])<=tolerance)&&
       (property!=='opacity'||v[0]===1))continue
    function keep(i){
      if(++keys>64)throw Error('Over 64 keys. Split this layer into shorter spans.')
      if(!points.has(i))points.set(i,{offset:last?i/last:0})
      points.get(i)[property]=v[i]
    }
    keep(0)
    if(last)keep(last)
    function split(a,b){
      let worst=tolerance,index
      for(let i=a+1;i<b;i++){
        const error=Math.abs(v[i]-v[a]-(v[b]-v[a])*(i-a)/(b-a))
        if(error>worst){worst=error;index=i}
      }
      if(index!==undefined){keep(index);split(a,index);split(index,b)}
    }
    split(0,last)
  }
  return [...points.values()].sort((a,b)=>a.offset-b.offset)
}

function cue({id,name,start},wide,tall){
  const {values:base,...style}=wide[0],vertical=tall[0].values
  const text=!!style.text
  const ratio=vertical.size/base.size
  const close=(a,b)=>Math.abs(a-b)<.001
  const w=wide.map(({values,...look},i)=>{
    const {values:v,...other}=tall[i]
    if(JSON.stringify(look)!==JSON.stringify(style)||JSON.stringify(other)!==JSON.stringify(style))
      throw Error('Changing color, copy, font or primitive. Use distinct start/end spans.')
    for(const k of Object.keys(values)){
      const expected=k==='size'?values[k]*ratio:
        k==='x'||k==='y'?values[k]-base[k]+vertical[k]:values[k]
      if(!close(expected,v[k]))throw Error('Independent portrait '+k+' curve at frame '+(start+i)+'. Use shared normalized movement or the web renderer.')
    }
    return values
  })
  const t={id,start,duration:w.length,x:base.x,y:base.y,size:text?base.size:.1,
    portrait:{x:vertical.x,y:vertical.y,size:text?vertical.size:.1*ratio}}
  if(text){
    const keyframes=reduce(w)
    return {...t,...style,...(keyframes.length?{keyframes}:{effect:'none'})}
  }
  // Position curves are on the parent so aspect-specific scale cannot move the pivot.
  let last=w[0].angle
  const art=w.map(({x,y,...p})=>{
    p.angle+=360*Math.round((last-p.angle)/360)
    last=p.angle
    return p
  })
  const path=reduce(w.map(({x,y})=>({x,y})))
  const keys=reduce(art)
  return {...t,text:name??id,...(path.length?{keyframes:path}:{}),
    composition:{seed:0,layers:[{id:'art',...style,accent:style.color,x:.5,y:.5,speed:0,...art[0],...(keys.length?{keyframes:keys}:{})}]}}
}

async function capture(browser,html,layers,portrait){
  const viewport=portrait?{width:1080,height:1920}:{width:1920,height:1080}
  const page=await browser.newPage({viewport,offline:true,serviceWorkers:'block',locale:'en-US',timezoneId:'UTC'})
  try{
    const origin='https://motion.invalid/'
    await page.route('**/*',route=>route.request().url()===origin?
      route.fulfill({contentType:'text/html; charset=utf-8',body:html}):route.abort())
    await page.goto(origin,{waitUntil:'domcontentloaded'})
    await page.evaluate(()=>window.motion.ready)
    const seek=n=>page.evaluate(args=>window.motion.seekFrame(...args),[n,portrait])
    await seek(0)
    const frame=page.frames()[1]
    await frame.waitForFunction(({width,height})=>innerWidth===width&&innerHeight===height,viewport)
    const result=layers.map(()=>[])
    for(let n=0;n<Math.max(...layers.map(l=>l.end));n++){
      if(!layers.some(l=>l.start<=n&&n<l.end))continue
      await seek(n)
      const samples=await frame.evaluate(sampleNodes,{layers,n})
      samples.forEach((sample,i)=>{if(sample)result[i].push(sample)})
    }
    return result
  }finally{await page.close()}
}

const read=async file=>JSON.parse(await readFile(file,'utf8'))
export async function convert(dir,plan){
  const pkg=await loadPackage(dir)
  const {frames,fps,name}=pkg.manifest
  if(fps!==30||frames>1800)throw Error('Use a 30 fps package up to 1800 frames')
  const layers=await read(join(dir,'layers.json'))
  if(!Array.isArray(layers)||!layers.length||layers.length>128)throw Error('Expected 1–128 layers')
  layers.forEach((l,i)=>{
    l.id??='web-'+i
    l.start??=0
    l.end??=frames
    if(!Number.isInteger(l.start)||!Number.isInteger(l.end)||l.start<0||l.start>=l.end||l.end>frames||
       typeof l.selector!=='string'||!l.selector|| (l.step??1)!==1)throw Error('Invalid layer '+i+' or held frames')
  })
  const html=await previewHTML(pkg)
  const require=createRequire(import.meta.url)
  const {chromium}=require(require.resolve('playwright-core',{paths:[process.cwd(),import.meta.dirname]}))
  const browser=await chromium.launch({args:['--disable-gpu','--force-color-profile=srgb'],
    executablePath:process.env.CHROME_PATH,channel:process.env.CHROME_PATH?undefined:'chrome'})
  try{
    const wide=await capture(browser,html,layers,false),tall=await capture(browser,html,layers,true)
    let text=false
    const motion=layers.map((l,i)=>{
      try{
        const c=cue(l,wide[i],tall[i])
        if(text&&c.composition)throw Error('Put all shapes before text in paint order')
        if(!c.composition)text=true
        return c
      }catch(e){throw Error(l.selector+': '+e.message)}
    })
    applyMotion({edit:{clips:[],titles:[]}},motion)
    const result=plan??{version:'producer.author/1',name,expected:'<inspect.sha256>'}
    if(result.version!=='producer.author/1'||!Array.isArray(result.motion??[]))throw Error('Expected an author/1 plan')
    result.motion=[...result.motion??[],...motion]
    return result
  }finally{await browser.close()}
}

if(process.argv[1]&&import.meta.url===pathToFileURL(process.argv[1]).href){
  const [dir,out,base,...rest]=process.argv.slice(2)
  if(!dir||!out||rest.length)throw Error('Usage: convert package.motion new-plan.json [base-plan.json]')
  const result=await convert(dir,base?await read(base):undefined)
  await writeFile(out,JSON.stringify(result,null,2)+'\n',{flag:'wx'})
  console.error('Converted layers.json selectors only. Review native font substitutions, paint order and both layouts. Use matching 30 fps media.')
}
