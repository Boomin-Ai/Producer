// Finite-area emitter. Integrate the current source in a 13-tap disc;
// clamp the footprint inside the active image. No CPU readback or history.
// Only the top-left eighth of each axis is needed for the rough
// lighting field. All readers sample at texel centers within this tile.
if (max(uv.x,uv.y) >= @PROBE) { return vec4<f32>(0.); }
let d = vec2<f32>(.058,.094);
let p = .15 + (uv/@PROBE)*.70;
let c = textureSampleLevel(input0,linear_sampler,p,0.);
var s = 4.*c;
s += 2.*textureSampleLevel(input0,linear_sampler,p+d*vec2<f32>(1.,0.),0.);
s += 2.*textureSampleLevel(input0,linear_sampler,p+d*vec2<f32>(-1.,0.),0.);
s += 2.*textureSampleLevel(input0,linear_sampler,p+d*vec2<f32>(0.,1.),0.);
s += 2.*textureSampleLevel(input0,linear_sampler,p+d*vec2<f32>(0.,-1.),0.);
s += textureSampleLevel(input0,linear_sampler,p+d*vec2<f32>(1.,1.),0.);
s += textureSampleLevel(input0,linear_sampler,p+d*vec2<f32>(1.,-1.),0.);
s += textureSampleLevel(input0,linear_sampler,p+d*vec2<f32>(-1.,1.),0.);
s += textureSampleLevel(input0,linear_sampler,p+d*vec2<f32>(-1.,-1.),0.);
s += textureSampleLevel(input0,linear_sampler,p+d*vec2<f32>(1.9,.22),0.);
s += textureSampleLevel(input0,linear_sampler,p-d*vec2<f32>(1.9,.22),0.);
s += textureSampleLevel(input0,linear_sampler,p+d*vec2<f32>(-.22,1.65),0.);
s += textureSampleLevel(input0,linear_sampler,p-d*vec2<f32>(-.22,1.65),0.);
let emission = s.rgb*.05;
return vec4<f32>(emission*emission*clamp(frame.params.x,0.,2.),1.);
