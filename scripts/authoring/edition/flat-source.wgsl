// Crop in source pixels first. The pad follows the remaining range at any zoom.
let extent=vec2<f32>(textureDimensions(input0));
let ratio=aspect*extent.y/extent.x;
let crop=min(vec2<f32>(ratio,1./ratio),vec2<f32>(1.))/max(1.,frame.params.z);
let raw=textureSampleLevel(input0,linear_sampler,uv*crop+(1.-crop)*frame.params.xy,0.);
var rgb=raw.rgb;
if(raw.a<.01){
  let local=(uv-.5)*frame.info.xy/min(frame.info.x,frame.info.y);
  let accent=vec3<f32>(.07,.23,.92);
  let wall=vec3<f32>(.028,.027,.036);
  let display=false;
  @SEAT
}
return vec4<f32>(rgb,1.);
