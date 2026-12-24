// Set authoring only. Producer compiles these named objects on save. The
// resulting render graphs and all per-frame work belong to the native engine.
import {lightClock} from './lights.mjs'
import {readFileSync} from 'node:fs'
const read = name => readFileSync(new URL(name + '.wgsl', import.meta.url), 'utf8')
export const shots = {
  landscape: {glass:[.43,.055,.54,.74], medal:[.227,.448,.316], floor:.822, yaw:-.267},
  portrait:  {glass:[.04,.035,.92,.50], medal:[.50,.739,.176], floor:.935, yaw:.205}
}
export const defaults = Object.freeze({
  spill:1, key:1, rails:1, exposure:1, metal:1, relief:1, sweep:1, reflection:1, roughness:1, bloom:1
})
const showDefaults = Object.freeze({...defaults, glassDepth:1, spectrum:1, tubeFill:1})
const pair = (landscape,vertical)=>({landscape,vertical})
const pass = id=>({kind:'pass',id})
const source = id=>({kind:'source',id})
const image = asset=>({kind:'image',asset})
const layers = (...nodes)=>({kind:'layers',nodes})
const group = properties=>({render:{kind:'parameters'},properties})
const viewPair = fn=>pair(fn(shots.landscape,16/9),fn(shots.portrait,9/16))
const angle = 2*Math.tan(Math.PI/9)
const lens = angle*3
const z = .24
const unit = (3-z)*angle
const materials = {
  AXES:'camera.axes', TALL:'camera.vertical', GLASS:'host.frame', GUEST:'guest-monitor.frame',
  MEDAL:'medallion.frame', CENTRE:'medallion.center', RADIUS:'medallion.radius', YAW:'medallion.yaw',
  GROUND:'deck.height', DECK:'deck.edge', BASE:'pedestal.width', WALL:'architecture.span',
  DUO:'architecture.duo', DIAL:'architecture.dial', FILL:'architecture.fill', GAP:'architecture.gap',
  COUNT:'review.count', ROWS:'review.rows'
}

