import assert from 'node:assert/strict'
import {test} from 'node:test'
import {tmpdir} from 'node:os'
import {mkdtemp,writeFile,rm} from 'node:fs/promises'
import {join} from 'node:path'
import {convert,reduce} from './convert.mjs'
import {applyMotion} from '../../authoring/motion.mjs'

test('subpixel curve reduction preserves discontinuities and key budgets',()=>{
 const points=reduce(Array.from({length:91},(_,i)=>({x:i/100,opacity:i<50?1:0})))
 assert.deepEqual(points.map(k=>Math.round(k.offset*90)),[0,49,50,90])
 assert.throws(()=>reduce(Array.from({length:91},(_,i)=>({x:i%2}))),/64 keys/)
})

test('offline Chromium converts real CSS and JS motion to editable tracks in both views',{skip:!process.env.MOTION_BROWSER_TEST},async t=>{
 const dir=await mkdtemp(join(tmpdir(),'web-motion-'))
 t.after(()=>rm(dir,{recursive:true,force:true}))
 const put=(name,value)=>writeFile(join(dir,name),typeof value==='string'?value:JSON.stringify(value))
 await put('motion.json',{name:'Live titles',fps:30,frames:31})
 await put('layers.json',[{id:'stamp',selector:'#dot'},{id:'name',selector:'strong',start:2}])
 await put('index.html','<div id="dot"></div><strong>Producer</strong>')
 await put('styles.css',`
   #dot{position:absolute;left:50%;top:50%;background:#ff0044; width:216px;height:108px;
   animation:swing 1s linear both}
   @keyframes swing{from{transform:translate(-50%,-50%) rotate(0deg)}to{transform:translate(-50%,-50%) rotate(240deg)}}
   strong{position:absolute;transform:translate(-50%,-50%);top:30%;font:bold 108px system-ui}
   @media(orientation:portrait){strong{font-size:96px;top:60%}}
 `)
 await put('animation.js',`function render({frame}) {
   const label=document.querySelector('strong')
   label.style.left=(25+frame)+'%'
   label.style.opacity=frame/30
 }`)
 const {motion}=await convert(dir)
 const [art,title]=applyMotion({edit:{clips:[],titles:[]}},motion).edit.titles
 const layer=art.style.motion.composition.layers[0]
 assert.equal(layer.kind,'box')
 assert.equal(layer.color,'#FF0044')
 assert.equal(layer.size,.1)
 assert.equal(layer.width,.5)
 assert.ok(Math.abs(layer.keys.at(-1).value-240)<.01)
 assert.equal(title.text,'Producer')
 assert.equal(title.start,2)
 assert.equal(title.size,.1)
 assert.equal(title.style.portrait.size,.05)
 assert.ok(Math.abs(title.style.portrait.y-.6)<.001)
 assert.ok(title.style.keys.some(k=>k.at===28&&k.property==='opacity'&&k.value===1))
 assert.ok(title.style.keys.some(k=>k.at===28&&k.property==='x'&&Math.abs(k.value-.55)<.001))
 await put('styles.css','div{filter:blur(5px)}')
 await assert.rejects(()=>convert(dir),/filter/)
})
