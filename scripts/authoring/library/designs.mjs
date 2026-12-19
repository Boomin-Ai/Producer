// Paint in back-to-front order. Keep each piece to one composition so it can
// travel intact as a show cue. All motion is sampled from integer frame keys.
export const designs=[]
const night='#111121',white='#FFFCF3',lime='#E8FF49',mint='#52F0C2',red='#FF573C',
  lilac='#AE99FF',blue='#3351F6',pink='#FF68BD',sand='#F3B276'
function series(group,duration,ink,accent,y=.5){
  return (slug,draw,text)=>designs.push({name:group+'-'+slug,draw,duration,ink,accent,y,text})
}
const title=series('title',54,white,lime)
title('offset',({plate,bar,ink,accent,grow})=>{
  plate(night,'#251C39')
  bar('shadow',.432,.166,accent,{x:.512,y:.512,angle:-4},grow(.432))
  bar('type',.429,.165,blue,{},grow(.429,.045))
  return {fill:ink,move:.09}
},'PRODUCER')
title('underline',({line,accent,grow})=>{
  line('rule',.35,accent,{y:.575},grow(.35,.14))
  return {font:'italic',max:.1}
},'One take')
title('press',({plate,pill,ink,accent,grow})=>{
  plate(ink)
  pill('tag',.43,.16,accent,{detail:1,angle:3},grow(.43))
  return {fill:night,zoom:1.4}
},'EXCLUSIVE')
title('slash',({repeat,bar,accent,ease})=>{
  repeat(5,(i,t)=>bar('slash-'+i,.12,.15,accent,{angle:-65,opacity:.85-t*.6},ease({x:.14+t*.1},{x:.86-t*.1})))
  return {font:'italic',move:-.045}
},'Full speed')
title('split',({plate,bar,accent,ease})=>{
  plate(night)
  for(const side of [-1,1])bar('leaf'+side,1.1,.4,accent,{angle:90},ease({x:.5+side*.15},{x:.5+side*.9}))
  return {move:0,zoom:.5}
},'OPEN')
title('tape',({repeat,bar,grow,accent,ink})=>{
  repeat(4,(i,t)=>bar('strip-'+i,.4,.045,t>.5?accent:ink,{y:.459+t*.082,angle:i*2-3},grow(.4,.036*i)))
  return {fill:night,font:'mono',max:.05}
},'TAKE 01')
title('curtain',({repeat,line,grow,ink,accent})=>{
  repeat(12,(i,t)=>line('hanger-'+i,.27,i%2?ink:accent,{angle:90,x:.22+t*.56,opacity:.25},grow(.27,t*.32)))
  return {font:'serif',zoom:1.25,max:.115}
},'Finale')
title('comet',({layer,accent,ink,ease})=>{
  layer('trail','tail',.27,.36,[accent,ink],{detail:.22},ease({angle:175},{angle:550}))
  return {font:'serif',move:.065}
},'After dark')
title('stencil',({bar,repeat,grow,accent})=>{
  repeat(3,(i,t)=>bar('bed-'+i,.416,.07,accent,{y:.448+t*.104},grow(.416,i*.065)))
  return {fill:night,zoom:1.28,max:.112}
},'CUT')
title('loop',({arc,accent,ink,reveal})=>{
  arc('sweep',.29,.011,[ink,accent],{speed:.3},reveal(.82))
  arc('tail',.275,.028,[accent,ink],{speed:-.22},reveal(.38))
  return {move:0,zoom:.8}
},'REPLAY')

