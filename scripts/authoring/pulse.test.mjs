import test from 'node:test'
import assert from 'node:assert/strict'
import {envelope} from './pulse.mjs'
test('audio envelopes align with sample peaks and respect native curve capacity',()=>{
  const pcm=Buffer.alloc(800*360)
  assert.throws(()=>envelope(pcm,360,30),/audible/)
  for(let j=1;j<360;j+=3)pcm.writeInt16LE(25000,j*800)
  const k=envelope(pcm,360,30,'scale',1,1.2)
  assert(k.length<=64)
  assert.equal(k[0].scale,1)
  assert.equal(k[1].scale,1.2)
  assert.equal(k.at(-1).offset,1)
  assert.throws(()=>envelope(pcm,360,30,'opacity',0,2))
})
