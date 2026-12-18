import test from "node:test";
import assert from "node:assert/strict";
import {cp,mkdtemp,readFile,writeFile,rm} from "node:fs/promises";
import {join} from "node:path";
import {tmpdir} from "node:os";
import {execFile} from "node:child_process";
import {promisify} from "node:util";

test("Product renders identical transparent frames and responds to props",{skip:!process.env.MOTION_BROWSER_TEST},async t=>{
  const root=await mkdtemp(join(tmpdir(),"motion-"));
  t.after(()=>rm(root,{recursive:true,force:true}));
  const dir=join(root,"Product.motion");
  await cp(join(import.meta.dirname,"Product.motion"),dir,{recursive:true});
  const path=join(dir,"motion.json");
  const manifest=JSON.parse(await readFile(path));
  await writeFile(path,JSON.stringify({...manifest,frames:2,markers:[{frame:1,name:"start"}]}));
  async function render(name,props){
    const out=join(root,name), overrides=join(root,"props.json");
    await writeFile(overrides,JSON.stringify(props));
    await promisify(execFile)(process.execPath,[join(import.meta.dirname,"render.mjs"),dir,out,"landscape",overrides]);
    assert.deepEqual(JSON.parse(await readFile(join(out,"sequence.json"))),
      {frames:2,width:1920,height:1080,fps:30,pattern:"%06d.png"});
    const png=await readFile(join(out,"000000.png"));
    assert.equal(png[25],6); // RGBA
    assert.ok(!png.equals(await readFile(join(out,"000001.png"))));
    return png;
  }
  const first=await render("a",{});
  assert.ok(first.equals(await render("b",{})));
  assert.ok(!first.equals(await render("c",{product:"Pulse"})));
});

test("split layers attach in paint order with distinct editable IDs and cropped frames",{skip:!process.env.MOTION_BROWSER_TEST},async t=>{
  const root=await mkdtemp(join(tmpdir(),"layers-"));
  t.after(()=>rm(root,{recursive:true,force:true}));
  const dir=join(root,"Product.motion");
  await cp(join(import.meta.dirname,"Product.motion"),dir,{recursive:true});
  const manifest=JSON.parse(await readFile(join(dir,"motion.json")));
  await writeFile(join(dir,"motion.json"),JSON.stringify({...manifest,frames:2,markers:[]}));
  const run=(script,...args)=>promisify(execFile)(process.execPath,[join(import.meta.dirname,script),dir,...args]);
  for(const view of ["landscape","portrait"])
    await run("render.mjs",join(root,view),view,"--layers");
  const src=join(root,"input.json"),out=join(root,"output.json");
  await writeFile(src,JSON.stringify({version:"producer.project/2",edit:{fps:30,titles:[],clips:[]}}));
  await run("attach.mjs",root,root,src,out);
  const {edit:{titles}}=JSON.parse(await readFile(out));
  assert.deepEqual(titles.map(t=>t.text),["Panel","Product","Label","Task","Progress ring","Countdown","Button"]);
  assert.equal(new Set(titles.map(t=>t.id)).size,7);
  for(const title of titles){
    assert.equal(title.duration,2);
    assert.equal(title.style.motion.design,"web");
    const base=join(root,"web",title.style.motion.label,"30","landscape");
    const bounds=JSON.parse(await readFile(join(base,"bounds.json")));
    assert.ok(bounds.width<1920);
    assert.equal((await readFile(join(base,"000001.png"))).readUInt32BE(16),bounds.width);
  }
});

test("canvas planes share one clock and preserve late layer offsets in both views",{skip:!process.env.MOTION_BROWSER_TEST},async t=>{
  const root=await mkdtemp(join(tmpdir(),"planes-"));
  t.after(()=>rm(root,{recursive:true,force:true}));
  const dir=join(root,"Test.motion");
  await cp(join(import.meta.dirname,"Product.motion"),dir,{recursive:true});
  await writeFile(join(dir,"motion.json"),JSON.stringify({name:"Planes",frames:3,fps:30,markers:[]}));
  await writeFile(join(dir,"layers.json"),JSON.stringify([{name:"Late",selector:"#b",start:1,end:3,step:2},{name:"First",selector:"#a"}]));
  await writeFile(join(dir,"index.html"),'<canvas id="a"></canvas><canvas id="b"></canvas>');
  await writeFile(join(dir,"animation.js"),`function render({frame,width,height}){
    for(const el of document.querySelectorAll("canvas")){
      el.width=width;el.height=height;
      const c=el.getContext("2d");
      c.fillStyle=frame===1?"red":"blue";
      c.fillRect(0,0,100,100);
    }
  }`);
  const run=(script,...args)=>promisify(execFile)(process.execPath,[join(import.meta.dirname,script),dir,...args]);
  for(const view of ["landscape","portrait"]){
    const dest=join(root,view);
    await run("render.mjs",dest,view,"--canvases");
    const frame=(layer,n)=>readFile(join(dest,layer,"00000"+n+".png"));
    assert.deepEqual(await frame("0",1),await frame("1",1));
    assert.notDeepEqual(await frame("0",0),await frame("0",1));
  }
  const src=join(root,"input.json"),out=join(root,"output.json");
  await writeFile(src,JSON.stringify({version:"producer.project/2",edit:{fps:30,titles:[],clips:[]}}));
  await run("attach.mjs",root,root,src,out);
  const [late]=JSON.parse(await readFile(out)).edit.titles;
  assert.deepEqual([late.start,late.duration,late.style.motion.offset],[1,2,1]);
});
