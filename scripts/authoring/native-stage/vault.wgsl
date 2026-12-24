// A curved wall of black nickel flutes. The emitter is reflected around
// each flute with a different normal. World distance uses picture heights.
let aspect = frame.info.x/frame.info.y;
@VIEW
let medal = textureSampleLevel(input1,linear_sampler,uv,0.);
if (medal.a > .5) {return medal;}
// The installation sits inside a circular cyclorama.
let d = origin.xz-vec2<f32>(0.,3.);
let bq = dot(d,sight.xz);
let aq = max(.0001,dot(sight.xz,sight.xz));
let travel = (sqrt(max(0.,bq*bq-aq*(dot(d,d)-11.9716)))-bq)/aq;
let hit = origin+sight*travel;
let x = atan2(hit.x,3.-hit.z)*1.373739;
let y = .5-hit.y/@WALL;
let t = frame.info.z;
let g = @GLASS;
// Align the machined pocket to the front lip of the curved metal wall.
let unit = select(.0064,.00355,@TALL);
let lipAt = .5+(origin.xy+sight.xy*((6.55146*unit-origin.z)/min(-.0001,sight.z)))/@AXES;
let window = (lipAt-g.xy)/g.zw;
let b = (abs(window-.5)-.5)*g.zw*vec2<f32>(aspect,1.);
let pocket = max(b.x,b.y)-2.72*unit;
if (pocket< -.009) {return vec4<f32>(0.);}
let spill = textureSampleLevel(input0,linear_sampler,clamp(window,vec2<f32>(.01),vec2<f32>(.99))*@PROBE,0.).rgb;
let falloff = exp(-4.5*max(0.,pocket));
let power = frame.params.x*@LIGHT;
let neon = frame.params.y;
let silver = vec3<f32>(.84,.91,1.);
let wash = vec3<f32>(.65,.73,.78);
let tungsten = vec3<f32>(1.,.824,.61);
let u = x*1.25;
let grooves = fract((u+.045)*24.);
let fac = grooves*2.-1.;
let k = sqrt(max(0.,1.-fac*fac));
let nz = k*.65+.35;
let angle = fac*.67+u*.42;
let light = .34*sin(t*.47)+.1;
let strip = exp(-abs(angle-light)*33.)+.19*exp(-abs(angle+.42)*9.);
let ceiling = y-.065+.104*x*x;
let band = abs(ceiling);
let base = vec3<f32>(.034,.041,.053);
let fade = .12+exp(-abs(y-.25)*5.);
// End-to-end seams and highlights on the chamfer of each metal rib.
let trim = exp(-abs(grooves-.094)*53.)*(.035+.31*fade);
let wall = silver*trim+ (base + silver*strip*.23*fade + wash*(.106+.079*cos(5.*u+t*.31))*power)*nz;
let key = exp(-abs(y-.15+.16*x*x)*8.)*power;
let fill = (.06+.38*falloff)*spill*(.19+strip+.38*k);
var col = wall+fill+wash*(key*.32*nz*nz+exp(-abs(y-@DECK)*12.)*.24);
let cov = smoothstep(-.004,.002,ceiling);
let ceilingMetal = silver*(.04+.21*exp(-abs(ceiling+.023)*140.));
col = mix(ceilingMetal,col,cov);
let led = .71*exp(-band*420.)+.075*exp(-band*73.);
col += neon*led*silver;
let lens = vec2<f32>(fract((u+.054)*3.25)-.5,(ceiling+.011)*26.);
let bulb = dot(lens,lens);
let shine = exp(-bulb*37.);
let cone = (exp(-abs(lens.x)*5.)*exp(-abs(ceiling)*11.))*nz*cov;
col += power*tungsten*(shine+.255*cone);
let foot = .5-(@GROUND)/@WALL-y;
let lip = clamp((.054-foot)*24.,0.,1.);
let grad = .059+.18*exp(-abs(foot-.031)*400.);
col = mix(col,grad*silver+.17*spill,lip);
col += neon*(tungsten*.61*exp(-abs(foot-.010)*460.)+wash*.33*exp(-abs(foot-.013)*60.));
let socket = 1.-smoothstep(.002,.009,pocket);
col = mix(col,.073*silver+.17*spill,socket);
return vec4<f32>(col,0.);
