import test from "node:test";
import assert from "node:assert/strict";
import {mkdtemp,writeFile,symlink,rm} from "node:fs/promises";
import {join} from "node:path";
import {tmpdir} from "node:os";
import {sample} from "./clock.mjs";
import {loadPackage,previewHTML} from "./pack.mjs";

test("nested trim, reverse loop, repeated marker and end-exclusive gates",()=>{
  const s=sample(12,30,[{frame:10,name:"kick"},{frame:2,name:"kick"}]);
  assert.equal(s.since("kick"),2);
  const nested=s.clock({start:10,rate:2}).clock({start:1,rate:-1,loop:5});
  assert.equal(nested.frame,2);
  assert.equal(nested.active,true);
  assert.equal(s.clock({start:10,frames:2}).clock().active,false);
  assert.throws(()=>sample(0.2,30));
});

test("package accepts optional files, isolates source and rejects symlinks",async t=>{
  const root=await mkdtemp(join(tmpdir(),"motion-"));
  t.after(()=>rm(root,{force:true,recursive:true}));
  await writeFile(join(root,"motion.json"),JSON.stringify({name:"test",frames:50,fps:30}));
  await writeFile(join(root,"animation.js"),'function render(){console.log("</script>")}');
  const html=await previewHTML(await loadPackage(root));
  assert.match(html,/sandbox="allow-scripts"/);
  assert.equal(html.match(/<\/script>/gi).length,1);
  await symlink(join(root,"animation.js"),join(root,"styles.css"));
  await assert.rejects(loadPackage(root),/regular files/);
});

import {compile} from "./timeline.mjs";
test("native title timing follows trimmed audio and named beats without mutating the edit",()=>{
  const p={version:"producer.project/2",edit:{fps:30,titles:[],clips:[
    {lane:-2,start:20,sourceIn:10,duration:18,asset:"a"}
  ],assets:{a:{words:[{text:"Hit",start:5},{text:"Hit",start:16}]}}}};
  const m={fps:30,frames:100,markers:[{name:"beat",frame:40}]};
  const cue={at:{marker:"word/hit"},until:{marker:"beat",offset:-1},title:{id:"mark"}};
  assert.deepEqual(compile(p,m,[cue]).edit.titles,[{id:"mark",start:26,duration:13}]);
  assert.equal(p.edit.titles.length,0);
  assert.throws(()=>compile(p,m,[cue,cue]));
  assert.throws(()=>compile(p,m,[{...cue,at:{marker:"missing"}}]));
});

test("reusable segment cues become independent local titles",()=>{
  const p={version:"producer.project/2",edit:{fps:30,titles:[],clips:[]}};
  const m={fps:30,frames:90};
  const group=[{at:1,until:8,title:{id:"wipe",style:{opacity:1}}}];
  const cues=[0,30,60].map(at=>({id:"seg"+at,at,until:at+30,group}));
  const t=compile(p,m,cues).edit.titles;
  assert.deepEqual(t.map(v=>v.start),[1,31,61]);
  t[0].style.opacity=0;
  assert.equal(t[1].style.opacity,1);
  assert.throws(()=>compile(p,m,[{...cues[0],until:6}]));
});