const lower=series('lower',96,white,mint,.78)
lower('guest',({pill,dot,accent,grow})=>{
  pill('bed',.43,.135,night,{detail:.9},grow(.43))
  dot('lamp',.015,accent,{x:.303},grow(.015,.1))
  return {max:.056}
},'Guest')
lower('live',({bar,repeat,accent,grow,breathe})=>{
  bar('flag',.263,.24,red,{},grow(.263))
  repeat(2,(i,t)=>bar('edge-'+i,.058,.12,accent,{x:.5+(t-.5)*.62,angle:90},breathe(.048,.067)))
  return {max:.07}
},'LIVE')
lower('locator',({bar,line,ink,accent,grow})=>{
  bar('bed',.421,.13,ink,{},grow(.421))
  line('rule',.421,accent,{y:.563},grow(.421,.08))
  return {font:'mono',fill:night,max:.048}
},'Oakland, CA')
lower('caption',({pill,accent,grow})=>{
  pill('band',.455,.145,[night,blue],{detail:.31},grow(.455))
  pill('marker',.13,.024,accent,{y:.54,detail:1},grow(.13,.16))
  return {max:.052}
},'Get the words right')
lower('credit',({line,ink,repeat,grow})=>{
  repeat(2,(i,t)=>line('hairline-'+i,.367,ink,{y:.441+t*.118},grow(.367,i*.12)))
  return {font:'serif',max:.067}
},'Directed by')
lower('score',({bar,ink,accent,grow})=>{
  bar('home',.38,.185,ink,{},grow(.38))
  bar('away',.38,.16,night,{},grow(.38,.04))
  bar('timer',.22,.018,accent,{y:.561},[[0,{size:.22},'linear'],[1,{size:0}]])
  return {font:'mono',max:.064}
},'01   /   02')
lower('headline',({bar,grow,accent,ink})=>{
  bar('tab',.4,.16,accent,{angle:-3},grow(.4))
  bar('paper',.414,.13,ink,{},grow(.414,.1))
  return {font:'italic',fill:night,max:.056}
},'Breaking now')
lower('countdown',({arc,ink,accent,dot,grow})=>{
  dot('base',.094,night,{},grow(.094))
  arc('clock',.09,.07,[accent,ink],{},[[0,{detail:1},'linear'],[1,{detail:0}]])
  return {font:'mono',max:.04}
},'NEXT')
lower('segment',({bar,accent,grow,repeat})=>{
  repeat(6,(i,t)=>bar('mark-'+i,.015,.4,accent,{x:.397+t*.206,y:.56,angle:-58},grow(.015,i*.055)))
  return {max:.058,move:-.035}
},'The rundown')
lower('station',({layer,pill,ink,accent,grow})=>{
  pill('bug',.25,.255,night,{detail:1},grow(.25))
  layer('polygon','mark',.028,.92,[ink,accent],{x:.397,angle:90},grow(.028,.1))
  return {max:.049}
},'ON AIR')

