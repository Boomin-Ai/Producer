// The deck returns the composed moving stage, including each label and
// the exact frame of video sampled from the current camera.
let stage = textureSampleLevel(input0,linear_sampler,uv,0.);
@VIEW
let atZero = origin.xy-sight.xy*(origin.z/min(-.0001,sight.z));
let ground = @GROUND;
let falloff = 1.025-.23*dot(uv-.5,uv-.5);
let sill = atZero.y-ground;
if (stage.a>.5 || sill>0. || sight.z>=0. || origin.z<0.) {
  // Soft, current-frame glare. Keep small lettering and skin tones clear.
  let d = vec2<f32>(.004*frame.info.y)/frame.info.xy;
  let a = textureSampleLevel(input0,linear_sampler,uv+d,0.).rgb;
  let b = textureSampleLevel(input0,linear_sampler,uv-d,0.).rgb;
  let e = textureSampleLevel(input0,linear_sampler,uv+vec2<f32>(-d.x,d.y),0.).rgb;
  let f = textureSampleLevel(input0,linear_sampler,uv+vec2<f32>(d.x,-d.y),0.).rgb;
  let bloom = max(vec3<f32>(0.),(a+b+e+f)*.25-.55);
  var radiance = stage.rgb;
  // A flush titanium toe rail connects the entire wall to the mirror.
  if (stage.a<.5 && sill>0. && sill<.014) {
    let chamfer = exp(-abs(sill-.011)*680.);
    radiance = .24*radiance+vec3<f32>(.93,.87,.76)*(.044+.37*chamfer);
  }
  return vec4<f32>(radiance*falloff+bloom*.067*frame.params.z,1.);
}

let h = saturate(sill/(-2.183821*(1.-@DECK)));
let noise = fract(52.982*fract(dot(position.xy,vec2<f32>(.06711056,.00583715))))-.5;
let grain = fract(position.y*.30925)-.5;
// Project the reflected ray into the stage. The fine satin finish
// broadens distant highlights more in depth than across the grain.
let toMirror = vec3<f32>(atZero.x,ground-sill*2.2,0.)-origin;
let scale = max(.001,dot(toMirror,-cross(sideAxis.xyz,topAxis)))*sideAxis.w*2.;
let y = .5-dot(toMirror,topAxis)/scale;
let rx = .5+dot(toMirror,sideAxis.xyz)/scale*(frame.info.y/frame.info.x);
let spread = (h*.009+.001)*frame.params.y;
let jitter = vec2<f32>(noise*.54,grain)*spread;
let p = vec2<f32>(rx,y)+jitter;
let d = vec2<f32>(.33,.91)*spread;
let a = textureSampleLevel(input0,linear_sampler,p,0.);
let b = textureSampleLevel(input0,linear_sampler,p+d,0.);
let c = textureSampleLevel(input0,linear_sampler,p-d,0.);
let e = textureSampleLevel(input0,linear_sampler,p+d.yx,0.);
let f = textureSampleLevel(input0,linear_sampler,p-d.yx,0.);
let image = (a.rgb*2.+b.rgb+c.rgb+e.rgb+f.rgb)/6.;
let g = @GLASS;
let probeX = clamp((rx-g.x)/g.z,.01,.99);
let response = textureSampleLevel(input1,linear_sampler,vec2<f32>(probeX,.95-h*.68)*@PROBE,0.).rgb;
let spec = min(frame.params.x,1.5);
let side = smoothstep(.29,.36,abs(uv.x-.5));
let fresnel = .14+.59*pow(1.-h,2.);

// Use the pedestal's elliptical footprint to cast a soft contact shadow
// on the deck. Guest and review views expose the whole polished surface.
let foot = origin.xz+sight.xz*((ground-origin.y)/min(-.001,sight.y));
let rim = length((foot-@CENTRE.xz)*vec2<f32>(1.,1.98))/(@RADIUS*@BASE);
let contact = select(1.,1.-.87*exp(-8.*max(0.,rim-1.)),@DIAL);
let tile = abs(fract(foot.x*.86+.075)-.5);
let floorColor = vec3<f32>(.022,.027,.033)+@TINT*.058*@LIGHT;

// In portrait the high screen is visible on either side of the plinth.
let tallRay = vec2<f32>(rx,g.y+g.w*(.985-.88*h))+jitter;
let highScreen = textureSampleLevel(input0,linear_sampler,tallRay,0.).rgb;
let shine = .107;
let reflection = image*fresnel+response*shine+select(vec3<f32>(0.),highScreen*side*.34,@TALL);
let seam = .98-.6*exp(-tile*172.);
let col = (floorColor+spec*reflection)*seam+grain*.018+spec*.17*exp(-abs(sill+.011)*330.);
return vec4<f32>(col*contact*falloff,1.);
