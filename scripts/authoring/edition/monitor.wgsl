// Optical coating and adjustable pan. This pass produces a full UV surface,
// independent of the final image aspect so the physical monitor can be re-hung.
let tall=frame.info.y>frame.info.x;
let extent=vec2<f32>(textureDimensions(input0));
let ratio=select(@WIDE,@TALL,tall)*extent.y/extent.x;
let crop=min(vec2<f32>(ratio,1./ratio),vec2<f32>(1.))/max(1.,frame.params.z);
let tex=textureSampleLevel(input0,linear_sampler,crop*uv+(1.-crop)*frame.params.xy,0.);
let edge=min(uv,1.-uv);
let vignette=1.-.23*exp(-min(edge.x,edge.y)*62.);
let gloss=smoothstep(.05,.93,uv.x-uv.y*.33)*.065;
let neck=exp(-abs(uv.x+uv.y*.26-.90-.05*cos(.38*frame.info.z))*22.);
let rgb=mix(tex.rgb,vec3<f32>(.92,.92,1.),(gloss+.045*neck)*frame.params.w);
return vec4<f32>(vignette*rgb,1.);