const cut=series('cut',18,blue,mint)
const wipe=(size,delay=0)=>[[delay,{size:0}],[.46,{size}],[.54,{size}],[1-delay,{size:0}]]
cut('iris',({dot,ink,accent})=>{
  dot('outer',1.12,accent,{},wipe(1.12))
  dot('inner',1.09,ink,{},wipe(1.09,.11))
})
cut('venetian',({repeat,bar,ink,accent})=>{
  repeat(10,(i,t)=>bar('slat-'+i,.99,.1,i%2?ink:accent,{y:.05+i*.1},wipe(.99,t*.23)))
})
cut('foil',({layer,ink,accent})=>{
  layer('mercury','sheet',.91,.6,[ink,accent],{detail:.42,speed:1,angle:-25},[[0,{width:0}],[.49,{width:1}],[1,{width:0}]])
})
cut('diamond',({bar,ink,accent})=>{
  bar('card',1.1,1,[ink,accent],{angle:45},[[0,{angle:-45,size:0}],[.5,{angle:45,size:1.1}],[1,{angle:135,size:0}]])
})
cut('fold',({bar,ink,accent})=>{
  for(const s of [-1,1])bar('door'+s,1,.65,s<0?ink:accent,{angle:90},[[0,{x:.5+s*1.4}],[.5,{x:.5+s*.27}],[1,{x:.5+s*1.4}]])
})
cut('beam',({bar,ink,accent})=>{
  bar('flash',1.25,1,[ink,accent],{angle:32},[[0,{width:0}],[.5,{width:1}],[1,{width:0}]])
})
cut('stair',({repeat,bar,ink,accent})=>{
  repeat(8,(i,t)=>bar('stair-'+i,1,.12,[ink,accent],{angle:90,x:(i+.5)/8},[[t*.16,{y:-1}],[.46,{y:.5}],[.54,{y:.5}],[.84+t*.16,{y:2}]]))
})
cut('bloom',({layer,ink,accent})=>{
  layer('polygon','petal',1.35,1,[accent,ink],{detail:.34},[[0,{size:0,angle:0}],[.46,{size:1.35,angle:65}],[.54,{size:1.35}],[1,{size:0,angle:165}]])
})
cut('film',({layer,ink,accent})=>{
  layer('grain','emulsion',.88,1,[ink,accent],{speed:1,detail:1},[[0,{opacity:0}],[.43,{opacity:1}],[.56,{opacity:1}],[1,{opacity:0}]])
})
cut('record',({dot,arc,ink,accent})=>{
  dot('disc',1.1,night,{},wipe(1.1))
  arc('groove',.42,.035,ink,{detail:.72,speed:1.2},wipe(.42,.06))
  dot('label',.182,accent,{},wipe(.182,.125))
  dot('spindle',.028,night,{},wipe(.028,.19))
})

const ui=series('ui',33,white,lime)
ui('tap',({arc,dot,ink,accent,repeat,grow})=>{
  repeat(3,(i,t)=>arc('echo-'+i,.11,.055,i===1?accent:ink,{},[[.31*t,{size:.01,opacity:1}],[.68+.31*t,{size:.16,opacity:0}]]))
  dot('pointer',.021,accent,{},grow(.021))
})
ui('record',({arc,dot,ink,breathe})=>{
  arc('ring',.084,.05,ink)
  dot('lamp',.057,red,{},breathe(.041,.062))
})
ui('play',({layer,dot,ink,accent,grow})=>{
  dot('button',.09,ink,{},grow(.09))
  layer('polygon','play',.044,1,night,{angle:90,x:.505},grow(.044,.12))
})
ui('pause',({pill,grow,ink,repeat})=>{
  repeat(2,(i,t)=>pill('bar-'+i,.08,.22,ink,{x:.485+.03*t,detail:.32,angle:90},grow(.08,t*.16)))
})
ui('scrub',({line,dot,bar,ink,accent,ease})=>{
  line('track',.425,ink,{opacity:.6})
  dot('head',.017,accent,{},ease({x:.284},{x:.716}))
  bar('playhead',.12,.016,accent,{angle:90},ease({x:.284},{x:.716}))
})
ui('toggle',({pill,dot,ink,accent})=>{
  pill('base',.129,.5,accent,{detail:1})
  dot('handle',.051,night,{x:.467},[[.16,{x:.467}],[.44,{x:.542}],[.6,{x:.533}]])
  dot('spark',.009,ink,{y:.49},[[.16,{x:.461}],[.44,{x:.536}],[.6,{x:.527}]])
})
ui('dock',({pill,ink,accent,repeat,grow})=>{
  repeat(3,(i,t)=>pill('panel-'+i,.096,.91,i===1?accent:ink,{x:.5+(t-.5)*.41,detail:.12},grow(.096,i*.07)))
  pill('timeline',.302,.091,ink,{y:.611,detail:.34},grow(.302,.2))
})
ui('upload',({layer,bar,ink,accent,grow})=>{
  bar('tray',.12,.04,ink,{y:.596},grow(.12))
  const up=(y)=>[[0,{y:y+.042,opacity:0}],[.34,{y:y-.021,opacity:1}],[.6,{y}],[1,{y:y-.095,opacity:0}]]
  bar('stem',.062,.132,accent,{angle:90},up(.511))
  layer('polygon','arrow',.048,1,accent,{},up(.447))
})
ui('buffer',({arc,ink,accent,repeat})=>{
  repeat(4,(i,t)=>arc('arc-'+i,.071+i*.012,.072,i%2?ink:accent,{detail:.18,speed:1-t*.8,angle:i*90}))
})
ui('camera',({arc,ink,accent,repeat,grow,layer})=>{
  arc('lens',.128,.12,ink,{},grow(.128))
  repeat(5,i=>layer('polygon','blade-'+i,.087,.102,accent,{detail:.22},[[.043*i,{angle:72*i,size:.005}],[.5,{angle:90*i,size:.087}],[1,{angle:90*i+60,size:.025}]]))
})

