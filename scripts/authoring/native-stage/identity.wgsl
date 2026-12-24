// Small lower-thirds bonded to the matching display glass. Each label
// occupies one line in a shared native text surface.
let back = textureSampleLevel(input0,linear_sampler,uv,0.);
@VIEW
if(origin.z*sight.z>=0.){return back;}
let panel = .5+(origin.xy-sight.xy*((origin.z-.01)/sight.z))/@AXES;
let guest = @GUEST;
let other = @DUO && (select((panel.x < .50),(panel.y > .454),@TALL));
let g = select(@GLASS,guest,other);
let p = (panel-g.xy)/g.zw;
let width = select(.69,.46,@DUO);
let height = width*g.z*frame.info.x/(g.w*frame.info.y)*.2;
let q = (p-vec2<f32>(.043,.95-height))/vec2<f32>(width,height);
let edge = max((abs(q.x-.5)-.5)*5.,abs(q.y-.5)-.5);
if(edge>.025){return back;}
let at = vec2<f32>(q.x-.06,q.y+select(0.,1.,other))*vec2<f32>(600.,120.);
let size = select(vec2<f32>(1920.,1080.),vec2<f32>(1080.,1920.),@TALL);
let sample = textureSampleLevel(input1,linear_sampler,at/size,0.);
let lime = vec3<f32>(.85,.98,.025);
let face = mix(.074*back.rgb+.014+.08*@TINT*(1.-q.y),lime,1.-smoothstep(.018,.024,q.x));
let c = face*(1.-sample.a)+sample.rgb;
return mix(back,vec4<f32>(c,1.),1.-smoothstep(-.014,.015,edge));
