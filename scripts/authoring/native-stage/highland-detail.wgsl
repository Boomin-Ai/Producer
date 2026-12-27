// Behind the depth pass. Cloud fields follow the lens, including when the
// operator leaves the prescribed course and tilts up from the valley floor.
let layer=textureSampleLevel(input0,linear_sampler,uv,0.);
if(layer.a>.999){
  let v=uv*(1.-uv);
  let falloff=.82+.18*smoothstep(.0,.048,v.x*v.y);
  let px=vec2<f32>(1.35,0.)/frame.info.xy;
  let py=vec2<f32>(0.,1.35)/frame.info.xy;
  let near=(textureSampleLevel(input0,linear_sampler,uv+px,0.).rgb+
            textureSampleLevel(input0,linear_sampler,uv-px,0.).rgb+
            textureSampleLevel(input0,linear_sampler,uv+py,0.).rgb+
            textureSampleLevel(input0,linear_sampler,uv-py,0.).rgb)*.25;
  let rgb=clamp(layer.rgb+clamp((layer.rgb-near)*.91,vec3<f32>(-.052),vec3<f32>(.052)),vec3<f32>(0.),vec3<f32>(1.));
  let film=rgb*rgb*(3.-2.*rgb);
  let grade=mix(rgb,film,.51);
  let grain=textureSampleLevel(input1,linear_sampler,fract(uv*frame.info.xy/256.),0.).r;
  return vec4<f32>(falloff*grade+(.028*grain-.014),1.);
}
let off=(uv-.5)*vec2<f32>(frame.info.x/frame.info.y,-1.);
let right=frame.cameraRight;
let up=frame.cameraUp.xyz;
let fallback=normalize(vec3<f32>(off.x,off.y*.94-.342,-off.y*.342-.94));
let d=select(fallback,normalize((right.xyz*off.x+up*off.y)*(2.*right.w)-cross(right.xyz,up)),frame.cameraEye.w>0.);
let sun=normalize(vec3<f32>(-.8,.66,-.45));
let cosine=max(0.,dot(d,sun));
let haze=mix(vec3<f32>(.72,.825,.878),vec3<f32>(1.,.85,.65),pow(cosine,7.));
let blue=mix(haze,{{sky.zenith}},pow(smoothstep(-.08,1.,d.y),.42));
let a=d.xz/(max(.01,d.y)+.04)*.087+vec2<f32>(.42,.22);
let n=textureSampleLevel(input1,linear_sampler,fract(a),0.).r;
let detail=textureSampleLevel(input1,linear_sampler,fract(a*5.1),0.).r;
let coverage=smoothstep(.51,.72,n+.14*detail)*smoothstep(.025,.195,d.y);
let vapor=mix(vec3<f32>(.945,.966,.998),vec3<f32>(1.,.919,.797),pow(cosine,4.));
let sky=mix(blue,vapor,coverage*.91)+vec3<f32>(1.,.88,.62)*(.28*pow(cosine,29.)+.72*smoothstep(.9997,.9999,cosine));
let ridgeUV=vec2<f32>(atan2(d.x,d.z)*.63662,.731);
let peaks=textureSampleLevel(input1,linear_sampler,fract(ridgeUV),0.).r;
let hills=smoothstep(.105,.11,.16*peaks-d.y);
let bottom=mix(vec3<f32>(.425,.559,.614),haze,smoothstep(-.24,.068,d.y));
return vec4<f32>(mix(mix(sky,bottom,hills),layer.rgb,layer.a),1.);
