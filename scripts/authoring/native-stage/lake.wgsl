// World-space water plane. One pass supplies the texture to both the lake
// material and its moving specular lobe. Dimensions are in metres.
let p=(uv-.5)*vec2<f32>(826.,735.)+vec2<f32>(0.,-582.5);
let t=frame.info.z;
let wind=vec2<f32>(.017,.032)*t;
let a=textureSampleLevel(input0,linear_sampler,fract(p*vec2<f32>(.007,.013)+wind*.1),0.).r;
let b=textureSampleLevel(input0,linear_sampler,fract(p*vec2<f32>(.017,.073)+.11*a-wind),0.).r;
let c=textureSampleLevel(input0,linear_sampler,fract(p.yx*vec2<f32>(.033,.027)-.13*a+wind),0.).r;
let v=normalize(select(vec3<f32>(0.,348.,808.),frame.cameraEye.xyz,frame.cameraEye.w>0.)-vec3<f32>(p.x,55.,p.y));
let n=normalize(vec3<f32>(.16*(c-.5),1.,.21*(b-.5)+.025*sin(1.4*p.y+.25*p.x+t)));
let reflected=reflect(-v,n);
let f=pow(1.-clamp(dot(v,n),0.,1.),3.);
let glint=pow(max(0.,dot(reflected,normalize(vec3<f32>(-.8,.66,-.45)))),96.);
let wave=.54*a+.46*c;
let deep=mix(vec3<f32>(.004,.136,.23),vec3<f32>(.068,.535,.531),wave);
let shore=length((p+vec2<f32>(0.,585.))/vec2<f32>(343.,313.));
let lagoon=mix(deep,vec3<f32>(.089,.675,.574),smoothstep(.71,1.1,shore+a*.12));
let reflection=mix(vec3<f32>(.088,.235,.302),vec3<f32>(.66,.81,.87),smoothstep(.17,.58,reflected.y+.27*wave));
let r=length(p+vec2<f32>(0.,650.));
let wake=smoothstep(.65,1.,sin(2.4*r-1.7*t+2.5*c))*(1.-smoothstep(48.,66.,r));
let shade=mix(.45,1.,smoothstep(46.,54.,r+3.*wave));
let action=1.-smoothstep(0.,7.,abs(r-47.-max(0.,t-18.17)*30.));
let rgb=mix(lagoon,reflection,.17+.51*f)*shade+.44*glint+.10*(b-.46)+.14*wake+.18*action*step(18.17,t);
return vec4<f32>(rgb,1.);
