// A separate, solid guest token carried by the front ring. It tilts out
// over the dial during Q&A. Empty seat leaves the invitation visible.
let behind = textureSampleLevel(input0,linear_sampler,uv,0.);
let look = frame.stageLook;
if (look.w != 2. || look.z < .65) {return behind;}
@VIEW
let extent = smoothstep(.65,1.,look.z);
let hub = @CENTRE+vec3<f32>(0.,.014,.115);
let yaw = @YAW+.149*sin(frame.info.z*.57*frame.params.x)+1.31*(1.-extent);
let cs = cos(yaw);
let sn = sin(yaw);
let n = vec3<f32>(-sn,0.,cs);
let incidence = dot(sight,n);
if (incidence>-.01) {return behind;}
let ray = origin-hub;
let depth = -dot(ray,n)/incidence;
let pos = ray+sight*depth;
let f = vec2<f32>(pos.x*cs+pos.z*sn,-pos.y)/(@RADIUS*.758*max(.001,extent));
let r = length(f);
if (depth<0. || r>1.09) {return behind;}
let pixel = textureSampleLevel(input1,linear_sampler,.5+f*.473,0.);
if (pixel.a<.5) {return behind;}
let tint = @TINT;
let key = pow(max(0.,cos(atan2(f.y,f.x)*3.+frame.info.z*.61)),4.);
let beam = exp(-abs(f.x-.23*f.y-.8*sin(frame.info.z)) * 12.);
let steel = vec3<f32>(.86,.91,.99);
let rim = steel*(.25+.25*cos(218.*r)+.33*key)+tint*.37;
let glow = exp(-abs(r-.94)*125.);
let face = pixel.rgb*(.93+look.x*.05)+beam*.054*steel;
let light = vec3<f32>(.82,1.,.01)*glow;
let surface = mix(face,rim,smoothstep(.925,.94,r))+light;
let shadow = behind.rgb*(.31+.69*smoothstep(1.,1.09,r));
let plate = mix(surface,shadow,smoothstep(.992,1.,r));
return vec4<f32>(plate,max(behind.a,1.-smoothstep(.99,1.,r)));