const chart=series('data',72,white,lilac)
const columns=(values,horizontal=false)=>({bar,ink,accent})=>{
  values.forEach((v,i)=>{
    const pos=.5+(i-(values.length-1)/2)*.071
    const base=horizontal?.32:.66
    const axis=horizontal?'x':'y'
    const end=base+v*(horizontal?1:-1)
    bar('bar-'+i,v,.026/v,i===values.indexOf(Math.max(...values))?accent:ink,
      {[horizontal?'y':'x']:pos,angle:horizontal?0:90},
      [[i*.055,{size:0,[axis]:base}],[.42+i*.055,{size:v,[axis]:end}]])
  })
}
chart('rise',columns([.032,.06,.09,.135,.164]))
chart('rank',columns([.16,.131,.09,.031],true))
chart('compare',({arc,ink,accent,reveal})=>{
  arc('outer',.29,.15,ink,{angle:-90},reveal(.83))
  arc('inner',.23,.18,accent,{angle:-90},reveal(.57))
})
chart('share',({arc,ink,accent,reveal})=>{
  arc('total',.252,.51,ink,{opacity:.24})
  arc('share',.252,.51,accent,{angle:-90},reveal(.73))
})
chart('milestones',({line,dot,ink,accent,repeat,grow})=>{
  line('axis',.39,ink,{},grow(.39))
  repeat(5,(i,t)=>dot('step-'+i,i===4?.029:.019,i===4?accent:ink,{x:.31+t*.38},grow(i===4?.029:.019,i*.083)))
})
chart('horizon',({repeat,bar,ink,accent})=>{
  repeat(16,(i,t)=>bar('cell-'+i,.066,.16,i<11?accent:ink,{angle:90,x:.29+t*.42},[[.023*i,{opacity:.14}],[.17+.023*i,{opacity:1}]]))
})
chart('radar',({layer,ink,accent,repeat,arc,grow})=>{
  repeat(3,i=>layer('polygon','grid-'+i,.1*(i+1),.018,ink,{detail:.34,opacity:.38},grow(.1*(i+1),i*.05)))
  layer('polygon','value',.204,.68,accent,{detail:.34,opacity:.66},grow(.204,.14))
  arc('scan',.328,.016,ink,{detail:.27,speed:.55})
})
chart('distribution',columns([.045,.073,.133,.18,.108,.051,.029]))
chart('scatter',({dot,ink,accent,repeat,grow})=>{
  repeat(13,(i,t)=>{
    const r=.011+.004*(i%5)
    dot('sample-'+i,r,i===9?accent:ink,{x:.26+t*.48,y:.69-t*.34+.064*Math.cos(i*5)},grow(r,t*.31))
  })
})
chart('pulse',({bar,dot,layer,ink,accent,reveal,grow})=>{
  bar('baseline',.444,.003,ink,{opacity:.54},grow(.444))
  layer('ribbon','line',.39,.02,accent,{angle:-13},reveal())
  dot('origin',.016,ink,{},grow(.016,.14))
})

