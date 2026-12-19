import test from 'node:test'
import assert from 'node:assert/strict'
import {mkdtempSync,readFileSync,rmSync,existsSync} from 'node:fs'
import {tmpdir} from 'node:os'
import {join} from 'node:path'
import {execFileSync} from 'node:child_process'
import {session,contract} from './session.mjs'
import {stage} from './delivery.mjs'

function fixture(t) {
  const dir=mkdtempSync(join(tmpdir(),'author-'))
  t.after(()=>rmSync(dir,{recursive:true,force:true}))
  const src=join(dir,'original.produceredit')
  execFileSync(process.execPath,[join(import.meta.dirname,'../producer-story.mjs'),'draft',
    join(import.meta.dirname,'../../docs/producer-story.example.json'),src])
  const run=session(src)
  const plan={...contract.example,expected:run('inspect').sha256,preset:'electric'}
  return {dir,src,plan,run,out:join(dir,'copy.produceredit')}
}
test('preview, duplicate, reopen and stage without overwriting',t=>{
  const {plan,run,out,dir}=fixture(t)
  const before=run('inspect')
  assert.equal(run('preview',{plan,out}).written,false)
  assert.equal(existsSync(out),false)
  assert.equal(run('apply',{plan,out}).written,true)
  assert.throws(()=>run('apply',{plan,out}),/exist/i)
  const copy=session(out)('inspect')
  assert.equal(copy.tabs.length,2)
  assert.equal(copy.titles.length,before.titles.length+1)
  assert.deepEqual(run('inspect'),before)
  const room=join(dir,'proof')
  stage(out,room)
  assert.equal(JSON.parse(readFileSync(join(room,'Editorial/current.json'))).edit.name,plan.name)
  assert.throws(()=>stage(out,room))
})
test('reject stale, malformed, unknown and conflicting plans',t=>{
  const {plan,run,out}=fixture(t)
  for(const change of [{expected:'wrong'},{preset:'../evil'},{edits:[{op:'nonexistent'}]},
    {motion:[...plan.motion,...plan.motion]},{motion:[{...plan.motion[0],atWord:{lane:-2,text:'missing'}}]}]){
    assert.throws(()=>run('apply',{plan:{...plan,...change},out}))
    assert.equal(existsSync(out),false)
  }
})
test('stdio tools can create a scoped variant and cannot escape the draft directory',t=>{
  const {plan,src,dir}=fixture(t)
  const messages=[['initialize',{}],['tools/list',{}],...['../escape','safe'].map(slug=>['tools/call',
    {name:'producer_apply',arguments:{plan,slug}}])]
  const input=messages.map(([method,params],id)=>JSON.stringify({jsonrpc:'2.0',method,params,id})).join('\n')+'\n'
  const replies=execFileSync(process.execPath,[join(import.meta.dirname,'../producer.mjs'),'serve',src,dir],
    {encoding:'utf8',input}).trim().split('\n').map(JSON.parse)
  assert.ok(replies[1].result.tools.some(t=>t.name==='producer_reference'))
  assert.equal(replies[2].result.isError,true)
  assert.equal(JSON.parse(replies[3].result.content[0].text).written,true)
  assert.ok(existsSync(join(dir,'safe.produceredit')))
})
test('named beats are compiled into native frame times',t=>{
  const {run,plan,out}=fixture(t)
  const {start,...cue}=plan.motion[0]
  const anchored={...plan,beats:{drop:12},motion:[{...cue,atBeat:{name:'drop',offset:-1}}]}
  run('apply',{out,plan:anchored})
  assert.equal(session(out)('inspect').titles.at(-1).start,11)
  assert.throws(()=>run('preview',{plan:{...anchored,beats:{}}}),/Invalid beat/)
})
test('Dev agent has scoped composition search and no implicit live access',t=>{
  const {src,dir}=fixture(t)
  const lines=[['tools/list',{}],['tools/call',{name:'producer_library',arguments:{query:'title'}}],
    ['tools/call',{name:'producer_frame',arguments:{frame:1,slug:'../secret'}}]]
  const input=lines.map(([method,params],id)=>JSON.stringify({jsonrpc:'2.0',method,params,id})).join('\n')+'\n'
  const env={...process.env}
  delete env.PRODUCER_AGENT_ROOM
  const replies=execFileSync(process.execPath,[join(import.meta.dirname,'../producer.mjs'),'serve-dev',src,dir],
    {encoding:'utf8',env,input}).trim().split('\n').map(JSON.parse)
  assert.equal(replies[0].result.tools.some(t=>t.name.includes('live_')),false)
  assert.ok(JSON.parse(replies[1].result.content[0].text).length>0)
  assert.equal(replies[2].result.isError,true)
})
