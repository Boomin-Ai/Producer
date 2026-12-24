import test from 'node:test'
import assert from 'node:assert/strict'
import {validateSheet} from './websheet.mjs'
test('web sheet rejects fractional cells, invalid rates and over-budget textures',()=>{
 const spec={width:320,height:152,columns:8,frames:60,fps:30}
 validateSheet(spec)
 for(const d of [{width:0},{columns:2.2},{frames:257},{fps:121},{fps:0},{width:800},{height:508},{columns:61}]){
   assert.throws(()=>validateSheet({...spec,...d}))
 }
})
