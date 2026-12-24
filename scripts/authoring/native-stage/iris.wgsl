// Eight brushed shutter leaves, in the same local frame as the turning die.
// With the iris parked the original AIC face remains untouched.
let plate = textureSampleLevel(input0,linear_sampler,uv,0.);
let state = frame.stageLook;
let opened = @OPEN;
let aperture = select(opened,min(1.,opened*1.7),state.w==2.);
@VIEW
// Mark the interior of the opaque host in the free alpha range (0,.5).
// The wall can skip its optics here. Keep the entire rim and its spill
// outside this conservative rectangle, even with the host disconnected.
if (plate.a < .5) {
  if (origin.z*sight.z < 0.) {
    let g = @GLASS;
    let panel = .5+(origin.xy-sight.xy*(origin.z/sight.z))/@AXES;
    if (all(abs(panel-g.xy-.5*g.zw) < .5*g.zw-.04)) {
      return vec4<f32>(0.,0.,0.,.25);
    }
  }
  return plate;
}
if (aperture < .001 || state.w < .5) {return plate;}
let delta = (origin-@CENTRE)/@RADIUS;
let t = frame.info.z*frame.params.x;
let yaw = @YAW+.149*sin(t*.57);
let cs = cos(yaw);
let sn = sin(yaw);
let n = vec3<f32>(-sn,0.,cs);
let f = delta-sight*(dot(delta,n)/dot(sight,n));
let p = vec2<f32>(f.x*cs+f.z*sn,-f.y);
let rad = length(p);
if (rad>.84) {return plate;}
let a = atan2(p.y,p.x);
let spin = a+aperture*.82-rad*.78;
let seam = fract(spin*1.273239545+.5);
let blade = cos((seam-.5)*.785398);
let d = rad*blade-aperture*.99;
let idx = state.w-1.;
let tile = vec2<f32>(idx%3.,floor(idx/3.));
let art = textureSampleLevel(input1,linear_sampler,(tile+.5+p*.59)/vec2<f32>(3.,2.),0.).rgb;
let tint = @TINT;
let brass = vec3<f32>(.87,.99,.12);
let white = vec3<f32>(.92,.94,1.);
let glint = exp(-abs(p.x+.31*p.y+.48*sin(.78*t))*16.);
let engine = .18+.13*cos(a*3.-t)+.14*glint;
let grooves = cos(rad*475.-a*.4);
let edge = exp(-abs(rad-.79)*132.);
let guilloche = cos(194.*rad+5.*cos(32.*a+t*.1))*.012*smoothstep(.38,.75,rad);
let body = vec3<f32>(.03,.032,.062)+tint*(engine*(.22+.72*rad*rad)+guilloche)+glint*.046;
let sparks = pow(max(.0,cos(48.*a-1.4*t)),6.);
let enamel = art.r*white+art.g*brass+art.b*mix(tint,white,.75);
let dial = body+enamel*(.88+.13*state.x+.38*glint)+edge*(.95*brass*sparks+tint*.52);
let bevel = exp(-abs(d)*88.);
let blades = (.055+seam*.14+.045*grooves+.16*glint)*white+tint*.21;
let lip = exp(-abs(seam-.045)*46.);
let cover = mix(plate.rgb,blades+lip*.34*white,smoothstep(.0,.105,aperture));
let finalFace = mix(cover,dial,1.-smoothstep(-.015,.0,d))+bevel*brass*.91;
return vec4<f32>(mix(plate.rgb,finalFace,1.-smoothstep(.805,.826,rad)),1.);
