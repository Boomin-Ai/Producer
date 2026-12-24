// Build-time web surfaces. The live renderer receives signed-by-digest pixels only.
import {createRequire} from 'node:module'
import {pathToFileURL} from 'node:url'
import {readFile} from 'node:fs/promises'
const require=createRequire(import.meta.url)
const dependency=name=>require.resolve(name,{paths:[import.meta.dirname,process.cwd(),...(process.env.PRODUCER_WEB_MODULES??'').split(':').filter(Boolean)]})

export function validateSheet({width,height,frames,columns,fps}){
  if(![width,height,frames,columns,fps].every(x=>Number.isSafeInteger(x)&&x>0)
    || frames>256 || columns>frames || fps>120 || columns*width>4096
    || Math.ceil(frames/columns)*height>4096 || width*columns*height*Math.ceil(frames/columns)>8388608)
    throw Error('Invalid frame sheet bounds or rate')
}
// Source is trusted local HTML. No navigation, subresource loads or remote preview server.
export async function openWeb(){
  const {chromium}=require(dependency('playwright-core'))
  const browser=await chromium.launch({
    ...(process.env.CHROME_PATH?{executablePath:process.env.CHROME_PATH}:{channel:'chrome'}),
    chromiumSandbox:true,args:['--disable-gpu','--disable-background-networking','--force-color-profile=srgb']
  })
  const close=()=>browser.close()
  async function capture(html,spec,props={}){
    validateSheet(spec)
    const {width,height,frames,columns,fps}=spec
    const context=await browser.newContext({offline:true,viewport:{width,height},serviceWorkers:'block',locale:'en-US',timezoneId:'UTC'})
    try{
      await context.route('**/*',route=>route.abort())
      const page=await context.newPage()
      page.setDefaultTimeout(10000)
      await page.setContent(html,{waitUntil:'domcontentloaded'})
      const buffer=await context.newPage()
      await buffer.evaluate(({w,h})=>{
        const a=document.createElement('canvas');a.width=w;a.height=h
        window.sheet=a.getContext('2d')
      },{w:columns*width,h:Math.ceil(frames/columns)*height})
      for(let frame=0;frame<frames;frame++){
        await page.evaluate(async({frame,fps,props})=>{
          const t=frame/fps
          const jobs=[]
          document.querySelectorAll('[data-start]').forEach(node=>{
            const start=Number(node.dataset.start),duration=Number(node.dataset.duration??Infinity)
            node.style.visibility=t>=start&&t<start+duration?'':'hidden'
          })
          for (const a of document.getAnimations()) {
            a.pause(); a.currentTime=t*1000
          }
          const detail={time:t,seconds:t,frame,fps,props,waitUntil:task=>jobs.push(Promise.resolve(task))}
          window.dispatchEvent(new CustomEvent('hf-seek',{detail}))
          if(typeof window.drawFrame==='function')jobs.push(window.drawFrame(detail))
          await Promise.race([Promise.all(jobs).then(async()=>{
            await document.fonts.ready
            await Promise.all([...document.images].filter(x=>x.src).map(x=>x.decode()))
          }),new Promise((_,reject)=>setTimeout(()=>reject(Error('Web source missed seek deadline')),4500))])
        },{frame,fps,props})
        const png=await page.screenshot({omitBackground:true,scale:'css'})
        await buffer.evaluate(async({src,x,y})=>{
          const img=new Image();img.src='data:image/png;base64,'+src;await img.decode()
          window.sheet.drawImage(img,x,y)
        },{src:png.toString('base64'),x:frame%columns*width,y:Math.floor(frame/columns)*height})
      }
      return Buffer.from(await buffer.evaluate(()=>window.sheet.canvas.toDataURL().split(',')[1]),'base64')
    }finally{await context.close()}
  }
  return {capture,close}
}

// Non-destructive edits from CLI. IDs remain in the saved, editable source.
export async function editSource(path,changes=[]){
  const {openComposition}=await import(pathToFileURL(dependency('@hyperframes/sdk')))
  const comp=await openComposition(await readFile(path,'utf8'))
  try{
    comp.batch(()=>{
      for(const change of changes){
        const {match,text,style,timing}=change
        const found=comp.find(match)
        if(found.length!==1)throw Error('Expected exactly one matching HTML element')
        if(text!==undefined)comp.setText(found[0],text)
        if(style)comp.setStyle(found[0],style)
        if(timing)comp.setTiming(found[0],timing)
      }
    })
    return comp.serialize()
  }finally{comp.dispose()}
}
