// A night sky in world space. The brightest cloud underbellies catch the city.
let layer=textureSampleLevel(input0,linear_sampler,uv,0.);
if(layer.a>.999){
  let v=uv*(1.-uv);
  let falloff=.88+.12*smoothstep(.0,.048,v.x*v.y);
  let rgb=layer.rgb;
  let film=rgb*rgb*(3.-2.*rgb);
  return vec4<f32>(falloff*mix(rgb,film,.18),1.);
}
let off=(uv-.5)*vec2<f32>(frame.info.x/frame.info.y,-1.);
let right=frame.cameraRight;
let up=frame.cameraUp.xyz;
let fallback=normalize(vec3<f32>(off.x,off.y*.94-.342,-off.y*.342-.94));
let d=select(fallback,normalize((right.xyz*off.x+up*off.y)*(2.*right.w)-cross(right.xyz,up)),frame.cameraEye.w>0.);
let moon=normalize(vec3<f32>(-.65,.335,-.74));
let cosine=max(0.,dot(d,moon));
let haze=mix(vec3<f32>(.24,.20,.31),vec3<f32>(.20,.295,.44),pow(cosine,4.));
let blue=mix(haze,{{sky.zenith}},pow(smoothstep(-.05,.88,d.y),.49));
let a=d.xz/(max(.01,d.y)+.067)*.092+vec2<f32>(.42,.22);
let n=textureSampleLevel(input1,linear_sampler,fract(a),0.).r;
let detail=textureSampleLevel(input1,linear_sampler,fract(a*5.1),0.).r;
let coverage=smoothstep(.43,.75,n+.14*detail)*smoothstep(.025,.195,d.y);
let vapor=mix(vec3<f32>(.235,.174,.231),vec3<f32>(.13,.205,.327),pow(cosine,4.));
let glow=.13*pow(cosine,17.)+.22*pow(cosine,360.)+.85*smoothstep(.99991,.99994,cosine);
let sky=mix(blue,vapor,coverage*.63)+vec3<f32>(.72,.89,1.)*glow*(1.-coverage*.64);
return vec4<f32>(mix(sky,layer.rgb,layer.a),1.);
