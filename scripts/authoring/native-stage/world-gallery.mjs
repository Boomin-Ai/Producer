// Compile each verified world with local asset names before merging. A room
// has one asset catalog and one set of sequences for every editorial tab.
import {constants} from 'node:fs'
import {copyFile, mkdir, mkdtemp, readFile, readdir, rename, rm, writeFile} from 'node:fs/promises'
import {dirname, join, resolve} from 'node:path'
import {installStudio} from './valley.mjs'
import {verifyWorld} from './world.mjs'
import {digest} from './landscape.mjs'

const parse = async path => JSON.parse(await readFile(path, 'utf8'))
const save = (path, data) => writeFile(path, JSON.stringify(data, null, 2) + '\n', {flag:'wx'})
const clone = (src, dst) => copyFile(src, dst, constants.COPYFILE_EXCL | constants.COPYFILE_FICLONE)

export function namespaceStudio(document, index) {
  const prefix = 'w' + index + '-'
  const rename = key => prefix + key
  const local = dict => Object.fromEntries(Object.entries(dict).map(([k,v]) => [rename(k), v]))
  const next = structuredClone(document)
  // Geometry in a graph is addressed by digest. Keep scene object IDs
  // untouched so actor paths and bindings continue to address that object.
  for (const node of Object.values(next.design.scene.objects)) {
    for (const slot of node.inputs ?? []) {
      if (slot.kind === 'image' && Object.hasOwn(next.images, slot.asset)) slot.asset = rename(slot.asset)
    }
  }
  for (const segment of next.show.segments) segment.sequence = rename(segment.sequence)
  next.sequences = local(next.sequences)
  next.geometry = local(next.geometry)
  next.images = local(next.images)
  next.hd = true
  return next
}

export async function gallery(destination, inputs) {
  if (!destination || inputs.length < 2 || inputs.length > 12)
    throw Error('Use world gallery NEW_DIRECTORY WORLD_A WORLD_B [WORLD_C …] with 2–12 packages')
  const dest = resolve(destination)
  await mkdir(dirname(dest), {recursive:true})
  const stage = await mkdtemp(join(dirname(dest), '.gallery-'))
  const root = join(stage, 'Project', 'room')
  const sources = join(stage, 'Sources')
  const timelines = []
  let config, project
  try {
    await mkdir(join(root, 'assets'), {recursive:true})
    await mkdir(join(root, 'Editorial'))
    await mkdir(sources)
    const copied = new Set()
    for (const [index, path] of inputs.entries()) {
      const {id, frames} = await verifyWorld(path)
      const src = join(path, 'Studio')
      const doc = namespaceStudio(await parse(join(src, 'studio.json')), index)
      const run = await parse(join(src, 'camera-run.json'))
      const world = await parse(join(src, 'world.json'))
      if (!/^[a-z][a-z0-9-]{0,39}$/.test(id) || ['studio','constructor','prototype'].includes(id)
          || id !== doc.design.id || id !== world.id || timelines.some(t => t.set === id))
        throw Error('Expected distinct world ids')
      const files = new Map()
      for (const file of new Set([...Object.values(doc.geometry), ...Object.values(doc.images).map(hash => hash + '.png')])) {
        if (!/^[a-f0-9]{64}\.(png|vclip)$/.test(file)) throw Error('Invalid world asset')
        files.set(file, await readFile(join(src, 'assets', file)))
      }
      const work = join(stage, 'compile')
      const {room, set, show} = await installStudio(work, {document:doc, files}, run, {frames, width:1920})
      files.clear()
      const part = await parse(join(room, 'room.json'))
      const timeline = await parse(join(room, 'Editorial', 'current.json'))
      const tab = timeline.project.tabs[0]
      timeline.edit.name = doc.title
      const scene = part.roomScenes[part.activeScene]
      scene.name = doc.title
      if (!config) {
        config = part
        config.room = 'studio-' + timeline.project.id
        config.production.title = 'Producer · Worlds'
        config.activeScene = set
        config.roomScenes = {}
        config.sceneOrder = []
        project = timeline
        project.project.name = config.production.title
      } else {
        for (const key of ['lastShowSegments', 'importedShowEntries', 'authoredDesigns', 'setCameras', 'showCues'])
          Object.assign(config[key], part[key])
        for (const key of ['sets','shows','assets','sequences']) {
          for (const [name,value] of Object.entries(part.production[key])) {
            if (Object.hasOwn(config.production[key], name) &&
                JSON.stringify(config.production[key][name]) !== JSON.stringify(value))
              throw Error('Conflicting ' + key + ' entry ' + name)
            config.production[key][name] = value
          }
        }
        project.project.tabs.push({...tab, edit:timeline.edit})
      }
      config.roomScenes[set] = scene
      config.sceneOrder.push(set)
      // The installation preflight has validated the assets. Release its
      // temporary copies before cloning from the verified source package.
      const installed = await readdir(join(room,'assets'))
      await rm(work, {recursive:true, force:true})
      for (const file of installed) {
        if (copied.has(file)) continue
        const destAsset = join(root, 'assets', file)
        await clone(join(src, 'assets', file), destAsset)
        if (digest(await readFile(destAsset)) !== file.slice(0,64)) throw Error('Asset changed while compiling')
        copied.add(file)
      }
      await clone(join(src, 'world.json'), join(sources, id + '.world.json'))
      timelines.push({set, show, tab:tab.id, name:doc.title, frames,
        cues:Object.keys(timeline.edit.showRun.segments[0].cues).length})
    }
    if (Buffer.byteLength(JSON.stringify(config,null,2)) >= 8*1024*1024) throw Error('Combined room exceeds 8 MiB')
    await save(join(root, 'room.json'), config)
    await save(join(root, 'Editorial', 'current.json'), project)
    await save(join(stage, 'timelines.json'), timelines)
    await mkdir(dest)
    await rename(stage, dest)
    return {room:join(dest, 'Project','room'), timelines}
  } finally {
    await rm(stage, {recursive:true, force:true})
  }
}
