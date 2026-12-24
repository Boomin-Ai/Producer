// Editorial 2D scenes. Each look renders directly into the active aspect ratio.
// The only live textures are the sources and a native editable type layer.
import {readFileSync} from 'node:fs'
const source=id=>({kind:'sourceLayer',id:names[id]})
const pass=id=>({kind:'pass',id})
const fragment=(name,substitutions={})=>readFileSync(new URL('./flat-'+name+'.wgsl',import.meta.url),'utf8')
  .replace(/@([A-Z]+)/g,(_,key)=>{
    if(!Object.hasOwn(substitutions,key))throw Error('Missing flat parameter '+key)
    return substitutions[key]
  })
const seat=fragment('seat')
const wallpaper=name=>fragment('wall',{COLORS:name})
const choice=(label,options,n=0)=>({label,input:{kind:'choice',options,default:n}})
const slider=(label,min,max,n)=>({label,input:{kind:'slider',min,max,default:n}})
const pad=(label,id,x,y)=>({
  [id+'-x']:{label,input:{kind:'position',vertical:id+'-y',default:x}},
  [id+'-y']:slider(label+' Y',0,1,y)
})
const palette=(a,b,c)=>'select(select(vec3<f32>('+a+'),vec3<f32>('+b+'),frame.params.x>.5),vec3<f32>('+c+'),frame.params.x>1.5)'
const white='#FFFDF4'
const host='camera',desk='screen',other='rtc-guest'
const names={[host]:'host-input',[desk]:'screen-input',[other]:'guest-input'}
const labels={[host]:'Presenter',[desk]:'Screen',[other]:'Guest'}
const pair=(id)=>[id+'-landscape',id+'-vertical']
const shared=fragment('source',{SEAT:seat})
const start='let tall=frame.info.x<frame.info.y;\nlet aspect=frame.info.x/frame.info.y;\n'
const copy=`
let ink=textureSampleLevel(input1,linear_sampler,uv,0.);
return vec4<f32>(ink.rgb+(1.-ink.a)*textureSampleLevel(input0,linear_sampler,uv,0.).rgb,1.);`

function edition(id){
  const segments=[],images={},looks=[],controller={sections:[],fields:{}},cameraRoles={}
  const scene={version:1,clock:'timeline',objects:{},views:{}}
  function section(key,label,defs,collapsed=false){
    if(Object.keys(defs).some(k=>Object.hasOwn(controller.fields,k)))throw Error('Repeated field on '+key)
    const fields=Object.fromEntries(Object.entries(defs).map(([k,v])=>[k,Array.isArray(v)?
      {label:v[0],input:{kind:'text',default:v[1]},bindings:[{path:k,property:'text',layouts:[]}]}:v]))
    Object.assign(controller.fields,fields)
    controller.sections.push({id:key,label,controls:Object.keys(fields),collapsed})
  }
  function surface(key,shader,inputs=[],params=[]){
    const slots=Array.from({length:4},(_,i)=>params[i]??null)
    if(Object.hasOwn(scene.objects,key))throw Error('Repeated surface '+key)
    scene.objects[key]={render:{kind:'surface',shader:start+shader,fields:slots},inputs}
    return pass(key)
  }
  function type(key,size,wide,tall,weight=750,align='left',color=white){
    const field=controller.fields[key]
    if(!field)throw Error('Missing text field '+key)
    return {id:key,landscape:wide,vertical:tall,content:{kind:'text',value:field.input.default},
      style:{text:{fontSize:size,weight,align,ink:{color,opacity:1}}}}
  }
  function look(key,title,frames,sources,base,text=[]){
    const layers=sources.map(s=>{
      const path=names[s]
      if(s!==desk)cameraRoles[path]={label:labels[s],paths:['stage/'+path],followCamera:true}
      return {id:path,landscape:[0,0,1,1],vertical:[0,0,1,1],content:{kind:'source',source:s,fit:'cover'}}
    })
    for(const node of text)controller.fields[node.id].bindings[0].layouts.push(...pair(key))
    looks.push({id:key,layers:[...layers,...text]})
    const hasNames=text.some(t=>t.id==='interviewee')
    const typeInput={kind:'layers',nodes:text.map(t=>t.id)}
    let output=base
    if(typeof base==='function')output=base(typeInput)
    else if(text.length)output=surface(key+'-type',hasNames?fragment('names'):copy,
      [base,typeInput],hasNames?['order']:[])
    scene.views[key]={output:output.id}
    if(frames)segments.push({id:key,title,frames,look:key})
  }
  return {section,surface,type,look,result:{design:{op:'authorSet',id,layoutTransitionMs:0,looks,controller,cameraRoles,scene},segments,images}}
}

