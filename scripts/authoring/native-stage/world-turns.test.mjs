import test from 'node:test'
import assert from 'node:assert/strict'
import {animateActor,cameraRun,pickActor} from './world-motion.mjs'

const actor={id:'car',position:[0,0,0],pickSize:[2,2,12],heading:[[0,0],[1,90]],emissionTrack:[[0,.2],[.3,2],[1,0]]}
const recipe={duration:1,actors:[actor]}
const parts=()=>[1,-1].map(z=>({id:z===1?'cab':'tail',position:[0,0,z]}))
test('a turning assembly shares one pivot, a strip light and an oriented pick box',()=>{
 const scene={},o=parts()
 animateActor(scene,o,actor,recipe)
 const last=(target,property)=>scene.graph.bindings.find(b=>b.target===target&&b.property===property).to
 assert.equal(last('cab','x'),1)
 assert.equal(last('tail','rotateY'),90)
 assert.equal(last('tail','emission'),2)
 assert.equal(scene.graph.bindings.find(b=>b.target==='tail'&&b.property==='x').from,-1)
 const ray={origin:[5,0,10],direction:[0,0,-1]}
 assert.equal(pickActor(recipe,{...ray,time:0}),null)
 assert.ok(Math.abs(pickActor(recipe,{...ray,time:1}).distance-9)<1e-5)
})
test('constant rotation is applied without graph animation and malformed keys fail',()=>{
 const scene={},o=parts()
 animateActor(scene,o,{...actor,heading:[[0,90]],emissionTrack:[[0,.3]]},recipe)
 assert.equal(scene.graph,undefined)
 assert.equal(o[0].position[0],1)
 assert.equal(o[0].emission,.3)
 for(const bad of [{heading:[[0,1],[0,2]]},{heading:[[0,NaN]]},{emissionTrack:[[0,3]]},{heading:[]}]){
   assert.throws(()=>animateActor({},parts(),{...actor,...bad},recipe))
 }
})
test('a hard camera cut holds the preceding odd frame and preserves timing',()=>{
 const lens={time:0,eye:[0,0,4],target:[0,0,0]}
 const next={...lens,eye:[4,0,0],time:.4,cut:true}
 const {cues,schedule}=cameraRun([lens,next],1)
 assert.deepEqual(cues[schedule[10]],cues[schedule[11]])
 assert.deepEqual(cues[schedule[12]].camera.eye,next.eye)
 assert.throws(()=>cameraRun([lens,{...next,time:.5}],1))
})
