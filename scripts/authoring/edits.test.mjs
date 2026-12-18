import {test} from 'node:test'
import assert from 'node:assert/strict'
import {applyEdits, editExamples} from './edits.mjs'

function fixture(){
  const base = {duration:150,start:0,sourceIn:0,gainDb:0,fadeIn:2,fadeOut:2,videoIn:2,videoOut:2}
  return {edit:{lanes:{},titles:[],fps:30,groups:[['host','vo']],assets:{
    av:{audio:true,video:true,frames:300},
    speech:{audio:true,video:false,frames:90,words:[{text:'hello',start:5,end:14},{text:'world',start:17,end:50}]}
  },clips:[
    {...base,id:'host',lane:1,asset:'av'},
    {...base,id:'music',lane:-1,asset:'av',sourceIn:30},
    {...base,id:'vo',lane:-2,asset:'speech',start:20,duration:20,sourceIn:10}
  ]}}
}
test('documented edits preserve offsets, group, fades and clip transcript boundaries',()=>{
  const p=fixture()
  applyEdits(p,editExamples.filter(o=>o.op!=='select'))
  const [host,music,,tail]=p.edit.clips
  assert.deepEqual([host.duration,host.fadeOut,tail.fadeIn,tail.sourceIn,tail.duration],[26,0,0,30,22])
  assert.equal(host.portrait.x,0.2)
  assert.deepEqual(p.edit.groups[0],['host','vo','host-tail'])
  assert.deepEqual(music.transform.keys.map(k=>[k.at,k.value]),[[44,-8],[50,-18],[69,-18],[75,-8]])
  const t=p.edit.titles[0]
  assert.deepEqual([t.start,t.duration,t.text],[20,20,'hello world'])
})
test('invalid batches never mutate input',()=>{
  const p=fixture()
  p.edit.lanes[3]={locked:true}
  p.edit.clips.push({...p.edit.clips[0],id:'b',start:150})
  const before=structuredClone(p)
  for(const op of [
    {op:'move',id:'host',start:20},
    {op:'move',id:'host',start:0,lane:3},
    {op:'split',id:'host',at:1,right:'tail'},
    {op:'split',id:'host',at:10,right:'b'},
    {op:'trim',id:'host',start:0,duration:10,sourceIn:291},
    {op:'gain',id:'host',db:25},
    {op:'unknown',id:'host'}
  ]) {
    assert.throws(()=>applyEdits(p,[editExamples[4],op]))
    assert.deepEqual(p,before)
  }
})
test('selects spoken takes with handles before captioning and keeps grade editable',()=>{
  const p=fixture()
  p.edit.groups=[]
  p.edit.assets.speech.words=[{text:'One',start:11,end:14},{text:'two',start:23,end:27}]
  applyEdits(p,[{op:'grade',id:'host',exposure:.25},{op:'select',id:'vo',gap:6,pad:1}])
  assert.equal(p.edit.clips[0].grade.exposure,.25)
  assert.deepEqual(p.edit.clips.slice(2).map(c=>[c.start,c.duration,c.sourceIn]),[[20,5,10],[25,6,22]])
  assert.throws(()=>applyEdits(p,[{op:'grade',id:'host',warmth:2}]))
})