export function makeScene({show=false, settings={}, music, looks=['mint'], count=6}={}) {
  if (!settings || Array.isArray(settings) || typeof settings!=='object')
    throw Error('Expected an object containing scene settings')
  const recipe = show ? showDefaults : defaults
  for (const [key,v] of Object.entries(settings)) {
    if (!Object.hasOwn(recipe,key) || !Number.isFinite(v) || v<0 || v>2)
      throw Error('Expected a known control in [0,2], got '+key+' = '+v)
  }
  if(!Number.isInteger(count)||count<3||count>12)throw Error('Use a carousel with 3 to 12 prints')
  const options = {...recipe,...settings}
  const fill = options.tubeFill ?? 1
  const objects = {
    camera:group({axes:viewPair((_,a)=>[a*lens,-lens]),vertical:pair(false,true)}),
    architecture:group({duo:false,dial:true,span:3.46*angle,fill:.19*fill,gap:.16*fill}),
    host:group({frame:viewPair(s=>s.glass)}),
    'guest-monitor':group({frame:pair([.03,.095,.455,.666],[.058,.472,.884,.402])}),
    medallion:group({
      center:viewPair(({medal:[x,y]},a)=>[(x-.5)*a*unit,(.5-y)*unit,z]),
      yaw:viewPair(s=>s.yaw),radius:viewPair(s=>s.medal[2]*unit)
    }),
    pedestal:group({width:.85}),
    deck:group({height:viewPair(s=>(.5-s.floor)*lens),edge:viewPair(s=>s.floor)}),
    review:group({count,rows:Math.ceil(count/3)})
  }
  const constants = {
    OPEN: music?.walkthrough ? 'smoothstep(.008,.4,state.z)' : 'state.z',
    PULSE:'bandData.r', HIGH:'bandData.g', CHASE:'bandData.b',
    TINT: show ? '(.51+.49*cos(vec3<f32>(4.77,2.6756,.5812)-6.2831853*frame.stageLook.y))' : 'vec3<f32>(.367,.207,.89)',
    LIGHT: show ? 'frame.stageLook.x' : '1.',
    VIEW: read('view'), PROBE: '0.125'
  }
  const views={}
  function surface(id,inputs,controls=[],file=id) {
    const props={},params=[]
    for(const key of controls){
      const name=key.replace(/[A-Z]/g,c=>'-'+c.toLowerCase())
      props[name]=options[key]
      params.push(id+'.'+name)
    }
    const render={kind:'surface',params}
    let shader=read(file)
    if(shader.includes('@SURROUND')){
      const glass=read('glass'), at=glass.indexOf('// A black seal')
      if(at<0)throw Error('Missing shared monitor reveal')
      shader=shader.replace('@SURROUND',glass.slice(at))
    }
    if(file==='headline')shader=shader.replace('@PLINTH',read('mount'))
    if(file==='mount')shader='let layer = textureSampleLevel(input0,linear_sampler,uv,0.);\n@VIEW\n'+shader
    if(file==='panel'){
      if(inputs.length===1)shader=shader.replace(/\/\/ BEGIN DIAL[\s\S]*?\/\/ END DIAL/,'')
      const bands=music?'textureSampleLevel(input0,linear_sampler,vec2<f32>(.75,.75),0.).rgb'
                       :'vec3<f32>(0.,0.,fract(frame.info.z*.085))'
      shader='// producer:optics/1\nlet bandData = '+bands+';\n'+shader
    }
    if(music && ['coin','iris','member','glass','mount','guest','headline'].includes(file)){
      shader=lightClock(music)+shader.replaceAll('frame.info.z','trackTime')
    }
    if(music && file==='probe'){
      shader='if (all(abs(uv-.75)<vec2<f32>(.01))) {\n'+lightClock(music)+
        'let x = (floor(trackTime*30.+.5)+.5)/'+music.frames+'.;\n'+
        'return textureSampleLevel(input1,linear_sampler,vec2<f32>(clamp(x,0.,1.),.5),0.);\n}\n'+shader
    }
    render.shader=shader.replace(/@([A-Z]+)/g,(_,key)=>{
      if(key in materials)return '{{'+materials[key]+'}}'
      if(!Object.hasOwn(constants,key))throw Error('Unknown scene constant '+key)
      return constants[key]
    })
    if(file==='carousel'){
      props.offset=id==='leaf-0'?1:0
      params.push(id+'.offset')
    }
    objects[id]={render,inputs,properties:props}
  }
  const solo=looks.some(id=>id!=='guest'&&id!=='brand-review')
  const duo=looks.includes('guest'),review=looks.includes('brand-review')
  surface('probe',music?[source('camera'),image('light-track')]:[source('camera')],['spill'])
  const illumination=show?['key','rails','glassDepth','spectrum']:['key','rails']
  if(solo){
    surface('coin',[image('die'),pass('probe')],['metal','relief','sweep'])
    if(show)surface('iris',[pass('coin'),image('plates')],['sweep'])
    surface('vault',[pass('probe'),pass(show?'iris':'coin')],illumination,show?'panel':'vault')
  }
  if(duo||review)surface('gallery',[pass('probe')],illumination,'panel')
  surface('glass',[pass(solo?'vault':'gallery'),source('camera')],['exposure'])
  if(duo)surface('guest',[pass('glass'),source('rtc-guest')],['exposure'])
  if(duo||review)surface('identity',[pass('glass'),layers('review-title')])
  if(review) {
    surface('leaf-0',[pass('identity'),image('posters')],[],'carousel')
    surface('leaf-1',[pass('leaf-0'),image('posters')],[],'carousel')
  }
  if(looks.some(id=>id==='opening-bell'||id==='the-rant'))surface('headline',[],['sweep'])
  if(looks.some(id=>!['opening-bell','the-rant','guest','brand-review'].includes(id))){
    surface('mount',[pass('glass')])
    if(show)surface('member',[pass('mount'),image('audience-seat')],['sweep'])
  }
  surface('floor',[],['reflection','roughness','bloom'])
  for(const id of looks){
    const inputs={},overrides={}
    let top=show?'member':'mount'
    if(id==='brand-review'||id==='guest'){
      inputs.glass=[pass('gallery'),source('camera')]
      overrides['architecture.dial']=false
      if(id==='guest'){
        overrides['host.frame']=pair([.515,.095,.455,.666],[.058,.035,.884,.402])
        overrides['architecture.duo']=true
        inputs.identity=[pass('guest'),layers('host-name','guest-name')]
        top='identity'
      } else {
        overrides['host.frame']=pair([.672,.108,.306,.626],[.055,.024,.89,.414])
        top='leaf-1'
      }
    }else if(id==='opening-bell'||id==='the-rant'){
      inputs.headline=[pass('glass'),layers(id+'-deck',id+'-headline')]
      top='headline'
    }
    inputs.floor=[pass(top),pass('probe')]
    views[id]={output:'floor',inputs,overrides}
  }
  return {version:1,clock:music?'timeline':'live',objects,views}
}
