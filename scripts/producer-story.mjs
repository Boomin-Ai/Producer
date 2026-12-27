#!/usr/bin/env node
/**
 * Editable Producer Motion drafts for an installed Apple Silicon app.
 * Only Node built-ins. Accept JSON data, never code, links or studio paths.
 * See docs/PRODUCER-STORY.md for the plan format and examples.
 */
import {createHash, randomUUID} from 'node:crypto'
import * as fs from 'node:fs'
import path from 'node:path'
import properties from './authoring/native-properties.mjs'

const usage = `producer-story.mjs inspect SOURCE.produceredit
producer-story.mjs words SOURCE.produceredit LANE
producer-story.mjs check PLAN.json [SOURCE.produceredit]
producer-story.mjs draft PLAN.json NEW.produceredit [SOURCE.produceredit]
producer-story.mjs cue PLAN.json COMPOSITION_ID NEW.produceredit`
const maxBytes = 8 * 1024 * 1024
const hash = /^[0-9a-f]{64}$/
const id = /^[a-z][a-z0-9-]{0,63}$/
const unit = [0, 1]
const placement = {x: unit, y: unit, size: [0.01, 0.30]}
const graphics = {...placement, opacity: unit}
export const motionKinds = Object.freeze(properties.kinds)
export const layerBounds = Object.freeze(properties.layerBounds)
function requireThat(ok, reason) {
  if (!ok) throw new Error(reason)
}
function list(value, min, max, where) {
  requireThat(Array.isArray(value) && value.length >= min && value.length <= max,
    `${where} needs ${min}–${max} items`)
  return value
}
function fields(obj, names, where) {
  requireThat(obj && typeof obj === 'object' && !Array.isArray(obj), `Expected an object at ${where}`)
  for (const k of Object.keys(obj)) {
    requireThat(names.includes(k), `Unknown field ${where}.${k}`)
  }
}
function range(value, [low, high], where) {
  requireThat(Number.isFinite(value) && value >= low && value <= high, `${where} must be ${low}–${high}`)
}
function int(value, min, max, where) {
  requireThat(Number.isSafeInteger(value), `${where} must be an integer`)
  range(value, [min, max], where)
  return value
}
function label(value, bytes, where) {
  requireThat(typeof value === 'string' && value.trim() && !/\p{Cc}/u.test(value)
    && Buffer.byteLength(value) <= bytes, `Invalid ${where} (up to ${bytes} UTF-8 bytes)`)
}
function oneOf(value, options, where) {
  requireThat(options.includes(value), `Invalid ${where}. Choose ${options.join(', ')}`)
}
function color(value, where) {
  requireThat(typeof value === 'string' && /^#[0-9a-fA-F]{6}$/.test(value), `${where} must use #RRGGBB`)
}
function bounded(obj, limits, where) {
  for (const [k, bounds] of Object.entries(limits)) {
    if (Object.hasOwn(obj, k)) range(obj[k], bounds, where + '.' + k)
  }
}
function keys(items, duration, bounds, where) {
  const seen = new Set()
  for (const key of list(items, 0, 64, where)) {
    fields(key, ['at', 'value', 'property', 'easing'], where)
    oneOf(key.property, Object.keys(bounds), where + '.property')
    int(key.at, 0, duration - 1, where + '.at')
    range(key.value, bounds[key.property], where + '.value')
    if ('easing' in key) requireThat(typeof key.easing === 'string' &&
      /^(linear|ease|hold|bezier-\d{3}-\d{3})$/.test(key.easing), 'Invalid easing in ' + where)
    const token = key.property + '/' + key.at
    requireThat(!seen.has(token), `Duplicate ${where} key ${token}`)
    seen.add(token)
  }
}
export function composition(cue) {
  const controls = new Set()
  const ids = new Set()
  for (const layer of list(cue.layers, 1, 16, 'layers')) {
    fields(layer, ['id', 'kind', 'travelOrigin', 'shutter', 'blend', 'color', 'accent', 'keys', 'nodes', 'pose', 'brush', 'invert', 'strokeOnly', 'form', 'finish', 'environment', 'lockSpacing', ...Object.keys(layerBounds)], 'layer')
    requireThat(typeof layer.id === 'string' && /^[A-Za-z0-9_-]{1,32}$/.test(layer.id)
      && !ids.has(layer.id), 'Invalid or duplicate layer ID')
    ids.add(layer.id)
    oneOf(layer.kind, motionKinds, 'layer.kind')
    if ('travelOrigin' in layer) {
      requireThat(['lightWheel','clock','evolution'].includes(layer.kind), 'Travel origin requires a moving object or clock')
      range(layer.travelOrigin, [-1e9, 1e9], 'travelOrigin')
    }
    if (layer.kind === 'clock' && 'speed' in layer) range(layer.speed, [0, 4], 'simulation rate')
    if (['lightWheel','evolution'].includes(layer.kind) && 'speed' in layer) range(layer.speed, [0, 10], 'wheel speed')
    const params = properties.wheelProperties[layer.kind]
    if (params) {
      requireThat(!controls.has(layer.kind), 'Duplicate Light Wheel control ' + layer.kind)
      controls.add(layer.kind)
      requireThat(!layer.shutter && !layer.lockSpacing && (!layer.blend || layer.blend === 'normal'),
        'Light Wheel controls use the shared scene blend and clock')
    }
    if ('lockSpacing' in layer) requireThat(typeof layer.lockSpacing === 'boolean', 'Invalid lockSpacing')
    if ('environment' in layer) {
      requireThat(layer.kind === 'path', 'Only paths accept lighting probes')
      const colors = list(layer.environment, 0, 256, 'environment')
      requireThat(colors.length % 16 === 0, 'Expected complete 4 by 4 lighting probes')
      for (const sample of colors) color(sample, 'environment color')
    }
    if (layer.kind === 'path' && !('form' in layer)) {
      if ('finish' in layer) {
        oneOf(layer.finish, ['', 'gloss', 'glass', 'chrome'], 'path finish')
        requireThat(!layer.finish || !layer.strokeOnly, 'Only filled paths accept a finish')
      }
    } else if ('form' in layer || 'finish' in layer) {
      requireThat(layer.kind === 'solid', 'Only solids take form and finish')
      if ('form' in layer) oneOf(layer.form, ['', 'play', 'tile', 'key', 'heart', 'ring', 'star', 'arrow', 'triangle', ...'ABCDEFGHIJKLMNOPQRSTUVWXYZ'], 'form')
      if ('finish' in layer) oneOf(layer.finish, ['', 'glass', 'chrome'], 'finish')
    }
    const vector = layer.kind === 'path' || layer.kind === 'mask'
    if (vector) {
      const domain = [-4, 4]
      const nodes = list(layer.nodes, 3, 32, 'nodes')
      const pose = 'pose' in layer ? list(layer.pose, nodes.length, nodes.length, 'pose') : []
      for (const node of [...nodes, ...pose]) {
        fields(node, ['x', 'y', 'incoming', 'outgoing'], 'node')
        range(node.x, domain, 'node.x')
        range(node.y, domain, 'node.y')
        for (const handle of ['incoming', 'outgoing']) {
          if (!(handle in node)) continue
          for (const n of list(node[handle], 2, 2, handle)) range(n, domain, handle)
        }
      }
    } else requireThat(!('nodes' in layer || 'pose' in layer), 'Only paths and masks accept nodes or a pose')
    if ('brush' in layer) {
      requireThat(layer.kind === 'path', 'Only paths accept brush')
      range(layer.brush, [0, 1], 'brush')
    }
    for (const [flag, kind] of [['invert', 'mask'], ['strokeOnly', 'path']]) {
      if (flag in layer) requireThat(layer.kind === kind && typeof layer[flag] === 'boolean', 'Invalid ' + flag)
    }
    if ('shutter' in layer) int(layer.shutter, 0, 360, 'layer.shutter')
    if ('blend' in layer) oneOf(layer.blend, ['iris', 'mask'].includes(layer.kind)
      ? ['normal'] : ['normal', 'screen', 'multiply', 'add', 'difference'], 'layer.blend')
    bounded(layer, layerBounds, layer.id)
    for (const k of ['color', 'accent']) if (k in layer) color(layer[k], layer.id + '.' + k)
    if ('keys' in layer) {
      const allowed = params ? Object.fromEntries(params.map(k=>[k,layerBounds[k]])) : layerBounds
      if (layer.kind === 'clock') allowed.speed = [0, 4]
      if (['lightWheel','evolution'].includes(layer.kind)) allowed.speed = [0, 10]
      keys(layer.keys, cue.duration, allowed, layer.id)
    }
  }
  requireThat(!controls.size || (controls.has('lightWheel') !== controls.has('evolution')), 'Add a lightWheel or evolution layer to this composition, one only')
  return {seed: int('seed' in cue ? cue.seed : 0, 0, 0xffffffff, 'seed'), layers: cue.layers}
}

const textFields = ['font', 'align', 'backgroundColor', 'stroke', 'shadow', 'uppercase']
const sharedFields = ['id', 'text', 'start', 'duration', 'design', 'x', 'y', 'size', 'opacity',
  'keys', 'portrait', 'animation']
function title(cue, fps) {
  const design = cue?.design
  oneOf(design, ['title', 'caption', 'spoken', 'wind', 'orbit', 'composition'], 'design')
  const art = design === 'composition'
  const caption = design === 'spoken' || design === 'caption'
  const extra = art ? ['seed', 'layers'] : [...textFields, 'color', 'background']
  if (design === 'spoken') extra.push('beats', 'accent')
  if (design === 'wind' || design === 'orbit') extra.push('accent', 'label')
  fields(cue, [...sharedFields, ...extra], 'cue')
  requireThat(typeof cue.id === 'string' && id.test(cue.id) && !['prototype', 'constructor'].includes(cue.id),
    'Cue ID must be 1–64 lowercase letters, digits or hyphens, beginning with a letter')
  const start = int(cue.start, 0, fps * 86400 - 1, cue.id + '.start')
  const duration = int(cue.duration, 1, fps * 86400 - start, cue.id + '.duration')
  requireThat(typeof cue.text === 'string' && Buffer.byteLength(cue.text) <= 512, 'Cue text must fit 512 bytes')
  for (const line of list(cue.text.split('\n'), 1, 3, 'lines')) label(line, 512, 'cue text')
  bounded(cue, graphics, cue.id)
  if ('portrait' in cue) {
    fields(cue.portrait, Object.keys(placement), 'portrait')
    for (const [k, bounds] of Object.entries(placement)) range(cue.portrait[k], bounds, 'portrait.' + k)
  }
  for (const k of ['color', 'accent', 'backgroundColor']) if (k in cue) color(cue[k], k)
  for (const k of ['shadow', 'stroke', 'background', 'uppercase']) {
    if (k in cue) requireThat(typeof cue[k] === 'boolean', k + ' must be boolean')
  }
  if ('font' in cue) oneOf(cue.font, ['bold', 'sans', 'serif', 'mono', 'italic'], 'font')
  if ('align' in cue) oneOf(cue.align, ['left', 'right', 'center'], 'align')
  if ('keys' in cue) keys(cue.keys, duration, graphics, cue.id)
  if ('animation' in cue) {
    fields(cue.animation, ['enter', 'exit', 'repeat'], 'animation')
    for (const [phase, spec] of Object.entries(cue.animation)) {
      fields(spec, ['frames', 'kind'], phase)
      const loop = phase === 'repeat'
      oneOf(spec.kind, loop ? ['pulse', 'float', 'swing', 'spin', 'breathe', 'blink']
        : ['fade', 'left', 'right', 'up', 'down', 'zoomIn', 'zoomOut', 'pop', 'spin', 'flip', 'swing',
          'squash', 'drop', 'rise'], phase)
      int(spec.frames, loop ? 3 : 1, 3600, phase + '.frames')
    }
  }
  const style = {}
  for (const k of [...textFields, 'opacity', 'keys', 'portrait', 'animation']) if (k in cue) style[k] = cue[k]
  if (art) {
    style.motion = {design, composition: composition(cue)}
  } else if (design !== 'title' && design !== 'caption') {
    style.motion = {design, accent: cue.accent, label: cue.label}
    if ('label' in cue && cue.label !== '') label(cue.label, 48, 'Motion label')
    if (design === 'spoken') {
      const beats = list(cue.beats, 1, 64, 'beats')
      requireThat(beats.length === cue.text.trim().split(/\s+/u).length, 'Use one onset per spoken word')
      beats.forEach((beat, i) => int(beat, beats[i - 1] ?? 0, duration - 1, 'beat'))
      style.motion.beats = beats
    }
  }
  return {
    id: cue.id, kind: caption ? 'caption' : 'title', text: cue.text, start, duration,
    x: cue.x ?? 0.5, y: cue.y ?? (caption ? 0.8 : 0.5),
    size: cue.size ?? (art ? 0.1 : caption ? 0.05 : 0.075),
    color: cue.color ?? '#FFFFFF', background: cue.background ?? caption, style,
  }
}

function fileReader(file, read) {
  const fd = fs.openSync(file, fs.constants.O_RDONLY | fs.constants.O_NOFOLLOW | fs.constants.O_NONBLOCK)
  try {
    const stat = fs.fstatSync(fd)
    requireThat(stat.isFile(), 'Expected a regular file')
    return read(fd, stat.size)
  } finally {
    fs.closeSync(fd)
  }
}
function checkTree(root) {
  let count = 0
  function visit(v, depth) {
    requireThat(depth <= 32 && ++count <= 1048576, 'Document too complex')
    if (v && typeof v === 'object') {
      for (const [k, value] of Object.entries(v)) {
        requireThat(!['__proto__', 'prototype', 'constructor'].includes(k), 'Reserved property')
        visit(value, depth + 1)
      }
    } else if (typeof v === 'number') {
      requireThat(Number.isFinite(v) && Math.abs(v) <= Number.MAX_SAFE_INTEGER, 'Unsafe number')
    } else if (typeof v === 'string') {
      requireThat(v.isWellFormed() && Buffer.byteLength(v) <= 65536, 'Invalid or oversized string')
    }
  }
  visit(root, 0)
}
function json(file, limit = maxBytes) {
  return fileReader(file, (fd, size) => {
    requireThat(size <= limit, 'Document too large')
    const bytes = fs.readFileSync(fd)
    requireThat(bytes.length === size, 'File changed during read')
    const value = JSON.parse(new TextDecoder('utf-8', {fatal: true}).decode(bytes))
    checkTree(value)
    return {value, sha256: createHash('sha256').update(bytes).digest('hex')}
  })
}
function laneNumber(lane) {
  requireThat(int(lane, -8, 8, 'lane') !== 0, 'Lane zero does not exist')
  return lane
}
function source(dir) {
  requireThat(fs.lstatSync(dir).isDirectory() && fs.lstatSync(path.join(dir, 'media')).isDirectory(),
    'Use a portable .produceredit folder with a real media directory')
  const {value, sha256} = json(path.join(dir, 'edit.json'), maxBytes + 256)
  fields(value, ['version', 'project', 'edit'], 'manifest')
  const {edit, project, version} = value
  requireThat(project ? version === 'producer.project/2' : version === 'producer.editorial/1',
    'Unsupported project version')
  if (project) {
    fields(project, ['id','name','active','tabs','favorites','quality','exact_scrub'], 'project')
    const tabs = list(project.tabs, 1, 64, 'tabs')
    requireThat(tabs.filter(t => t.id === project.active && !t.closed && !t.edit).length === 1,
      'Missing active tab')
  }
  fields(edit, ['name','revision','fps','clips','assets','titles','lanes','groups'], 'edit')
  int(edit.fps, 1, 120, 'source fps')
  label(edit.name, 256, 'source name')
  list(edit.clips, 0, 4096, 'clips')
  list(edit.titles ?? [], 0, 4096, 'titles')
  const media = new Set()
  for (const [key, asset] of list(Object.entries(edit.assets), 0, 4096, 'assets')) {
    requireThat(asset.id === key && id.test(key) && typeof asset.hash === 'string' && hash.test(asset.hash),
      'Invalid asset or SHA-256')
    int(asset.frames, 1, edit.fps * 86400, 'asset frames')
    let previous = 0
    for (const w of asset.words ?? []) {
      label(w.text, 4096, 'transcript')
      previous = int(w.start, previous, asset.frames - 1, 'word start')
      int(w.end, previous + 1, asset.frames, 'word end')
    }
    media.add(asset.hash)
  }
  for (const clip of edit.clips) {
    laneNumber(clip.lane)
    requireThat(Object.hasOwn(edit.assets, clip.asset), 'Unknown clip asset')
    int(clip.start, 0, edit.fps * 86400, 'clip start')
    int(clip.sourceIn ?? 0, 0, edit.fps * 86400, 'clip sourceIn')
    int(clip.duration, 1, edit.fps * 86400 - clip.start, 'clip duration')
    requireThat((clip.sourceIn ?? 0) + clip.duration <= edit.assets[clip.asset].frames,
      'Clip exceeds the source duration')
  }
  return {dir: fs.realpathSync(dir), media, edit, project, sha256}
}

// Match Edit::audible. Source words are stored in asset frames. Project each
// occurrence independently, including trims and repeated uses of an asset.
function words(edit, lane) {
  laneNumber(lane)
  const state = edit.lanes?.[lane]
  if (state?.muted || (!state?.solo && Object.values(edit.lanes ?? {}).some(l => l.solo))) return []
  const result = []
  for (const clip of edit.clips) {
    const asset = edit.assets[clip.asset]
    if (clip.lane !== lane || clip.muted || !asset.audio) continue
    const first = clip.sourceIn ?? 0
    for (const word of asset.words ?? []) {
      if (word.start >= first + clip.duration) break
      if (word.end <= first) continue
      const start = clip.start + Math.max(0, word.start - first)
      const end = clip.start + Math.min(clip.duration, word.end - first)
      requireThat(result.length < 65536, 'Too many speech spans on this lane')
      result.push({clip: clip.id, start, end, text: word.text.trim()})
    }
  }
  return result.sort((a,b) => a.start - b.start)
}
function captions(edit, spec) {
  fields(spec, ['lane', 'maxWords', 'maxGapFrames', 'accent'], 'autoCaptions')
  if ('accent' in spec) color(spec.accent, 'accent')
  const max = int(spec.maxWords ?? 5, 1, 64, 'maxWords')
  const gap = int(spec.maxGapFrames ?? Math.ceil(edit.fps / 2), 0, edit.fps * 86400, 'maxGapFrames')
  const spans = words(edit, spec.lane)
  requireThat(spans.length, 'No audible transcript on this lane. Transcribe the sources first.')
  const cues = []
  let group = []
  function flush() {
    const start = group[0].start
    const end = Math.max(...group.map(w => w.end))
    // Phrase-level transcripts have no individual word timing. Do not
    // invent it or highlight the wrong word.
    const timed = group.every(w => !/\s/u.test(w.text))
    const cue = {
      id: 'speech-' + (cues.length + 1), design: timed ? 'spoken' : 'caption',
      text: group.map(w => w.text).join(' '), start, duration: end - start,
    }
    if (timed) {
      cue.beats = group.map(w => w.start - start)
      if ('accent' in spec) cue.accent = spec.accent
    }
    cues.push(cue)
    group = []
  }
  for (const word of spans) {
    const prev = group.at(-1)
    if (prev && (prev.clip !== word.clip || word.start - prev.end > gap ||
      group.length >= max || /[.?!。！？]$/u.test(prev.text) ||
      /\s/u.test(prev.text) || /\s/u.test(word.text) ||
      Buffer.byteLength([...group, word].map(w => w.text).join(' ')) > 512)) flush()
    group.push(word)
  }
  flush()
  for (let i = 1; i < cues.length; i++) {
    const prev = cues[i - 1]
    prev.duration = Math.min(prev.duration, cues[i].start - prev.start)
  }
  return cues
}

// Never borrow speech across a cut. Phrase transcripts can anchor whole
// phrases, but do not supply timing for their constituent words.
function anchored(cue, edit, lanes) {
  const {sync, ...out} = cue
  requireThat(edit && !('start' in out), 'Use sync with a source in place of start')
  fields(sync, ['lane', 'text', 'occurrence', 'offset'], 'sync')
  const lane = laneNumber(sync.lane)
  label(sync.text, 512, 'sync.text')
  const normalize = s => s.normalize('NFC').toLowerCase().replace(/\p{P}/gu, '').trim().replace(/\s+/gu, ' ')
  const phrase = normalize(sync.text)
  requireThat(phrase.length, 'Provide words for sync.text')
  if (!lanes.has(lane)) lanes.set(lane, words(edit, lane).map(w => ({...w, token: normalize(w.text)})))
  const spans = lanes.get(lane)
  const matches = []
  for (let i = 0; i < spans.length; i++) {
    const first = spans[i]
    let text = first.token
    for (let j = i; j < spans.length && spans[j].clip === first.clip; j++) {
      if (j > i) text += ' ' + spans[j].token
      if (!phrase.startsWith(text)) break
      if (text === phrase) {
        matches.push([first.start, spans[j].end])
        break
      }
    }
  }
  requireThat(matches.length, 'No matching audible speech for ' + cue.id)
  requireThat(matches.length === 1 || 'occurrence' in sync, 'Multiple matches. Specify sync.occurrence for ' + cue.id)
  const [start, end] = matches[int(sync.occurrence ?? 1, 1, matches.length, 'occurrence') - 1]
  const offset = int(sync.offset ?? 0, -86400 * edit.fps, 86400 * edit.fps, 'offset')
  return {...out, start: start + offset, duration: out.duration ?? (end - start)}
}

function compile(plan, input, cueId) {
  fields(plan, ['name','fps','sourceSha256','cues','autoCaptions'], 'plan')
  label(plan.name, 256, 'timeline name')
  const fps = int(plan.fps, 1, 120, 'fps')
  let cues = list(plan.cues ?? [], 0, 4096, 'cues').slice()
  const previous = input?.edit
  if (input) requireThat(previous.fps === fps, 'Match the active timeline fps')
  if (cueId !== undefined) {
    // Program always starts at local frame zero. An extracted cue has
    // no transcript, so the plan must specify its duration.
    const selected = cues.filter(c => c?.id === cueId)
    requireThat(selected.length === 1 && selected[0].design === 'composition', 'Choose a composition cue')
    const {sync, ...cue} = selected[0]
    requireThat(cue.duration, 'Use an explicit duration to extract a composition')
    cues = [{...cue, start: 0}]
  } else {
    if ('sourceSha256' in plan) requireThat(input && plan.sourceSha256 === input.sha256,
      'Source manifest changed. Inspect the source again.')
    if ('autoCaptions' in plan) {
      requireThat(input, 'autoCaptions requires a source')
      cues.push(...captions(previous, plan.autoCaptions))
    }
  }
  const names = new Set([...(previous?.clips ?? []), ...(previous?.titles ?? [])].map(c => c.id))
  const lanes = new Map()
  const additions = list(cues, 1, 4096, 'cues').map(cue => {
    const item = title(cue?.sync ? anchored(cue, previous, lanes) : cue, fps)
    requireThat(!names.has(item.id), 'Duplicate item ID ' + item.id)
    names.add(item.id)
    return item
  })
  const name = cueId ?? plan.name
  const edit = {assets: {}, clips: [], ...previous, name, fps, revision: 0,
    titles: list([...(previous?.titles ?? []), ...additions], 1, 4096, 'titles')}
  const tab = () => ({id: randomUUID(), closed: false, view: {position: 0, zoom: 1, tracks: [1, 0]}})
  const active = tab()
  const tabs = [active]
  if (previous) {
    const original = {...previous, assets: {}}
    for (const t of input.project?.tabs ?? [tab()]) {
      tabs.push(t.edit ? t : {...t, edit: original})
    }
  }
  const project = {name, quality: '1080p', ...input?.project, id: randomUUID(),
    active: active.id, tabs: list(tabs, 1, 64, 'tabs')}
  const manifest = {version: 'producer.project/2', project, edit}
  checkTree(manifest)
  const content = JSON.stringify(manifest)
  requireThat(Buffer.byteLength(content) <= maxBytes + 256, 'Result exceeds the project size limit')
  return {content, summary: {name, fps, tabs: tabs.length, added: additions.length,
    programCueIds: additions.filter(t => t.style.motion?.composition).map(t => t.id)}}
}

function transfer(input, target) {
  const scratch = Buffer.alloc(1024 * 1024)
  for (const digest of input.media) {
    const from = path.join(input.origins?.get(digest) ?? input.dir, 'media', digest)
    const to = target && path.join(target, 'media', digest)
    if (to) {
      requireThat(fs.lstatSync(from).isFile(), 'Expected regular package media')
      // Clone on filesystems that support copy-on-write. Never hard-link a
      // mutable draft to the source. Verify the actual bytes to be opened.
      fs.copyFileSync(from, to, fs.constants.COPYFILE_EXCL | fs.constants.COPYFILE_FICLONE)
    }
    fileReader(to || from, fd => {
      const sha = createHash('sha256')
      let n
      while ((n = fs.readSync(fd, scratch)) > 0) sha.update(scratch.subarray(0, n))
      requireThat(sha.digest('hex') === digest, 'Media SHA-256 mismatch for ' + digest)
    })
  }
}
function write(target, input, content) {
  const dir = path.join(fs.realpathSync(path.dirname(target)), path.basename(target))
  requireThat(dir.endsWith('.produceredit') && !/\.produceredit\//i.test(dir)
    && !(input && dir.startsWith(input.dir + path.sep)),
    'Choose a fresh .produceredit folder outside the source')
  fs.mkdirSync(dir, {mode: 0o700}) // exclusive, never replace an existing edit
  try {
    fs.mkdirSync(path.join(dir, 'media'), {mode: 0o700})
    if (input) transfer(input, dir)
    fs.writeFileSync(path.join(dir, 'edit.json'), content, {flag: 'wx', mode: 0o600})
  } catch (e) {
    fs.rmSync(dir, {recursive: true, force: true})
    throw e
  }
}
function main([action, ...args]) {
  const choices = {inspect: [1], words: [2], check: [1,2], draft: [2,3], cue: [3]}
  if (action === '--help' || action === undefined) return console.log(usage)
  requireThat(Object.hasOwn(choices, action) && choices[action].includes(args.length), usage)
  const [file, second, third] = args
  if (action === 'inspect' || action === 'words') {
    const {edit, project, sha256, media} = source(file)
    if (action === 'words') return words(edit, Number(second))
    const lanes = [...new Set(edit.clips.map(c => c.lane))]
    return {name: edit.name, fps: edit.fps, sourceSha256: sha256, tabs: project?.tabs.length ?? 1,
      files: media.size, frames: Math.max(0, ...[...edit.clips, ...(edit.titles ?? [])].map(t => t.start + t.duration)),
      clips: edit.clips.length, titles: edit.titles?.length ?? 0,
      lanes: lanes.map(lane => ({lane, audibleSpans: words(edit, lane).length}))}
  }
  const src = action === 'draft' ? third : action === 'check' ? second : undefined
  const input = src === undefined ? undefined : source(src)
  const {content, summary} = compile(json(file).value, input, action === 'cue' ? second : undefined)
  if (action === 'check') {
    if (input) transfer(input)
  } else {
    write(action === 'cue' ? third : second, input, content)
  }
  return {...summary, verifiedFiles: input?.media.size ?? 0, written: action !== 'check'}
}
export {source, words, write, transfer, checkTree, json, fields, label, int, color, list}
if (import.meta.main) try {
  const result = main(process.argv.slice(2))
  if (result !== undefined) console.log(JSON.stringify(result, null, 2))
} catch (e) {
  console.error('Producer Story — ' + e.message)
  process.exitCode = 1
}