const sound=series('audio',60,mint,sand)
function spectrum(n,heights,fringe=false){
  return ({pill,ink,accent,repeat})=>{
    repeat(n,(i,t)=>{
      const keys=Array.from({length:9},(_,j)=>[j/8,{size:heights(i,j,t)}])
      pill('level-'+i,.102,.09,i%4===0?accent:ink,{angle:90,x:.265+t*.47,detail:fringe?.04:1},keys)
    })
  }
}
sound('voice',spectrum(13,(i,j,t)=>.02+Math.abs(Math.sin(i*3.7+j*1.4))*Math.sin(t*Math.PI)*.13))
sound('meter',spectrum(9,(i,j,t)=>.02+.14*Math.abs(Math.cos(j*.39+t*3)),true))
sound('stereo',spectrum(2,(i,j)=>.03+.21*Math.abs(Math.cos(j*.6-i*.5)),true))
sound('vinyl',({dot,arc,ink,accent,repeat,grow})=>{
  dot('record',.245,night,{},grow(.245))
  repeat(6,i=>arc('groove-'+i,.122+.017*i,.015,ink,{speed:.49,opacity:.36,angle:i*6,detail:.72},grow(.122+.017*i,.04*i)))
  dot('label',.083,accent,{},grow(.083,.125))
  dot('pin',.01,night,{},grow(.01,.24))
})
sound('headroom',({bar,ink,accent,repeat})=>{
  repeat(12,(i,t)=>bar('led-'+i,.085,.091,i>9?red:i>7?accent:ink,{y:.72-t*.44},
    Array.from({length:12},(_,j)=>[j/11,{opacity:t<.7+.29*Math.sin(j*1.32)?1:.15},'hold'])))
})
sound('echo',({repeat,arc,ink,accent})=>{
  repeat(6,(i,t)=>arc('ring-'+i,.21,.09,i%2?ink:accent,{angle:-55,detail:.306},[[t*.38,{size:.013,opacity:1}],[.62+t*.38,{size:.35,opacity:0}]]))
})
sound('sub',({dot,ink,accent,arc})=>{
  for(const [i,color] of [ink,night,accent].entries()){
    const size=.25-.07*i
    dot('cone-'+i,size,color,{},Array.from({length:11},(_,j)=>[j/10,{size:size*(j%2?.72:1)}]))
  }
  arc('case',.273,.013,ink)
})
sound('tuner',({repeat,bar,accent,ink,ease})=>{
  repeat(15,(i,t)=>bar('tick-'+i,i%2===0?.042:.024,.06,ink,{angle:90,x:.285+t*.43}))
  bar('needle',.086,.027,accent,{angle:90},ease({x:.32},{x:.613}))
})
sound('feedback',({layer,repeat,accent,ink,reveal})=>{
  repeat(5,(i,t)=>layer('ribbon','wave-'+i,.38,.012,[ink,accent],{speed:1+t,angle:-40+t*80,opacity:.9},reveal()))
})
sound('kick',({layer,bar,repeat,ink,accent,grow})=>{
  bar('floor',.4,.006,accent,{y:.63},grow(.4))
  repeat(7,(i,t)=>layer('bounce','drum-'+i,.11,.178,[ink,accent],{x:.31+t*.38,y:.63,speed:1+i*.16,detail:.9}))
})

