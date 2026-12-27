// Run against a private Producer Dev studio. This drives the saved editable
// run via Set Controls in the foreground desktop app, with no synthetic frames.
// With --warm, the same camera-only flight rehearses for two seconds, then the
// measured revision starts over. Every frame of that revision must arrive.
// Monitor tracks successful Rune surface submissions, not display refreshes.
import { execFileSync, spawn } from 'node:child_process'
import { closeSync, mkdirSync, openSync, readFileSync, realpathSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { setTimeout as wait } from 'node:timers/promises'

const load = file => JSON.parse(readFileSync(file, 'utf8'))
const save = (file, value) => writeFileSync(file, JSON.stringify(value, null, 2) + '\n')
const round = n => Math.round(n * 1000) / 1000
const pairId = value => value.revision + '/' + value.pts

function distribution(values) {
  if (!values.length) return null
  const sorted = [...values].sort((a,b) => a - b)
  const at = p => round(sorted[Math.ceil(p * sorted.length) - 1])
  return { p50: at(.50), p95: at(.95), p99: at(.99), max: at(1) }
}

function gaps(stamps) {
  const dt = stamps.slice(1).map((s,i) => (s - stamps[i]) * 1000)
  return { gapMs: distribution(dt), gapsOver50ms: dt.filter(v => v > 50).length,
    nonAdvancing: dt.filter(v => v <= 0).length }
}

function samplesFor(ticks, lane, width, height, seconds) {
  const ids = new Set(ticks.map(pairId))
  const samples = lane.filter(stamp => ids.has(pairId(stamp)))
  const byId = new Map(samples.map(s => [pairId(s), s]))
  const missing = ticks.flatMap((t,i) => byId.has(pairId(t)) ? [] : [i])
  const handoff = ticks.findIndex(t => byId.has(pairId(t)))
  const times = samples.map(s => s.at)
  const elapsed = times.at(-1) - times[0]
  return {
    byId,
    summary: {
      width, height, count: samples.length, missing, duplicates: samples.length - byId.size,
      firstReceivedIndex: handoff < 0 ? null : handoff,
      missingAfterFirst: handoff < 0 ? null : missing.filter(i => i > handoff).length,
      wrongSize: samples.filter(s => s.width !== width || s.height !== height).length,
      fpsOverRun: round(byId.size / seconds),
      fpsByDelivery: elapsed > 0 ? round((samples.length - 1) / elapsed) : null,
      latencyMs: distribution(samples.map(s => 1000 * (s.at - s.pts))),
      ...gaps(times),
    }
  }
}

function outputs(ticks, lanes, seconds) {
  const wide = samplesFor(ticks, lanes[0], 1920, 1080, seconds)
  const tall = samplesFor(ticks, lanes[1], 1080, 1920, seconds)
  const pairs = ticks.flatMap(t => {
    const a = wide.byId.get(pairId(t)), b = tall.byId.get(pairId(t))
    return a && b ? [{ at: Math.max(a.at, b.at), skew: Math.abs(a.at - b.at) }] : []
  })
  return {
    pairs: pairs.length, pairSkewMs: distribution(pairs.map(p => 1000 * p.skew)),
    ...gaps(pairs.map(p => p.at)),
    landscape: wide.summary, portrait: tall.summary,
  }
}

// Compare every sampled timestamp, including the first and last frames.
// Late callbacks can be present even when no transport deadlines were skipped.
export function analyze(trace, { show, duration, fps=30, revision=trace.measuredRevision }) {
  const ticks = trace.ticks.filter(t => t.playing && t.show === show &&
    (revision === undefined || t.revision === revision))
  if (ticks.length < 2) throw new Error('No moving Program frames found for ' + show)
  const first = ticks[0], last = ticks.at(-1)
  const before = trace.ticks[trace.ticks.indexOf(first) - 1]
  const seconds = duration / fps
  const submitted = new Set(ticks.map(pairId))
  const cameraPoses = new Set(ticks.filter(t => t.camera).map(t => JSON.stringify(t.camera)))
  const delivered = outputs(ticks, trace.delivered, seconds)
  const monitor = outputs(ticks, trace.monitor, seconds)
  const motion = gaps(ticks.map(t => t.motion))
  const schedule = gaps(ticks.map(t => t.pts))
  const result = {
    show, quality: trace.mode, fpsTarget: fps, expectedPairs: duration, seconds,
    measuredRevision: revision, rehearsal: trace.rehearsal ?? null,
    program: {
      submitted: ticks.length, unique: submitted.size, uniqueCameraPoses: cameraPoses.size,
      firstPosition: first.position, lastPosition: last.position,
      skippedDeadlines: before ? last.skipped - before.skipped : null,
      refused: before ? last.refused - before.refused : null,
      cpuMs: distribution(ticks.map(t => t.cpuMs)), ...schedule, motion,
      revisions: [...new Set(ticks.map(t => t.revision))],
    },
    traceContention: trace.traceContention,
    delivered, monitor,
  }
  const full = lane => lane.count === duration && !lane.duplicates && !lane.missing.length
    && !lane.wrongSize && !lane.nonAdvancing && Math.abs(lane.fpsByDelivery - fps) <= .1
  result.complete = fps === 30 && duration > 0 && trace.mode === 'cinema' && !trace.traceContention
    && submitted.size === duration && ticks.length === duration && cameraPoses.size > 1
    && !schedule.nonAdvancing && !motion.nonAdvancing && first.position < 1 / fps + .002
    && last.position > seconds - 1 / fps - .002 && last.position < seconds
    && result.program.skippedDeadlines === 0 && result.program.refused === 0
    && full(delivered.landscape) && full(delivered.portrait) && delivered.pairs === duration
  result.monitorComplete = full(monitor.landscape) && full(monitor.portrait)
  return result
}

// Repeating a live cue could trigger real activity. Only rehearse a single
// private, camera-path-only WorldLab flight. IPC rechecks the running state.
export function assertFlight(room, edit, set) {
  const show = set + '-run'
  const def = room.production.shows[show], segment = def?.segments?.[0]
  const seq = room.production.sequences[segment?.sequence]
  const cues = Object.values(room.showCues[show]?.flight ?? {})
  const empty = data => data != null && Object.keys(data).length === 0
  if (!['summit','new-york-elevated','manhattan-after-dark','elevated-camera-ride','break-shot-live'].includes(set)
      || def?.authority !== 'local' || def.set !== set || def.segments.length !== 1
      || segment?.id !== 'flight' || segment.layoutChanges?.length || !seq
      || ![room.inputs, seq.instances, seq.tracks, seq.cues, seq.audioRoutes,
        edit.clips, edit.assets, edit.titles].every(empty)
      || seq.placements.some(p => p.source !== 'camera')
      || edit.showRun?.set !== set || edit.showRun.show !== show
      || edit.showRun.segments.length !== 1 || edit.showRun.segments[0].segment !== 'flight'
      || cues.length < 2 || cues.some(c => !c.camera || c.stage || c.stageLook ||
        ![c.fields, c.visible, c.framing, c.hosts].every(empty))) {
    throw new Error('--warm is restricted to private WorldLab camera flights')
  }
}

export function assertPrivate(state, broadcast, clips) {
  if (state.recording !== false || state.editOnOutput || state.previewing
      || ['starting','recording','finalizing'].includes(state.take?.phase)
      || state.monkeyStaged || (state.programPlaying && state.programKind === 'show')
      || !['idle','failed','ended','closed'].includes(state.producerRtc?.phase ?? 'idle')
      || broadcast.active !== false || broadcast.show_open || broadcast.destinations?.length
      || clips.enabled !== false || clips.saving) {
    throw new Error('Select an idle, private, offline studio before switching the gallery')
  }
}

async function run(args) {
  const [roomPath, reportPath, ...options] = args
  if (!reportPath || !process.env.PRODUCER_DEV_BINARY) {
    throw new Error('PRODUCER_DEV_BINARY=/path/to/producer node world-desktop.mjs /path/to/Project/room /path/to/reports [--launch] [--warm] [--quit] [set-id ...]')
  }
  const room = realpathSync(roomPath)
  const editorial = () => load(join(room, 'Editorial/current.json'))
  const current = () => editorial().edit
  const saved = () => load(join(room, 'room.json'))
  const warm = options.includes('--warm')
  const sets = options.filter(name => !name.startsWith('--'))
  if (!sets.length) sets.push(current().showRun.set)
  if (sets.some(name => !/^[a-z0-9-]+$/.test(name))) throw new Error('Invalid set ID')
  if (warm) {
    const {edit,project} = editorial()
    const studio = saved()
    for (const set of sets) {
      const tab = [edit, ...project.tabs.filter(t => !t.closed).map(t => t.edit)]
        .find(e => e?.showRun?.set === set)
      if (!tab) throw new Error('Missing saved flight tab for ' + set)
      assertFlight(studio, tab, set)
    }
  }
  const binary = realpathSync(process.env.PRODUCER_DEV_BINARY)
  const reports = resolve(reportPath)
  mkdirSync(reports, { recursive: true })
  const env = {
    ...process.env, PRODUCER_DEV_OPEN_LOCAL_ROOM: '1', PRODUCER_NATIVE_ROOM_HOME: room,
    PRODUCER_NO_AUTO_CAPTURE: '1', PRODUCER_NO_AUTO_MICROPHONE: '1',
    PRODUCER_GRAPH_MODE: 'cinema', PRODUCER_DEV_FRAME_TRACE: '1',
  }
  let child
  if (options.includes('--launch')) {
    const log = openSync(join(reports, 'desktop.log'), 'a')
    child = spawn(binary, [], { env, detached: true, stdio: ['ignore', log, log] })
    child.unref()
    closeSync(log)
  }
  const send = request => {
    const raw = execFileSync(binary, ['--request', JSON.stringify(request)], {
      env, maxBuffer: 16 * 1024 * 1024, timeout: 15_000, stdio: ['ignore', 'pipe', 'pipe'],
    })
    const response = JSON.parse(raw)
    if (!response.ok) throw new Error(response.error ?? 'Request failed')
    return response
  }
  const trace = since => send({ op:'outputFrameTrace', since })
  let connected = false, app, cause
  for (let attempt = 0; attempt < 100 && !connected; ++attempt) {
    for (const path of [room, room + '/']) {
      env.PRODUCER_NATIVE_ROOM_HOME = path
      try { app = trace(1e30) } catch (e) {
        if (e.message.includes('PRODUCER_DEV_FRAME_TRACE')) throw e
        cause = e.stderr?.toString().slice(0,200) || e.message
        continue
      }
      if (child && app.pid !== child.pid) throw new Error('This room is already open. Attach instead.')
      connected = true
      break
    }
    if (!connected) {
      if (child && child.exitCode !== null) throw new Error('Dev exited. See desktop.log')
      await wait(300)
    }
  }
  if (!connected) throw new Error('Could not find a Producer Dev studio with frame tracing enabled. ' + cause)
  if (app.mode !== 'cinema') throw new Error('Set PRODUCER_GRAPH_MODE=cinema for the full resolution check')
  // IPC starts before the first Rune frame, which attaches the saved tabs.
  if (child) await wait(2500)
  for (const set of sets) {
    const mounted = () => saved().mountedSet === set && current().showRun?.set === set
    if (warm) assertPrivate(send({op:'state'}).state,
      send({op:'broadcastStatus'}).broadcast, send({op:'clipsStatus'}).clips)
    if (!mounted()) {
      send({ op:'sceneSelect', id:set })
      for (let attempt = 0; attempt < 80 && !mounted(); ++attempt) await wait(125)
      if (!mounted()) throw new Error('Studio and active timeline did not switch to ' + set)
    }
    const {edit, project} = editorial()
    const run = edit.showRun, segment = run?.segments?.[0]
    if (run?.set !== set || run.segments.length !== 1 || !segment?.duration || edit.fps !== 30 || segment.duration > 1800) {
      throw new Error('Expected one saved 30 Hz flight of up to a minute for ' + set)
    }
    const { show } = run
    const { duration } = segment
    await wait(3500)
    const play = () => {
      const active = editorial()
      if (active.project.active !== project.active || !mounted() || active.edit.revision !== edit.revision) {
        throw new Error('The selected timeline changed')
      }
      if (warm) assertFlight(saved(), active.edit, set)
      const revision = send({ op:'playLocalShow', show }).state?.programRevision
      if (!Number.isSafeInteger(revision)) throw new Error('Missing flight revision')
      return revision
    }
    let rehearsal = null
    if (warm) {
      rehearsal = { revision: play(), waitMs: 2000 }
      console.log('Rehearsing', show, 'for', rehearsal.waitMs, 'ms before full restart')
      await wait(rehearsal.waitMs)
    }
    const baseline = trace(1e30)
    const revision = play()
    if (rehearsal && revision !== rehearsal.revision + 1) throw new Error('Flight did not restart cleanly')
    console.log('Playing', show, edit.name, duration, 'frames in Dev pid', app.pid)
    await wait(1000 * duration / edit.fps + 1200)
    const frames = trace(baseline.hostTime - .5)
    frames.measuredRevision = revision
    frames.rehearsal = rehearsal
    frames.traceContention -= baseline.traceContention
    save(join(reports, set + '.trace.json'), frames)
    const result = analyze(frames, { show, duration, fps:edit.fps })
    result.timeline = edit.name
    result.tabId = project.active
    result.tabActiveAtEnd = editorial().project.active === result.tabId
    result.complete &&= result.tabActiveAtEnd
    result.uiHandoffsOnBoth = result.monitor.pairs > 0
    result.cues = Object.keys(segment.cues ?? {}).length
    save(join(reports, set + '.json'), result)
    console.log(JSON.stringify({
      show, complete: result.complete, paired: result.delivered.pairs,
      monitor: result.monitor.pairs, tabId: result.tabId, tabActiveAtEnd: result.tabActiveAtEnd,
      program: result.program,
      gapMs: result.delivered.gapMs, over50ms: result.delivered.gapsOver50ms,
    }))
    if (!result.complete) process.exitCode = 1
  }
  if (child && options.includes('--quit') && child.exitCode === null && trace(1e30).pid === child.pid) {
    send({ op:'quit' })
  }
}

if (process.argv[1] && fileURLToPath(import.meta.url) === resolve(process.argv[1])) {
  await run(process.argv.slice(2))
}