// The paper's opening spread, a headline along the baseline, the three
// cover stories and a sign-off. The clean shots stay available on the desk.
function classic(){
  const {section,surface,type,look,result}=edition('classic')
  section('identity','On screen',{masthead:['Series','THE DAILY BRIEF'],byline:['Presenter','Host'],credit:['Subtitle','The Daily Brief']})
  section('editor','Today’s edition',{lead:['Opening line','A better first take'],one:['Story one','Open with a question'],two:['Story two','Show the process'],three:['Story three','Give them a next step'],close:['Sign-off','See you tomorrow']},true)
  section('style','Theme',{theme:choice('Color',['Cobalt','Jade','Vermilion']),strength:slider('Ink',.56,1,.94)})
  section('framing','Camera',{...pad('Frame','face',.5,.5),'face-size':slider('Magnification',1,2,1)},true)
  const raw=surface('camera-frame',shared,[source(host)],['face-x','face-y','face-size'])
  const accent=palette('.07,.23,.92','.0,.36,.27','.84,.13,.04')
  // Compose the editable type in the final shading pass. This saves one
  // full-size write and read per output while retaining the same layer IDs.
  const ink=n=>typeInput=>surface('page-'+n,fragment('brief',{SHOT:n+'.',ACCENT:accent}),
    [raw,typeInput],['theme','strength'])
  const tag=()=>type('masthead',32,[.073,.053,.50,.062],[.106,.051,.81,.046],790)
  const bottom=(id,size=83)=>type(id,size,[.058,.793,.885,.121],[.06,.756,.88,.084],820)
  look('front-page','Opening',105,[host],ink(0),[tag(),bottom('lead')])
  look('presenter','Welcome',138,[host],ink(1),[
    type('byline',60,[.068,.724,.51,.083],[.076,.735,.83,.066],810),
    type('credit',34,[.069,.805,.51,.057],[.077,.797,.82,.04],540)])
  for (const [i,key] of ['one','two','three'].entries()) {
    look('story-'+key,'Story '+(i+1),129,[host],ink(i+2),[tag(),bottom(key)])
  }
  look('sign-off','Tomorrow',99,[host],ink(5),[tag(),bottom('close')])
  look('full-camera','Full camera',0,[host],raw)
  look('screen-share','On screen',0,[host,desk],surface('share-view',fragment('split',{SEAT:seat,CLEAN:true,SIDE:'true',TOP:'false',ACCENT:accent}),[raw,source(desk)],['theme']))
  look('conversation','Conversation',0,[host,other],surface('talk',fragment('split',{SEAT:seat,CLEAN:true,SIDE:'false',TOP:'false',ACCENT:accent}),[raw,source(other)],['theme']))
  return result
}

