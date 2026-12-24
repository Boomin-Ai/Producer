let accent=@ACCENT;
let n=@INDEX;
let timing=@SECONDS;
let timer=frame.params.y<.5;
let p=uv;
let y=select(.132,.115,tall);
let px=1./frame.info.xy;
let t=max(frame.info.z,0.);
let src=textureSampleLevel(input0,linear_sampler,p,0.).rgb;
let eps=3.*px.y;
let offset=select(.051,.057,tall);
let width=1.-2.*offset;
let pos=(p.x-offset)/width;
var rgb=src;
if(n<.5){
  let z=select(p.y,select(p.y-.43,p.y,p.y<.55),tall);
  let alpha=smoothstep(select(.719,.349,tall),select(.908,.485,tall),z);
  rgb*=1.-.74*alpha;
}else if(timer){
  let baseline=select(.795,.766,tall);
  let track=1.-smoothstep(.001,.001+eps,abs(p.y-baseline));
  let progress=clamp(1.-t/timing,0.,1.);
  if(pos>=0.&&pos<=1.){
    rgb=mix(rgb,select(vec3<f32>(.14),accent,pos<progress),track);
  }
}
let anchor=vec2<f32>(1.-offset,select(.065,.061,tall));
let local=(uv-anchor)*frame.info.xy/min(frame.info.x,frame.info.y);
let angle=local.x+.25*local.y;
let bars=fract(angle*68.);
if(angle>-.16&&angle<0.&&abs(local.y)<.022&&bars>.3){
  let animated=sin(t*1.6+angle*21.);
  rgb=accent*(.71+.29*animated);
}
return vec4<f32>(rgb,1.);
