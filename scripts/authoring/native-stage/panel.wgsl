// D-section glass on a curved backing. Tube shoulders and metallic end
// caps stop at the outer aperture of the machined screen housing.
@VIEW
let d = origin.xz-vec2<f32>(0.,3.);
let bq = dot(d,sight.xz);
let aq = max(.0001,dot(sight.xz,sight.xz));
let travel = (sqrt(max(0.,bq*bq-aq*(dot(d,d)-11.9716)))-bq)/aq;
let hit = origin+sight*travel;
let n = normalize(vec2<f32>(0.,3.)-hit.xz);
let x = atan2(hit.x,3.-hit.z)*1.373739;
let u = 18.*x+1.08;
let pixel = clamp(fwidth(u),.0001,.55);
// BEGIN DIAL
let medal = textureSampleLevel(input1,linear_sampler,uv,0.);
// The iris also tags pixels guaranteed to be covered by the host.
if (medal.a>.125) { return medal; }
// END DIAL

// Both openings share the physical plane of the collar in glass.wgsl.
// The recessed camera surface sits at z=0. Keep glass on the room side
// of the aperture and cull covered optics before solving each lens.
let unit = select(.0064,.00355,@TALL);
let lip = .5+(origin.xy+sight.xy*((6.55146*unit-origin.z)/min(-.0001,sight.z)))/@AXES;
let other = @DUO && select((lip.x < .5),(lip.y > .454),@TALL);
let g = select(@GLASS,@GUEST,other);
let window = (lip-g.xy)/g.zw;
let gap = (abs(window-.5)-.5)*g.zw*vec2<f32>(frame.info.x/frame.info.y,1.);
let opening = max(gap.x,gap.y)-unit*2.72;
if (opening< -.009) { return vec4<f32>(0.); }

let tangent = vec2<f32>(n.y,-n.x);
let cosine = max(.08,-dot(sight.xz,n));
let slope = dot(sight.xz,tangent)/cosine;
let depth = .38+.32*frame.params.z;
let rod = opticFlute(u,slope,depth,pixel);
let backing = .5-hit.y/@WALL;
let y = backing+sight.y*rod.z*depth*.024167/cosine;
let upper = y-.065+.104*x*x;
let lower = .49-(@GROUND)/@WALL-y;
let endDist = min(min(upper,lower),select(2.,opening,gap.x<.019))*18.;
let shift = backing-y;
let railDist = min(upper+shift,lower-shift)*18.;
let spill = textureSampleLevel(input0,linear_sampler,clamp(window,vec2<f32>(.01),vec2<f32>(.99))*@PROBE,0.).rgb;
let bounce = spill*(.24+.76*exp(-5.*max(0.,opening)));
let normalXZ = normalize(rod.x*depth*tangent+rod.z*n);
let normal = vec3<f32>(normalXZ.x,0.,normalXZ.y);
let reflected = opticReflection(normalize(sight),normal,pixel,bounce,endDist);

// The current beat and director hue drive the emitters and the backing.
let bass = @PULSE;
let air = @HIGH;
let phase = .43*rod.lane-6.2831853*@CHASE;
let wave = .5+.5*cos(phase);
let offset = frame.params.w*(1.66*sin(.43*rod.lane+1.4*y+1.10)+.46*wave-.23);
let color = .5+.5*cos(vec3<f32>(4.77,2.6756,.5812)-6.2831853*frame.stageLook.y+offset);
let hue = .019+color*color*color;
let rise = 1.-smoothstep(-.10,.13,lower-.88*bass-.16*wave);
let intensity = frame.params.x*@LIGHT*(.275+.54*wave*wave+.65*rise+.48*bass+.17*air)*mix(.98,.51,smoothstep(.37,2.1,origin.z));
let light = hue*intensity;
let guide = opticGuide(rod.x,rod.z,slope,depth,pixel,1.-air*.63,endDist);
let rim = exp(-abs(rod.z-.28)*14.);
let body = guide*(light+.041*intensity)+light*(@FILL+.37*rim);
let surround = .006+@GAP*light;
let aa = max(.002,.52*pixel);
var tube = body+reflected+.035*bounce;
if (endDist < .26+aa) {
  let seat = opticSocket(rod.x,endDist,pixel,light);
  tube = mix(seat,tube,smoothstep(.26-aa,.26+aa,endDist));
}
let bank = mix(surround,tube,rod.coverage);
let rail = exp(-abs(railDist+.048)*35.)+.13*exp(-abs(railDist+.077)*6.);
let steel = vec3<f32>(.009,.012,.017)+.16*exp(-abs(railDist+.19)*28.);
let cove = mix(steel,bank,smoothstep(-aa,aa,railDist));
let luminous = frame.params.y*rail*vec3<f32>(1.08,.89,.65);
let rgb = pow(1.-exp(-1.42*(cove+luminous)),vec3<f32>(.68));
return vec4<f32>(rgb,0.);
