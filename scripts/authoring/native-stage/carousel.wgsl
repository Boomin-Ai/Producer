// A focal plane and a pair of wings. Three leaves cover both neighbours while
// a new one arrives. Sample the registered print only after intersecting
// the moving plane. The same stage angle rotates both output apertures.
let back = textureSampleLevel(input0,linear_sampler,uv,0.);
let angle = clamp(frame.stageLook.z,0.,1.)*@COUNT;
@VIEW
let mid = select(vec2<f32>(.343,.425),vec2<f32>(.5,.662),@TALL);
let nearest = floor(angle+.5);
// The two neighbours occupy disjoint half-spaces behind the hero.
// Resolve both in a single pass to leave one UHD surface for live type.
let planeX = .5+(origin.x-sight.x*(origin.z/min(-.001,sight.z)))/@AXES.x;
let splitX = mid.x + (nearest-angle)*select(.17,.28,@TALL);
let side = select(-1.,1.,planeX>splitX);
let leaf = nearest+side*frame.params.x;
let index = (leaf+@COUNT)%@COUNT;
let offset = leaf-angle;
let distance = abs(offset);
if (distance>=1.49) {return back;}
let bank = clamp(offset,-1.,1.);
let weight = smoothstep(.02,1.13,distance);
let yaw = -.78*bank;
let cs = cos(yaw);
let sn = sin(yaw);
let normal = vec3<f32>(sn,0.,cs);
let across = vec3<f32>(cs,0.,-sn);
let travel = select(.222,.386,@TALL)*(bank+.29*(offset-bank)+select(.082,.121,@TALL)*sin(bank*3.141593));
let height = select(.697,.397,@TALL);
let point = mid+vec2<f32>(travel,weight*.002);
let centre = vec3<f32>((point-.5)*@AXES*.938,.186-.288*weight);
let rel = origin-centre;
let cosine = dot(sight,normal);
if (cosine>-.055) {return back;}
let depth = -dot(normal,rel)/cosine;
let local = rel+sight*depth;
let scale = height*2.05*(1.-.26*weight);
let pos = vec2<f32>(dot(across,local),-local.y)/scale;
let q = abs(pos)-vec2<f32>(.375,.5)+.024;
let d = length(max(q,vec2<f32>(0.)))+min(max(q.x,q.y),0.)-.024;
if (depth<=0. || d>.068) {return back;}
let xy = clamp(pos/vec2<f32>(.75,1.)+.5,vec2<f32>(.002),vec2<f32>(.998));
let cell = vec2<f32>(index%3.,floor(index/3.));
let art = textureSampleLevel(input1,linear_sampler,(cell+xy)/vec2<f32>(3.,@ROWS),0.).rgb;
let glint = exp(-abs(pos.x-.26*pos.y+bank*.92-.46)*18.);
let tint = @TINT;
let strip = vec3<f32>(.855,.993,.065);
let line = exp(-abs(d-.009)*325.);
let rim = vec3<f32>(.72,.79,.98)*(.36+.29*cos(d*576.)+glint)+.26*tint;
let front = art*(.99-weight*.29)+.074*glint;
let bezel = mix(front,rim+line*strip, smoothstep(-.001,.002,d));
let blur = exp(-abs(d-.012)*46.);
let bg = back.rgb*(1.-.62*blur)+tint*blur*.26;
let coverage = 1.-smoothstep(.012,.015,d);
let rgba = vec4<f32>(mix(bg,bezel,coverage),max(back.a,coverage));
return mix(rgba,back,smoothstep(1.01,1.49,distance));
