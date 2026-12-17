// Run with node --test scripts/test-producer-story.mjs. No app or footage needed.
import {test} from 'node:test'
import assert from 'node:assert/strict'
import {createHash, randomUUID} from 'node:crypto'
import {spawnSync} from 'node:child_process'
import * as fs from 'node:fs'
import {tmpdir} from 'node:os'
import {join} from 'node:path'

const script = join(import.meta.dirname, 'producer-story.mjs')
const sample = join(import.meta.dirname, '..', 'docs', 'producer-story.example.json')
function run(...args) {
  const result = spawnSync(process.execPath, ['--jitless', script, ...args], {encoding: 'utf8'})
  assert.ifError(result.error)
  if (result.status !== 0) throw new Error(result.stderr)
  return JSON.parse(result.stdout)
}
const read = dir => JSON.parse(fs.readFileSync(join(dir, 'edit.json'), 'utf8'))
function fixture(t) {
  const root = fs.mkdtempSync(join(tmpdir(), 'producer-story-'))
  t.after(() => fs.rmSync(root, {recursive: true, force: true}))
  const src = join(root, 'source.produceredit')
  const dest = join(root, 'draft.produceredit')
  const payload = Buffer.from('fixture media')
  const hash = createHash('sha256').update(payload).digest('hex')
  const media = join(src, 'media', hash)
  fs.mkdirSync(join(src, 'media'), {recursive: true})
  fs.writeFileSync(media, payload)
  const words = [{start: 0, end: 7, text: 'Wait,'}, {start: 8, end: 14, text: 'here!'},
    {start: 19, end: 25, text: 'We go.'}]
  const asset = {id: 'take', name: 'Take', frames: 60, hash, audio: true, video: true,
    width: 1920, height: 1080, words}
  const clip = {id: 'one', lane: 1, asset: asset.id, start: 50, sourceIn: 5, duration: 16}
  const edit = {name: 'Interview', revision: 1, fps: 30, assets: {take: asset},
    titles: [], clips: [clip, {...clip, id: 'mute', start: 100, muted: true},
      {...clip, id: 'two', start: 150}]}
  const project = {id: randomUUID(), active: randomUUID(), name: 'Show', quality: '540p'}
  project.tabs = [{id: project.active, closed: false, view: {}},
    {id: randomUUID(), closed: true, view: {}, edit: {...edit, assets: {}, clips: [], name: 'Archive'}}]
  function save(manifest = {version: 'producer.project/2', project, edit}) {
    fs.writeFileSync(join(src,'edit.json'), JSON.stringify(manifest))
  }
  save()
  function plan(obj) {
    const file = join(root, 'plan.json')
    fs.writeFileSync(file, JSON.stringify({fps: 30, name: 'Test', ...obj}))
    return file
  }
  return {root, src, dest, media, edit, project, plan, save}
}

test('one composition on the timeline and Program, portable without media', t => {
  const {root, dest} = fixture(t)
  assert.equal(run('check', sample).written, false)
  assert.equal(run('draft', sample, dest).added, 5)
  const only = join(root, 'only.produceredit')
  run('cue', sample, 'relay', only)
  const draft = read(dest)
  const cue = read(only)
  assert.deepEqual(cue.edit.titles, [{...draft.edit.titles.find(a => a.id === 'relay'), start: 0}])
  assert.deepEqual(cue.edit.assets, {})
  assert.deepEqual(fs.readdirSync(join(only,'media')), [])
  assert.equal(run('inspect', dest).frames, 180)
  assert.throws(() => run('cue', sample, 'intro', dest), /composition cue/)
  assert.throws(() => run('draft', sample, dest), /EEXIST/)
  assert.deepEqual(read(dest), draft)
})

