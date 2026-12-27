import test from 'node:test'
import assert from 'node:assert/strict'
import { analyze, assertFlight, assertPrivate } from './world-desktop.mjs'

const request = { show: 'test-run', duration: 600 }
function flight() {
  const ticks = Array.from({ length: 601 }, (_, n) => ({
    pts: 40 + n / 30, revision: 2, position: (n - .5) / 30, motion: (n - .5) / 30,
    cpuMs: 1, skipped: 1, refused: 0, playing: n > 0, show: 'test-run', camera: { eye: [n, 0, 0] },
  }))
  const delivered = [0,1].map(i => ticks.map(({pts,revision}) => ({
    pts, revision, at: pts + .01 * (1 + i), width: i ? 1080 : 1920, height: i ? 1920 : 1080,
  })))
  return { ticks, delivered, monitor:structuredClone(delivered), mode:'cinema', traceContention:0 }
}

test('Full studio check matches the two callbacks and counts Rune handoffs separately', () => {
  const trace = flight()
  trace.monitor[0].splice(5,1)
  const report = analyze(trace, request)
  assert.equal(report.complete,true)
  assert.equal(report.monitorComplete,false)
  assert.equal(report.monitor.pairs,599)
  assert.equal(report.delivered.pairs,600)
  assert.equal(report.delivered.landscape.fpsByDelivery,30)
  assert.equal(report.delivered.pairSkewMs.max,10)
})

test('Dropped, stale, duplicate or downsized program buffers cannot pass', () => {
  for (const mutate of [
    t => t.delivered[1].splice(3,1),
    t => {t.delivered[0][4].revision++},
    t => t.delivered[0].push(t.delivered[0][8]),
    t => {t.delivered[1][3].height=1080},
    t => {t.mode='live'},
    t => {t.ticks[600].skipped++},
    t => {t.ticks[600].refused++},
    t => {t.ticks[4].motion=t.ticks[3].motion},
    t => {for (const tick of t.ticks) tick.camera=null},
  ]) {
    const trace = flight()
    mutate(trace)
    assert.equal(analyze(trace, request).complete,false, String(mutate))
  }
})

test('A late pair still reports its stall when every frame is delivered', () => {
  const trace = flight()
  trace.delivered[1][10].at += .029
  const report = analyze(trace, request)
  assert.equal(report.delivered.gapsOver50ms,1)
  assert.equal(report.delivered.portrait.gapMs.max,62.333)
})

test('Rehearsal never fills in missing frames of the measured restart', () => {
  const trace = flight()
  trace.ticks[0].playing = true
  trace.ticks[0].revision = 1
  trace.measuredRevision = 2
  for (const pair of [trace.monitor, trace.delivered]) {
    for (const lane of pair) lane[0].revision = 1
  }
  const report = analyze(trace, request)
  assert.equal(report.complete, true)
  assert.equal(report.program.submitted, 600)
  trace.delivered[0].splice(1, 1)
  assert.equal(analyze(trace,request).complete, false)
  assert.throws(() => analyze(trace,{ ...request, revision:3 }), /No moving Program/)
})

test('Only a local camera flight without media, routes or triggers can be rehearsed', () => {
  for (const set of ['summit','elevated-camera-ride','break-shot-live']) {
    const show = set + '-run'
    const shot = { camera:{}, fields:{}, visible:{}, framing:{}, hosts:{} }
    const edit = { clips:[], assets:{}, titles:[], showRun:{set, show, segments:[{segment:'flight'}]} }
    const room = {
      inputs:{}, showCues:{[show]:{flight:{0:shot,67:shot}}}, production:{
        shows:{[show]:{set, authority:'local', segments:[{id:'flight',sequence:'fly'}]}},
        sequences:{fly:{instances:[],tracks:[],cues:[],audioRoutes:[],placements:[{source:'camera'}]}},
      }
    }
    assert.doesNotThrow(() => assertFlight(room,edit,set))
    for (const mutate of [
      (r,e) => e.clips.push({}),
      r => { r.inputs.capture = {} },
      r => { r.production.shows[show].authority = 'remote' },
      r => r.production.shows[show].segments.push({id:'extra'}),
      r => r.production.sequences.fly.cues.push({}),
      r => r.production.sequences.fly.audioRoutes.push({}),
      r => { r.production.sequences.fly.placements[0].source = 'music' },
      r => { r.showCues[show].flight[0].fields.play = true },
    ]) {
      const r = structuredClone(room), e = structuredClone(edit)
      mutate(r,e)
      assert.throws(() => assertFlight(r,e,set), /restricted/)
    }
  }
})

test('A warm switch refuses active sessions before changing scenes', () => {
  const state = { recording:false, producerRtc:{phase:'idle'} }
  const b = { active:false, destinations:[] }, c = { enabled:false }
  assert.doesNotThrow(() => assertPrivate(state,b,c))
  for (const patch of [
    { producerRtc:{phase:'connected'} }, { programPlaying:true, programKind:'show' },
    { recording:true }, { take:{phase:'starting'} }, { previewing:true },
  ]) assert.throws(() => assertPrivate({...state, ...patch},b,c), /private/)
  assert.throws(() => assertPrivate(state,{...b,show_open:true},c), /private/)
  assert.throws(() => assertPrivate(state,{...b,active:true},c), /private/)
  assert.throws(() => assertPrivate(state,b,{enabled:true}), /private/)
})
