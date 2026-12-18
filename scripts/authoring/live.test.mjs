import test from 'node:test';
import assert from 'node:assert/strict';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {randomUUID} from 'node:crypto';
import {mkdtemp, mkdir, readFile, writeFile, rm, unlink} from 'node:fs/promises';
import {setTimeout as sleep} from 'node:timers/promises';
import {transact} from './live.mjs';

test('live session checks identity, propagates rejection, withdraws idle writes',async t=>{
 const room=await mkdtemp(join(tmpdir(),'live-agent-'));
 t.after(()=>rm(room,{recursive:true,force:true}));
 const session=randomUUID(), path=join(room,'.agent-'+session);
 await mkdir(path);
 await writeFile(join(room,'.agent-session'),session);
 await assert.rejects(transact(room,{expected:{session:'old'}}),/Session changed/);
 await assert.rejects(transact(room,null,10),/withdrawn/);
 await assert.rejects(readFile(join(path,'request')), {code:'ENOENT'});
 const data={expected:{session},operations:[{op:'rename',name:'Test'}]};
 const request=transact(room,data);
 for(let n=0;n<50;n++){
   const found=await readFile(join(path,'request'),'utf8').catch(()=>null);
   if(found){assert.deepEqual(JSON.parse(found),data);break;}
   await sleep(10);
 }
 await unlink(join(path,'request'));
 await writeFile(join(path,'reply'),JSON.stringify({error:'Stale timeline'}));
 await assert.rejects(request,/Stale timeline/);
});
