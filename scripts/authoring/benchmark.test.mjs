import test from 'node:test'
import assert from 'node:assert/strict'
import {playbackReport} from './benchmark.mjs'

const log=`example prepared=false
play Playback test frame=210/210 views=[210, 210] clock=true [("Last play L / P", "30.0 / 30.0 fps · target 30"), ("Frames", "210 / 210 drawn · 0 / 0 missed"), ("Pacing", "0 gaps · 37 ms max"), ("A/V clock", "1f peak · 0 resyncs")]
delivery surfaces=[(Some([1920, 1080]), None), (Some([1080, 1920]), None)]
done`
test('dual presentation counters distinguish delivery from draws',()=>{
 assert.equal(playbackReport(log).sustained,true)
 const r=playbackReport(log.replace('210 drawn · 0 / 0','208 drawn · 0 / 2'))
 assert.equal(r.sustained,false)
 assert.deepEqual(r.portrait,{fps:30,drawn:208,missed:2})
 assert.equal(r.peakDriftFrames,1)
 assert.throws(()=>playbackReport(log.replace('prepared=false','prepared=true')))
 assert.throws(()=>playbackReport(log.replace('done','')))
})