function screen(){
  const {section,surface,type,look,result}=edition('screen')
  section('placement','Camera on screen',{...pad('Position','pip',.96,.92),size:slider('Size',.12,.48,.31),
    shape:choice('Shape',['Round','Soft','Square','Off'])})
  section('display','Screen share',{...pad('Focus','crop',.5,.5),scale:slider('Zoom',1,3,1),margin:slider('Inset',0,.15,.048)})
  section('wallpaper','Wallpaper',{theme:choice('Color',['Lagoon','Amber','Iris']),depth:slider('Contrast',.2,1,.84),speed:slider('Motion',0,2,.64)},true)
  section('copy','Lesson',{lesson:['Series','SHOW ME HOW'],opening:['Topic','Share your screen'],step:['First step','Pick a window'],example:['Second step','Frame the details'],credit:['Closing line','Now it’s your turn']},true)
  const back=surface('paper',wallpaper(palette('.012,.52,.57','.97,.38,.085','.30,.18,.87')),[],['theme','depth','speed'])
  const pip=(key,display,wide=false)=>surface(key+'-face',fragment('pip',{SEAT:seat,BROAD:wide}),[display,source(host)],['pip-x','pip-y','size','shape'])
  const display=(key,detail=false,clean=false)=>surface(key+'-window',fragment('share',{DETAIL:detail,CLEAN:clean}),[back,source(desk)],['crop-x','crop-y','scale','margin'])
  const lesson=()=>type('lesson',39,[.072,.226,.491,.07],[.09,.102,.81,.047],720)
  const title=key=>type(key,84,[.069,.307,.48,.265],[.087,.162,.839,.179],810)
  const call=s=>type(s,52,[.069,.858,.72,.079],[.076,.572,.84,.067],700)
  const head=pip('hero',back,true)
  look('introduction','The result',105,[host],head,[lesson(),title('opening')])
  const window=display('browse')
  look('walkthrough','Walkthrough',180,[host,desk],pip('browse',window),[call('step')])
  const zoom=display('zoom',true)
  look('punch-in','Detail',150,[desk],zoom,[call('example')])
  look('screen-only','Clean screen',120,[desk],display('clean',false,true))
  look('wrap','Your turn',105,[host],head,[lesson(),title('credit')])
  look('floating-camera','Floating camera',0,[host,desk],pip('plain',window))
  return result
}

function dialogue(){
  const {section,surface,type,look,result}=edition('dialogue')
  section('speakers','Speakers',{presenter:['Presenter','Host'],interviewee:['Interviewee','Guest']})
  section('order','Framing',{order:choice('First seat',['Host','Guest']),room:slider('Gutter',.002,.052,.012),
    hostzoom:slider('Host crop',1,2.2,1),guestzoom:slider('Guest crop',1,2.2,1)})
  section('questions','Question cards',{title:['Series','THE HOT SEAT'],first:['Warm-up','What changed?'],second:['Follow-up','What did it cost?'],final:['Final question','What’s next?']})
  section('appearance','Theme',{theme:choice('Color',['Marigold','Blue','Mint']),meter:choice('Timer',['On','Off'])},true)
  const accent=palette('1.,.62,.08','.27,.55,1.','.08,.85,.58')
  const split=(key,side,top)=>surface(key,fragment('split',{SEAT:seat,CLEAN:key==='clean',SIDE:side,TOP:top,ACCENT:'vec3<f32>(.16,.17,.18)'}),
    [source(host),source(other)],['hostzoom','order','room','guestzoom'])
  const intro=split('open',false,false)
  const two=split('duo',false,true)
  const spotlight=split('focus',true,true)
  const title=()=>type('title',48,[.045,.035,.75,.085],[.052,.04,.68,.053],860)
  const card=(key,n,frames)=>{
    const base=n===0?intro:n===2?spotlight:two
    return surface(key+'-marks',fragment('marks',{INDEX:n+'.',SECONDS:(frames/30).toFixed(2),ACCENT:accent}),[base],['theme','meter'])
  }
  const q=key=>type(key,72,[.051,.822,.9,.137],[.057,.789,.89,.113],780)
  const label=(id,x,y)=>type(id,40,[x,.80,.405,.117],[.069,y,.84,.044],780)
  look('meet','Introductions',120,[host,other],card('meet',0,120),[title(),label('presenter',.05,.418),label('interviewee',.539,.848)])
  look('question','Warm-up',159,[host,other],card('ask',1,159),[title(),q('first')])
  look('spotlight','Follow-up',180,[host,other],card('follow',2,180),[title(),q('second')])
  look('quick-fire','Quick fire',150,[host,other],card('quick',3,150),[title(),q('final')])
  look('return','Sign-off',105,[host,other],card('return',0,105),[title(),label('presenter',.05,.418),label('interviewee',.539,.848)])
  look('conversation','Conversation',0,[host,other],split('clean',false,false))
  return result
}

export async function flat(id){
  const build={classic,screen,dialogue}[id]
  if(typeof build!=='function'||!['classic','screen','dialogue'].includes(id))throw Error('Unknown 2D set '+id)
  return build()
}