const backdrop=series('backdrop',120,blue,pink)
backdrop('aurora',({plate,layer,ink,accent,repeat,ease})=>{
  plate(night)
  repeat(3,(i,t)=>layer('haze','veil-'+i,.78,.44,[i===1?ink:accent,night],{y:.17+t*.66,angle:-35,detail:.93},ease({x:t},{x:1-t})))
})
backdrop('dusk',({plate,dot,layer,accent,ease})=>{
  plate('#371F73',red)
  dot('sun',.193,[white,accent],{},ease({y:.45},{y:.68}))
  layer('ridge','coast',.83,.36,[night,'#5B2756'],{y:.63,speed:.31,detail:.44})
})
backdrop('sea',({plate,layer,ink,repeat})=>{
  plate('#CCF6ED','#775EE3')
  repeat(3,(i,t)=>layer('waves','wave-'+i,.93,.68,[i?ink:mint,night],{y:.46+t*.25,speed:t+.5,opacity:.52+t*.4,detail:.36}))
})
backdrop('solar',({layer,ink,accent})=>{
  layer('radial','aura',.8,1,[accent,ink],{detail:.01},[[0,{x:.33}],[.55,{x:.6}],[1,{x:.33}]])
  layer('grain','dither',1,.122,[night,white],{detail:.4,speed:1})
})
backdrop('iris',({plate,layer,ink,accent})=>{
  plate(night)
  layer('prism','spectrum',1.2,1,[ink,accent],{detail:.35,speed:.062})
  layer('iris','window',.65,1,ink,{detail:.31},[[0,{size:.02}],[.47,{size:.696}],[1,{size:1.16}]])
})
backdrop('broadcast',({plate,bar,repeat,ink,accent,ease})=>{
  plate(night,ink)
  repeat(9,(i,t)=>bar('beam-'+i,1.2,.037,accent,{angle:57,opacity:.035+t*.15},ease({x:-.6+t*1.6},{x:t*1.6})))
})
backdrop('frost',({plate,layer,repeat,ink,accent})=>{
  plate(white,'#A6C0FC')
  repeat(5,(i,t)=>layer('haze','cloud-'+i,.52,.59,[i%2?ink:accent,white],{y:.2+t*.6,opacity:.47,detail:1},[[0,{x:t}],[.43,{x:.5}],[1,{x:1-t}]]))
})
backdrop('studio',({plate,layer,repeat,ink,accent,spin})=>{
  plate('#0D0D13')
  repeat(3,(i,t)=>layer('neon','strip-'+i,.72,.0025,[ink,accent],{y:.15+t*.7,detail:.76},spin(i*60,29)))
})
backdrop('cinema',({plate,layer,ink,ease})=>{
  plate(night,'#0F0D11')
  layer('particle','dust',1.1,1,[sand,white],{speed:1.75,detail:.62})
  layer('haze','leak',.84,.53,[red,ink],{y:.119,detail:1,opacity:.66},ease({x:-.25},{x:.36}))
})
backdrop('halftone',({plate,repeat,dot,ink,accent,breathe})=>{
  plate(ink)
  repeat(15,i=>dot('spot-'+i,.1,accent,{x:.1+i%5*.2,y:.166+Math.floor(i/5)*.333},breathe(.028+.066*(i%5),.146-.021*(i%5))))
})

