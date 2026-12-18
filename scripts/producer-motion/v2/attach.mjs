// Bind immutable, orientation-specific frame sources to an editable title.
// No package script is executed by the desktop when a project is opened.
import {link,readFile,writeFile,mkdir,mkdtemp,rename,rm} from "node:fs/promises";
import {resolve,join} from "node:path";
import {createHash} from "node:crypto";
import {loadPackage} from "./pack.mjs";
import {compile} from "./timeline.mjs";
const [pkgPath,seq,cache,input,output]=process.argv.slice(2);
if(!output) throw Error("Usage: node attach.mjs package.motion sequences MotionCache input.json new.json");
const pkg=await loadPackage(pkgPath);
const {frames,fps,name}=pkg.manifest;
const source=JSON.parse(await readFile(input,"utf8"));
if(!Number.isSafeInteger(fps)||frames>36000||source.edit.fps!==fps) throw Error("Expected matching integer fps and <=36000 frames");
const base=resolve(cache,"web");
await mkdir(base,{recursive:true});
const meta=async view=>JSON.parse(await readFile(resolve(seq,view,"sequence.json")));
const {layers}=await meta("landscape");
if(layers && (!Array.isArray(layers)||!layers.length||
  JSON.stringify(JSON.parse(await readFile(resolve(pkgPath,"layers.json"))))!==JSON.stringify(layers)))
  throw Error("Layer mismatch");
const cues=[];
for(const [index,layer] of (layers??[null]).entries()){
  const tmp=await mkdtemp(join(base,"stage-"));
  try {
    const hash=createHash("sha256").update(JSON.stringify(pkg));
    if(layers) hash.update(JSON.stringify({index,layer}));
    for(const view of ["landscape","portrait"]){
      const dir=resolve(seq,view,layers?String(index):""),dest=join(tmp,String(fps),view);
      const info=await meta(view);
      const [w,h]=view==="portrait"?[1080,1920]:[1920,1080];
      if(JSON.stringify(info.layers)!==JSON.stringify(layers)||info.frames!==frames||info.fps!==fps||info.width!==w||info.height!==h) throw Error("Sequence mismatch "+view);
      await mkdir(dest,{recursive:true});
      let width=w,height=h;
      if(layers){
        const bounds=JSON.parse(await readFile(join(dir,"bounds.json")));
        const {x,y}=bounds;
        ({width,height}=bounds);
        if(![x,y,width,height].every(Number.isSafeInteger)||x<0||y<0||width<1||height<1||x+width>w||y+height>h)
          throw Error("Invalid layer bounds "+view+" "+index+" "+JSON.stringify(bounds));
        hash.update(JSON.stringify(bounds));
        await writeFile(join(dest,"bounds.json"),JSON.stringify(bounds));
      }
      const seen=new Map();
      for(let i=0;i<frames;i++){
        const file=String(i).padStart(6,"0")+".png";
        const data=await readFile(join(dir,file));
        if(data.readUInt32BE(0)!==0x89504e47||data.readUInt32BE(16)!==width||data.readUInt32BE(20)!==height) throw Error("Bad frame "+file);
        hash.update(data);
        const key=createHash("sha256").update(data).digest("hex");
        if(seen.has(key)) await link(seen.get(key),join(dest,file));
        else {
          await writeFile(join(dest,file),data);
          seen.set(key,join(dest,file));
        }
      }
    }
    const label=hash.digest("hex").slice(0,48);
    await writeFile(join(tmp,"source.json"),JSON.stringify(layers?{...pkg,layer}:pkg));
    await rename(tmp,join(base,label)).catch(err=>{if(!["ENOTEMPTY","EEXIST"].includes(err.code)) throw err});
    const title={id:"web-"+label.slice(0,16),kind:"title",text:layer?.name??name,x:.5,y:.5,size:.1,color:"#FFFFFF",background:false,style:{motion:{design:"web",label}}};
    const at=layer?.start??0,until=layer?.end??frames;
    if(!Number.isSafeInteger(at)||!Number.isSafeInteger(until)||at<0||until<=at||until>frames)
      throw Error("Invalid layer time range");
    if(at) title.style.motion.offset=at;
    cues.push({at,until,title});
  } finally {await rm(tmp,{recursive:true,force:true})}
}
const project=compile(source,pkg.manifest,cues);
// Start times can differ across overlapping planes. Keep their paint order.
if(layers){
  const order=new Map(cues.map((cue,i)=>[cue.title.id,i]));
  project.edit.titles.sort((a,b)=>(order.get(a.id)??-1)-(order.get(b.id)??-1));
}
await writeFile(output,JSON.stringify(project),{flag:"wx"});
