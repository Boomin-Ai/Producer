import {test} from 'node:test'
import assert from 'node:assert/strict'
import {execFileSync} from 'node:child_process'
import {join} from 'node:path'
import {reference} from './references.mjs'
import {applyMotion} from './motion.mjs'
test('all reference compositions compile without external media',()=>{
  const {timelines,sets}=reference()
  for(const {id,cues} of timelines){
    const {motion,fps}=reference(id)
    assert.ok(motion.length)
    assert.equal(applyMotion({edit:{fps,titles:[],clips:[]}},motion).edit.titles.length,cues.length)
    assert.equal(reference(id,cues[0]).motion.length,1)
  }
  for(const id of sets)assert.equal(reference(id).op,'authorSet')
  assert.throws(()=>reference('../file'))
})
test('default MCP and CLI agree on timeline and set references',()=>{
  const cli=join(import.meta.dirname,'../producer.mjs')
  const args=[{}, {name:'undertow',cue:'east'}, {name:'resonance'}]
  const input=args.map((a,id)=>JSON.stringify({jsonrpc:'2.0',id,method:'tools/call',params:{name:'producer_reference',arguments:a}})).join('\n')+'\n'
  const replies=execFileSync(process.execPath,[cli,'serve','unused',import.meta.dirname],{input,encoding:'utf8'}).trim().split('\n').map(JSON.parse)
  for(const [i,a] of args.entries()) assert.deepEqual(JSON.parse(replies[i].result.content[0].text),JSON.parse(execFileSync(process.execPath,[cli,'reference',...Object.values(a)])))
})
