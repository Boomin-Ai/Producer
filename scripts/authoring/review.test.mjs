import test from 'node:test'
import assert from 'node:assert/strict'
import {review} from './review.mjs'

const clip={id:'speaker',start:0,duration:60,asset:'a',sourceIn:0,lane:1,crop:{x:0,y:0,w:1,h:1}}
const edit={fps:30,clips:[clip],assets:{a:{audio:true,video:true,frames:60}}}
test('reads the active tab and respects solo audio, hidden lanes and gaps',()=>{
  assert.deepEqual(review({edit}).warnings,[])
  const result=review({...edit,lanes:{1:{hidden:true},2:{solo:true}}})
  assert.equal(result.audibleClips,0)
  assert.match(result.warnings.join(),/No visuals/)
})
test('rejects missing media, invalid timing and duplicate IDs',()=>{
  const result=review({...edit, clips:[{...clip,duration:61},{...clip,duration:-1},{...clip,id:'bad',asset:'b'}]})
  assert.equal(result.errors.length,4)
})
test('distinguishes portrait framing and estimated text bounds',()=>{
  const title={id:'hello',text:'Hello',x:.5,y:.5,size:.05,start:0,duration:30,style:{portrait:{x:.99}}}
  const result=review({...edit,titles:[title],clips:[{...clip,portrait:{...clip.crop,x:.2}}]})
  assert.deepEqual(result.errors,['speaker invalid portrait crop'])
  assert.deepEqual(result.warnings,['hello may exceed portrait safe area'])
})

import {reviewVideo} from './review.mjs'
import {mkdtemp,rm} from 'node:fs/promises'
import {tmpdir} from 'node:os'
import {join} from 'node:path'
import {execFileSync} from 'node:child_process'

test('decoded frames distinguish landscape and portrait, black and silent intervals', {skip:!process.env.LIVE_TEST_FFMPEG},async t=>{
  const root=await mkdtemp(join(tmpdir(),'producer-review-'))
  t.after(()=>rm(root,{recursive:true,force:true}))
  for (const [size,view] of [['160x90','landscape'],['90x160','portrait']]) {
    const file=join(root,view+'.mp4')
    execFileSync(process.env.LIVE_TEST_FFMPEG,['-v','error','-f','lavfi','-i','color=black:size='+size,'-f','lavfi','-i','anullsrc','-t','1.5','-c:v','libx264','-c:a','aac',file])
    const result=await reviewVideo(file,process.env.LIVE_TEST_FFMPEG)
    assert.equal(result.orientation,view)
    assert.match(result.warnings.join(),/black_start/)
    assert.match(result.warnings.join(),/silence_start/)
  }
})
test('native ID grammar is enforced before delivery',()=>{
  for(const id of ['timelineRail','x_y','-clip','1name','constructor','prototype','x'.repeat(65)])
    assert.match(review({...edit,clips:[{...clip,id}]}).errors.join(),/Invalid timeline ID/)
})
