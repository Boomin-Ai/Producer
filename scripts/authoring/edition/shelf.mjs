// Stage a fresh app bundle before signing. Build from the same authoring
// modules as "producer studio edition", never a user's saved rehearsal.
import {constants} from 'node:fs'
import {access,copyFile,lstat,mkdtemp,readFile,realpath,rename,rm} from 'node:fs/promises'
import {basename,isAbsolute,join} from 'node:path'
import {collection,edition} from './build.mjs'

const usage='Usage: PRODUCER_DEV_BINARY=/absolute/path/to/producer node scripts/authoring/edition/shelf.mjs "/path/Producer.app"'
async function absent(path){
  try { await lstat(path) }
  catch (e) { if(e.code==='ENOENT')return; throw e }
  throw Error('Expected a fresh unsigned bundle. Already exists: '+path)
}

async function stage(appPath){
  const app=await realpath(appPath)
  const binary=process.env.PRODUCER_DEV_BINARY
  if(!['Producer.app','Producer Dev.app'].includes(basename(app))||!isAbsolute(binary||''))throw Error(usage)
  await access(binary,constants.X_OK)
  const resources=join(app,'Contents','Resources')
  if(await realpath(resources)!==resources)throw Error('Expected Resources inside the staged app')
  await absent(join(app,'Contents','_CodeSignature'))
  const dest=join(resources,'Edition')
  await absent(dest)

  // Match the native shelf's preview limit. Check every card before invoking
  // the native compiler so missing art cannot produce a partial collection.
  const cards=[]
  for(const id of Object.keys(collection)){
    const preview=new URL('./previews/'+id+'.jpg',import.meta.url)
    const file=await lstat(preview)
    if(!file.isFile()||file.size>4*1024*1024)throw Error('Invalid shelf preview for '+id)
    const bytes=await readFile(preview)
    if(bytes[0]!==0xff||bytes[1]!==0xd8||bytes[2]!==0xff)throw Error('Expected JPEG for '+id)
    cards.push({id,preview})
  }

  const scratch=await mkdtemp(join(resources,'.edition-'))
  try {
    for(const {id,preview} of cards){
      const dir=join(scratch,id)
      // Deliberately omit settings. The three motion sets use their native
      // visual defaults and no backing audio, local recordings or edit lists.
      const {frames,segments}=await edition(id,dir)
      await access(join(dir,'room','room.json'),constants.R_OK)
      await access(join(dir,'set','set.json'),constants.R_OK)
      await copyFile(preview,join(dir,'preview.jpg'),constants.COPYFILE_EXCL)
      await rm(join(dir,'source'),{recursive:true})
      console.log(id,segments,'segments,',frames,'frames')
    }
    await rename(scratch,dest)
  } catch(error) {
    await rm(scratch,{recursive:true,force:true})
    throw error
  }
}

if(process.argv.length!==3)throw Error(usage)
await stage(process.argv[2])
