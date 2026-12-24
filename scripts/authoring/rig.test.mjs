import test from 'node:test'
import assert from 'node:assert/strict'
import {execFileSync} from 'node:child_process'
import {fileURLToPath} from 'node:url'
import {applyMotion} from './motion.mjs'

test('rig produces deterministic editable paths with no time gaps or raster inputs', () => {
  const bake = () => JSON.parse(execFileSync(process.execPath,[
    fileURLToPath(new URL('../producer.mjs', import.meta.url)), 'rig',
    fileURLToPath(new URL('flag.rig.json', import.meta.url))
  ], {encoding:'utf8'})).motion
  const output = bake()
  assert.deepEqual(output, bake())
  const {edit} = applyMotion({edit:{clips:[], titles:[]}},output)
  let frame=0
  const changed=new Set()
  for (const cue of edit.titles) {
    assert.equal(cue.start,frame)
    frame += cue.duration
    const {layers} = cue.style.motion.composition
    assert.deepEqual(layers.map(l=>l.id),['sleeve','scarf'])
    for(const layer of layers) {
      assert.equal(layer.kind,'path')
      assert.equal(layer.nodes.length,layer.pose.length)
      if(cue.duration>1){
        assert.deepEqual(layer.keys.map(k=>k.at),[0,cue.duration-1])
        if(JSON.stringify(layer.nodes)!==JSON.stringify(layer.pose)) changed.add(layer.id)
      }
    }
  }
  assert.equal(frame,60)
  assert.equal(changed.size,2)
})
