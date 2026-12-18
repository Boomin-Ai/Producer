import {link,mkdir, readFile, writeFile} from "node:fs/promises";
import {resolve} from "node:path";
import {loadPackage, previewHTML} from "./pack.mjs";
import {createRequire} from "node:module";

const args=process.argv.slice(2);
const canvases=args.at(-1)==="--canvases";
const split=canvases || args.at(-1)==="--layers";
if(split) args.pop();
const [dir,out,orientation,propsPath,...extra]=args;
if (!["portrait","landscape"].includes(orientation)||extra.length)
  throw Error("Usage: node render.mjs package.motion newDirectory landscape|portrait [props.json] [--layers|--canvases]");
const pkg=await loadPackage(dir);
const props=propsPath?JSON.parse(await readFile(propsPath,"utf8")):{};
if (!props||typeof props!=="object"||Array.isArray(props)) throw Error("Expected properties object");
const html=await previewHTML(pkg);
const portrait=orientation==="portrait";
const viewport=portrait?{width:1080,height:1920}:{width:1920,height:1080};
const {frames,fps}=pkg.manifest;
const require=createRequire(import.meta.url);
const {chromium}=require(require.resolve("playwright-core",{paths:[process.cwd(),import.meta.dirname]}));
const browser=await chromium.launch({
  args:["--disable-gpu","--force-color-profile=srgb"],
  executablePath:process.env.CHROME_PATH,channel:process.env.CHROME_PATH?undefined:"chrome"
});
try {
  const page=await browser.newPage({viewport,offline:true,serviceWorkers:"block",locale:"en-US",timezoneId:"UTC"});
  const origin="https://motion.invalid/";
  await page.route("**/*",route=>route.request().url()===origin
    ? route.fulfill({contentType:"text/html; charset=utf-8",body:html})
    : route.abort());
  await page.goto(origin,{waitUntil:"domcontentloaded"});
  await page.evaluate(()=>window.motion.ready);
  await page.addStyleTag({content:"body{background:transparent}main{height:100vh}footer{display:none}"});
  await mkdir(out);
  const layers=split?JSON.parse(await readFile(resolve(dir,"layers.json"))):[null];
  if(!Array.isArray(layers)||!layers.length) throw Error("Expected layers");
  const frame=page.frames()[1];
  const seek=n=>page.evaluate(args=>window.motion.seekFrame(...args),[n,portrait,props]);
  // Refit after hiding preview chrome, then let Chromium commit the iframe
  // viewport before sampling portrait bounds (the preview starts wide).
  await page.evaluate(()=>window.dispatchEvent(new Event("resize")));
  await seek(0);
  await frame.waitForFunction(({width,height})=>innerWidth===width && innerHeight===height,viewport);
  await frame.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(()=>resolve()))));
  if(canvases){
    // Full-resolution backing stores only. Read all planes at one clock tick.
    // CSS transforms, opacity and blend modes are intentionally not baked in.
    for(const [index,layer] of layers.entries()){
      if(!Number.isSafeInteger(layer.step??1)||(layer.step??1)<1) throw Error("Invalid canvas step");
      const dest=resolve(out,String(index));
      await mkdir(dest);
      await writeFile(resolve(dest,"bounds.json"),JSON.stringify({x:0,y:0,...viewport}));
    }
    for(let n=0;n<frames;n++){
      await seek(n);
      const pictures=await frame.evaluate(({layers,width,height})=>layers.map(({selector})=>{
        const nodes=document.querySelectorAll(selector);
        const canvas=nodes[0];
        if(nodes.length!==1 || !(canvas instanceof HTMLCanvasElement) ||
          canvas.width!==width || canvas.height!==height)
          throw Error("Expected one full-resolution canvas: "+selector);
        return canvas.toDataURL("image/png").split(",")[1];
      }),{layers,...viewport});
      for(const [index,data] of pictures.entries()){
        const dest=resolve(out,String(index));
        const {start=0,end=frames,step=1}=layers[index];
        const file=i=>resolve(dest,String(i).padStart(6,"0")+".png");
        if(n>0 && (n<start || n>=end || (n-start)%step!==0)) await link(file(n-1),file(n));
        else await writeFile(file(n),Buffer.from(data,"base64"));
      }
    }
  } else for(const [index,layer] of layers.entries()){
    const dest=split?resolve(out,String(index)):out;
    let clip;
    const step=layer?.step??1;
    if(!Number.isSafeInteger(step)||step<1) throw Error("Invalid step");
    if(split){
      await mkdir(dest);
      await seek(0);
      clip=await frame.evaluate(({selector,padding=4})=>{
        const matches=document.querySelectorAll(selector);
        if(matches.length!==1) throw Error("Expected one element for "+selector);
        const box=matches[0].getBoundingClientRect();
        const start=v=>Math.max(0,2*Math.floor((v-padding)/2));
        const end=v=>2*Math.ceil((v+padding)/2);
        const x=start(box.left),y=start(box.top);
        return {x,y,width:Math.min(innerWidth,end(box.right))-x,height:Math.min(innerHeight,end(box.bottom))-y};
      },layer);
    }
    const path=n=>resolve(dest,String(n).padStart(6,"0")+".png");
    for(let n=0;n<frames;n++){
      if(n%step){await link(path(n-n%step),path(n));continue;}
      await seek(n);
      if(split) await frame.evaluate(selector=>{
        const selected=document.querySelector(selector);
        for(const node of document.body.querySelectorAll("*"))
          node.style.setProperty("visibility",node===selected?"visible":"hidden","important");
      },layer.selector);
      await page.screenshot({path:path(n),omitBackground:true,clip});
    }
    if(split) await writeFile(resolve(dest,"bounds.json"),JSON.stringify(clip));
  }
  const path=resolve(out,"sequence.json");
  await writeFile(path,JSON.stringify({...viewport,fps,frames,pattern:"%06d.png",...(split?{layers}:{})})+"\n");
  console.log(path);
} finally { await browser.close(); }