test('projects speech into a new active tab and preserves the source, inactive tab and shared catalog', t => {
  const {src, dest, plan, edit, project, media} = fixture(t)
  const before = run('inspect', src)
  assert.deepEqual(before.lanes, [{lane: 1, audibleSpans: 6}])
  assert.deepEqual(run('words', src, '1').slice(0, 3).map(w => [w.start,w.end]),
    [[50,52],[53,59],[64,66]])
  const file = plan({sourceSha256: before.sourceSha256, autoCaptions: {lane: 1},
    cues: [{id: 'flash', design: 'title', text: 'Hold', sync: {lane: 1, text: 'wait here', offset: -3, occurrence: 2}}]})
  assert.equal(run('draft', file, dest, src).verifiedFiles, 1)
  const data = read(dest)
  assert.equal(data.project.tabs.length, 3)
  assert.notEqual(data.project.id, project.id)
  assert.equal(data.project.active, data.project.tabs[0].id)
  assert.deepEqual(data.project.tabs[1], {...project.tabs[0], edit: {...edit, assets: {}}})
  assert.deepEqual(data.project.tabs[2], project.tabs[1])
  assert.deepEqual(data.edit.assets, edit.assets)
  assert.deepEqual(data.edit.clips, edit.clips)
  const [flash, spoken, phrase] = data.edit.titles
  assert.deepEqual([flash.start, flash.duration], [147, 9])
  assert.deepEqual(spoken.style.motion.beats, [0,3])
  assert.equal(phrase.style.motion, undefined)
  assert.equal(phrase.kind, 'caption')
  assert.deepEqual(run('inspect', src), before)
  assert.notEqual(fs.statSync(media).ino, fs.statSync(join(dest, 'media', edit.assets.take.hash)).ino)
})

test('legacy manifests, solo lanes and ambiguous speech', t => {
  const {src, dest, plan, edit, save} = fixture(t)
  const cue = {id: 'line', design: 'title', text: 'Wait', sync: {lane: 1, text: 'wait'}}
  assert.throws(() => run('draft', plan({cues: [cue]}), dest, src), /Multiple matches/)
  edit.lanes = {'2': {solo: true}}
  save({version: 'producer.editorial/1', edit})
  assert.deepEqual(run('words', src, 1), [])
  assert.throws(() => run('draft', plan({autoCaptions: {lane: 1}}), dest, src), /No audible/)
  assert.equal(run('draft', sample, dest, src).tabs, 2)
})

test('rejects duplicate IDs, stale sources, invalid timing, unknown layers and cross-cut anchors', t => {
  const {src, dest, plan} = fixture(t)
  const title = {id: 'a', design: 'title', text: 'Hi', start: 0, duration: 15}
  const bad = [
    {cues:[title,title]}, {cues:[{...title, id: 'one'}]}, {cues:[title], fps: 24},
    {cues:[title], sourceSha256: 'a'.repeat(64)}, {cues:[{...title, start: -1}]},
    {cues:[{...title, design:'spoken', beats:[15]}]},
    {cues:[{...title, design:'composition', layers:[{id:'a',kind:'disc',url:'invalid'}]}]},
    {cues:[{...title, start:undefined, sync:{lane:1,text:'we go wait'}}]},
  ]
  for (const p of bad) {
    assert.throws(() => run('draft', plan(p), dest, src), /Producer Story/)
    assert.equal(fs.existsSync(dest), false)
  }
})

test('rejects nested output, altered media, media symlinks and path injection', t => {
  const {src, dest, media, edit, save} = fixture(t)
  assert.throws(() => run('draft', sample, join(src,'new.produceredit'), src), /outside/)
  fs.writeFileSync(media, 'broken')
  assert.throws(() => run('draft', sample, dest, src), /SHA-256 mismatch/)
  assert.equal(fs.existsSync(dest), false)
  fs.unlinkSync(media)
  fs.symlinkSync(sample, media)
  assert.throws(() => run('draft', sample, dest, src), /regular/)
  edit.assets.take.hash = '../../edit.json'
  save()
  assert.throws(() => run('draft', sample, dest, src), /SHA-256/)
  assert.equal(fs.existsSync(dest), false)
})
