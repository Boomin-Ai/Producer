import {link,mkdir, readFile, writeFile} from "node:fs/promises";
import {resolve} from "node:path";
import {loadPackage, previewHTML} from "./pack.mjs";
import {createRequire} from "node:module";

const args=process.argv.slice(2);
const split=args.at(-1)==="--layers";
if(split) args.pop();
const [dir,out,orientation,propsPath,...extra]=args;
if (!["portrait","landscape"].includes(orientation)||extra.length)
  throw Error("Usage: node render.mjs package.motion newDirectory landscape|portrait [props.json] [--layers]");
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
  for(const [index,layer] of layers.entries()){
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
