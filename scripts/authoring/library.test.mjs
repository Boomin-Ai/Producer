import test from 'node:test'
import assert from 'node:assert/strict'
import {mkdtempSync,readFileSync,rmSync,writeFileSync} from 'node:fs'
import {tmpdir} from 'node:os'
import {join} from 'node:path'
import {execFileSync} from 'node:child_process'
import {buildLibrary,catalog} from './library.mjs'
import {applyMotion} from './motion.mjs'
import {session} from './session.mjs'
import {review} from './review.mjs'

test('100 distinct choreographies compile for both formats at short and normal durations',()=>{
  const items=catalog()
  assert.equal(items.length,100)
  assert.equal(new Set(items.map(d=>d.name)).size,100)
  assert.equal(catalog('lower').length,10)
  const poses=new Set()
  for(const {name,example} of items){
    for(const duration of [12,35,example.duration]){
      const {motion}=buildLibrary([{name,duration}])
      const {edit}=applyMotion({edit:{fps:30,titles:[],clips:[]}},motion)
      const art=edit.titles[0]
      const layers=art.style.motion.composition.layers
      assert.ok(layers.length>0&&layers.length<=16)
      assert.ok(layers.some(l=>l.keys?.length||l.speed!==0),name)
      for(const t of edit.titles) {
        assert.ok(t.style.portrait.size>0)
        assert.equal(t.duration,duration)
      }
      const report=review(edit)
      assert.deepEqual(report.errors,[])
      assert.ok(!report.warnings.some(w=>w.includes('safe area')),name)
      if(duration===example.duration){
        // Exclude IDs, copy, duration and palette when comparing geometry.
        poses.add(JSON.stringify(motion[0].composition.layers.map(({id,color,accent,...pose})=>pose)))
      }
    }
  }
  assert.equal(poses.size,100)
})
test('customization, deterministic output and invalid inputs',()=>{
  const cue={name:'title-offset',text:'Play',id:'abc',duration:26,start:11,x:.38,portrait:{x:.6,y:.43},accent:'#FFAABB'}
  const output=buildLibrary([cue])
  assert.deepEqual(buildLibrary([cue]),output)
  const [art,title]=output.motion
  assert.equal(art.composition.layers.find(l=>l.id==='shadow').color,cue.accent)
  assert.equal(title.text,'Play')
  assert.equal(title.id,'abc-type')
  assert.equal(art.portrait.x,.6)
  assert.equal(title.portrait.y,.43)
  assert.throws(()=>buildLibrary([cue,cue]),/duplicate/)
  for(const patch of [{duration:11},{x:1.1},{portrait:{x:1.5}},{name:'fake'},{color:'blue'},{text:' '},{start:-1},{dir:'..'}])
    assert.throws(()=>buildLibrary([{...cue,...patch}]))
})
test('documented example and full library survive CLI preview, apply and reopen',t=>{
  const dir=mkdtempSync(join(tmpdir(),'producer-designs-'))
  t.after(()=>rmSync(dir,{recursive:true,force:true}))
  const run=(file,...args)=>execFileSync(process.execPath,[join(import.meta.dirname,'..',file),...args],{encoding:'utf8'})
  const cli=(...args)=>JSON.parse(run('producer.mjs',...args))
  const docs=join(import.meta.dirname,'../../docs')
  const src=join(dir,'Source.produceredit')
  run('producer-story.mjs','draft',join(docs,'producer-story.example.json'),src)
  const source=session(src)
  const before=source('inspect')
  const path=join(dir,'cues.json')
  writeFileSync(path,JSON.stringify({text:'Now'}))
  assert.equal(cli('library','get','title-offset',path).motion[1].text,'Now')
  const example=readFileSync(join(docs,'MOTION-LIBRARY.md'),'utf8').split('\x60\x60\x60json\n')[1].split('\x60\x60\x60')[0]
  const all=cli('library','list').map(({name},i)=>({name,start:i*120}))
  for(const [name,cues] of [['example',example],['all',JSON.stringify(all)]]){
    writeFileSync(path,cues)
    const {motion}=cli('library','build',path)
    const plan={name,version:'producer.author/1',expected:before.sha256,motion}
    const out=join(dir,name+'.produceredit')
    assert.equal(source('preview',{plan}).written,false)
    assert.equal(source('apply',{plan,out}).written,true)
    const reopened=session(out)('inspect')
    assert.equal(reopened.titles.length,before.titles.length+motion.length)
    assert.equal(reopened.titles.slice(before.titles.length).filter(t=>t.composition).length,JSON.parse(cues).length)
    assert.deepEqual(source('inspect'),before)
  }
})
