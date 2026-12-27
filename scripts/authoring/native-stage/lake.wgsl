// World-space water plane. One pass supplies the texture to both the lake
// material and its moving specular lobe. Dimensions are in metres.
let p=(uv-.5)*vec2<f32>(826.,735.)+vec2<f32>(0.,-582.5);
let t=frame.info.z;
let wind=vec2<f32>(.017,.032)*t;
let a=textureSampleLevel(input0,linear_sampler,fract(p*vec2<f32>(.007,.013)+wind*.1),0.).r;
let b=textureSampleLevel(input0,linear_sampler,fract(p*vec2<f32>(.017,.073)+.11*a-wind),0.).r;
let c=textureSampleLevel(input0,linear_sampler,fract(p.yx*vec2<f32>(.033,.027)-.13*a+wind),0.).r;
let v=normalize(select(vec3<f32>(0.,348.,808.),frame.cameraEye.xyz,frame.cameraEye.w>0.)-vec3<f32>(p.x,55.,p.y));
let n=normalize(vec3<f32>(.075*(c-.5),1.,.095*(b-.5)+.011*sin(1.4*p.y+.25*p.x+t+8.*a)));
let reflected=reflect(-v,n);
let f=pow(1.-clamp(dot(v,n),0.,1.),3.);
let glint=pow(max(0.,dot(reflected,normalize(vec3<f32>(-.8,.66,-.45)))),96.);
let wave=.54*a+.46*c;
let deep=mix(vec3<f32>(.009,.081,.114),vec3<f32>(.026,.26,.29),wave);
let shore=textureSampleLevel(input0,linear_sampler,uv,0.).g;
let lagoon=mix(vec3<f32>(.22,.35,.30),deep,smoothstep(.02,.7,shore));
// Approximate the distant ridge from the lake centre, correcting for
// distance along the reflected ray as the camera crosses the surface.
let dir=reflected.xz/max(length(reflected.xz),.0001);
let az=.5+atan2(dir.x,dir.y)*.1585332;
let crest=textureSampleLevel(input0,linear_sampler,vec2<f32>(az,.25),0.).b;
let range=textureSampleLevel(input0,linear_sampler,vec2<f32>(az,.75),0.).b*2000.;
let dy=crest*range*inverseSqrt(max(.001,1.-crest*crest));
let dx=max(65.,range-dot(p+vec2<f32>(0.,585.),dir));
let edge=dy/length(vec2<f32>(dx,dy));
let ridge=1.-smoothstep(edge-.075,edge+.075,reflected.y);
let sky=mix(vec3<f32>(.67,.82,.91),vec3<f32>(.11,.4,.71),smoothstep(.04,.84,reflected.y));
let reflection=mix(sky,vec3<f32>(.035,.102,.123)+.095*wave,ridge);
let r=length(p+vec2<f32>(0.,650.));
let wake=smoothstep(.65,1.,sin(2.4*r-1.7*t+2.5*c))*(1.-smoothstep(48.,66.,r));
let shade=mix(.45,1.,smoothstep(46.,54.,r+3.*wave));
let action=1.-smoothstep(0.,7.,abs(r-47.-max(0.,t-18.17)*30.));
let rgb=mix(lagoon,reflection,.17+.51*f)*shade+.44*glint*(1.-ridge)+.036*(b-.46)+.018*wake+.18*action*step(18.17,t);
return vec4<f32>(rgb,1.);