const mark=series('mark',48,lime,white)
mark('asterisk',({repeat,pill,ink,accent,spin})=>{
  repeat(6,i=>pill('stroke-'+i,.219,.115,i===3?accent:ink,{detail:1},spin(i*30,118)))
})
mark('rings',({repeat,arc,ink,accent,reveal})=>{
  repeat(6,i=>arc('turn-'+i,.093+i*.031,.078,[ink,accent],{angle:i*35,speed:i%2?.53:-.24},reveal(.56)))
})
mark('compass',({arc,layer,accent,ink,spin})=>{
  arc('rim',.266,.009,accent)
  layer('polygon','needle',.238,.057,ink,{detail:.11},spin(0,270))
  layer('polygon','axis',.192,.095,accent,{detail:.11},spin(45,-270))
})
mark('bloom',({repeat,layer,ink,accent,spin})=>{
  repeat(7,i=>layer('disc','petal-'+i,.273,.27,[ink,accent],{opacity:.59},spin(i*180/7,180)))
})
mark('spiral',({repeat,bar,ink,accent,spin})=>{
  repeat(13,(i,t)=>bar('arm-'+i,.29-t*.234,.115,i%2?accent:ink,{},spin(i*13,i*6+125)))
})
mark('focus',({repeat,line,arc,ink,accent,grow})=>{
  repeat(4,i=>line('axis-'+i,.056,ink,{angle:i%2*90,x:[.28,.5,.72,.5][i],y:[.5,.28,.5,.72][i]},grow(.056,i*.061)))
  arc('sight',.11,.051,accent,{},grow(.11))
})
mark('orbit',({repeat,dot,ink,accent})=>{
  repeat(8,(i,t)=>dot('satellite-'+i,.012+.014*t,i%2?accent:ink,{},
    Array.from({length:12},(_,j)=>{
      const a=i*Math.PI/4+j*Math.PI*2/11
      return [j/11,{x:.5+.21*Math.cos(a),y:.5+.086*Math.sin(a),size:.024+.012*Math.sin(a)},'linear']
    })))
})
mark('tiles',({bar,repeat,grow,ink,accent})=>{
  repeat(9,i=>bar('tile-'+i,.042,1,i%4===0?accent:ink,{x:.395+i%3*.105,y:.395+Math.floor(i/3)*.105,angle:45},grow(.042,i*.046)))
})
mark('spark',({bar,ink,accent,repeat,breathe})=>{
  repeat(4,(i,t)=>bar('ray-'+i,.176,.038,i%2?accent:ink,{angle:i*45},breathe(i%2?.229:.075,i%2?.062:.251)))
})
mark('wheel',({layer,arc,ink,accent,grow})=>{
  layer('turbine','rotor',.229,.25,[ink,accent],{speed:.62,detail:.6},grow(.229))
  arc('bezel',.261,.019,accent,{detail:.81,speed:-.28},grow(.261,.09))
})

const light=series('light',54,pink,lilac)
light('arc',({arc,ink,accent,layer,reveal})=>{
  arc('sweep',.228,.065,[ink,accent],{speed:.45},reveal(.85))
  layer('haze','core',.176,1,[ink,accent],{detail:1,opacity:.68},reveal(.9))
})
light('laser',({repeat,layer,ink,accent,ease})=>{
  repeat(4,(i,t)=>layer('neon','shaft-'+i,.72,.003,[ink,accent],{detail:.81,angle:-12},ease({y:t*.5-.17},{y:.66+t*.5})))
})
light('sunburst',({layer,ink,accent,grow})=>{
  layer('burst','blast',.161,.53,[ink,accent],{speed:1,detail:.92},grow(.161))
})
light('flare',({layer,ink,accent,ease})=>{
  layer('flare','flare',.012,.33,[ink,white],{detail:.82,speed:1},ease({x:.22,y:.65},{x:.78,y:.35}))
})
light('twilight',({layer,ink,accent,ease})=>{
  layer('particle','flecks',.682,.78,[ink,accent],{speed:3.2,detail:.81},ease({y:.75},{y:.36}))
})
light('finder',({layer,ink,accent,arc,grow})=>{
  layer('prism','light',.25,1,[ink,accent],{detail:.38,speed:.21},grow(.25))
  layer('iris','mask',.236,.6,ink,{detail:.27},grow(.236,.08))
  arc('rim',.267,.012,white,{speed:.28,detail:.83},grow(.267))
})
light('pulse',({layer,ink,accent,repeat,breathe})=>{
  repeat(3,(i,t)=>layer('haze','light-'+i,.31,.87,[i===1?ink:accent,night],{detail:.92,x:.31+t*.38,opacity:.75},breathe(.062+t*.271,.358-t*.26)))
})
light('trace',({layer,ink,accent,repeat,reveal})=>{
  repeat(4,(i,t)=>layer('ribbon','silk-'+i,.354,.012,[ink,accent],{speed:.4+i*.12,angle:-15,y:.469+t*.062},reveal()))
})
light('tunnel',({layer,ink,accent,repeat})=>{
  repeat(6,(i,t)=>layer('polygon','edge-'+i,.13,.023,[ink,accent],{detail:.34},
    [[t*.37,{size:.01,angle:0,opacity:0}],[.14+t*.37,{size:.1,opacity:1}],[.63+t*.37,{size:1.16,angle:65,opacity:0}]]))
})
light('glint',({layer,ink,accent,repeat,spin})=>{
  repeat(3,i=>layer('neon','glint-'+i,.29-i*.044,.008,[ink,accent],{detail:.92},spin(60*i,165)))
})

