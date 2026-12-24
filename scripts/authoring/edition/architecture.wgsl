// This pass only finishes the combined geometry buffer. All visible features
// and self-occlusion come from the meshes, in both output cameras.
let src=textureSampleLevel(input0,linear_sampler,uv,0.).rgb;
let px=vec2<f32>(3.75)/frame.info.xy;
let x=vec2<f32>(px.x,0.);
let y=vec2<f32>(0.,px.y);
let halo=(textureSampleLevel(input0,linear_sampler,uv+x,0.).rgb+
          textureSampleLevel(input0,linear_sampler,uv-x,0.).rgb+
          textureSampleLevel(input0,linear_sampler,uv+y,0.).rgb+
          textureSampleLevel(input0,linear_sampler,uv-y,0.).rgb)*.25;
let wash=frame.params.z*smoothstep(.0,.86,1.-uv.y)*.105;
let warm=frame.params.w-.5;
let tint=vec3<f32>(1.+warm*.39,1.,1.-warm*.56);
let gain=frame.params.x*(1.+wash)*(1.-.41*dot(uv-.5,uv-.5));
let c=max(vec3<f32>(0.),(src+max(halo-.52,vec3<f32>(0.))*frame.params.y*.44)*tint*gain);
let shoulder=max(c-.72,vec3<f32>(0.));
let film=min(c,vec3<f32>(.72))+shoulder/(1.+shoulder*1.24);
let grade=max((film-.31)*1.095+.306,vec3<f32>(.006,.007,.012));
return vec4<f32>(grade,1.);