const show=series('show',78,white,'#FF9B45')
show('round',({dot,arc,ink,accent,grow})=>{
  dot('spot',.235,night,{},grow(.235))
  arc('sweep',.25,.035,[ink,accent],{detail:.81,speed:.3},grow(.25,.12))
  return {font:'mono',max:.059}
},'ROUND 1')
show('winner',({layer,ink,accent,repeat,grow})=>{
  repeat(12,(i,t)=>layer('polygon','confetti-'+i,.021,1,i%2?ink:accent,{detail:i%3*.1},[[0,{size:0,x:.5,y:.5}],[.34,{size:.027,x:.18+t*.64,y:.25+i%4*.04}],[1,{size:0,y:.9,angle:270}]]))
  return {zoom:.38}
},'WINNER')
show('question',({pill,ink,accent,grow,layer})=>{
  pill('speech',.429,.234,ink,{detail:.47},grow(.429))
  layer('polygon','tail',.054,1,ink,{x:.37,y:.593,angle:180},grow(.054,.06))
  return {fill:night,max:.057}
},'Ask us anything')
show('signal',({arc,ink,accent,repeat,reveal,dot,grow})=>{
  repeat(4,i=>arc('signal-'+i,.114+i*.026,.1,i%2?ink:accent,{angle:-150},reveal(.34)))
  dot('source',.018,ink,{},grow(.018))
  return {dy:.092,max:.054}
},'Connected')
show('interval',({pill,ink,accent,repeat,breathe})=>{
  repeat(3,(i,t)=>pill('pause-'+i,.081,.169,i===1?accent:ink,{angle:90,detail:1,x:.457+t*.086,y:.396},breathe(i===1?.082:.031,i===1?.031:.082)))
  return {dy:.073,max:.067,font:'sans'}
},'Back soon')
show('count',({arc,repeat,ink,accent})=>{
  repeat(10,(i,t)=>arc('tick-'+i,.23,.1,i%2?ink:accent,{detail:.08,angle:i*36},[[t*.88,{opacity:1},'hold'],[t*.88+.1,{opacity:.1}]]))
  return {font:'mono',max:.14}
},'03')
show('versus',({plate,bar,ink,accent,grow})=>{
  plate(night)
  bar('strike',.39,.147,accent,{angle:-55},grow(.39))
  bar('seal',.126,.87,night,{angle:-9},grow(.126,.05))
  return {font:'italic',zoom:1.8,max:.106}
},'VS')
show('final',({plate,line,repeat,ink,accent,grow})=>{
  plate(night,'#371E15')
  repeat(6,(i,t)=>line('rule-'+i,.18+t*.11,i%3?accent:ink,{y:i<3?.391+i*.012:.586+(i-3)*.012},grow(.18+t*.11,t*.24)))
  return {font:'serif',max:.09}
},'The End')
show('hotline',({bar,ink,accent,repeat,grow})=>{
  repeat(12,(i,t)=>bar('tone-'+i,.071,.11,i%2?ink:accent,{angle:90,x:.321+t*.358,y:.384},grow(.027+i%5*.012,t*.28)))
  return {font:'mono',dy:.03,max:.067}
},'CALL IN')
show('standby',({repeat,bar,grow,plate})=>{
  plate(night)
  const bars=[white,lime,mint,blue,pink,red,lilac]
  repeat(7,(i,t)=>bar('test-'+i,.093,.34,bars[i],{angle:90,x:.293+t*.414,y:.417},grow(.093,t*.19)))
  return {font:'mono',dy:.108,max:.061}
},'STAND BY')
