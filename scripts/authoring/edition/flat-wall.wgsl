// Translucent layers of mineral glass. Coordinate offsets keep the wandering
// specular ridge in the negative space on both canvases.
let t=frame.info.z*frame.params.z;
let p=(uv-.5)*frame.info.xy/min(frame.info.x,frame.info.y);
let tint=@COLORS;
let highlight=mix(tint,vec3<f32>(1.,.958,.752),.72);
let deep=tint*.105+vec3<f32>(.015,.015,.05);
let path=.51*p.x+.74*p.y+.145*sin(p.x*4.6+1.12+t*.46)+.075*cos(p.y*4.+t*.39);
let rim=abs(path-.093);
let groove=fract(path*7.2+.58);
let fade=smoothstep(-.41,.72,path);
let edge=exp(-rim*24.);
let glass=.21*exp(-groove*7.)+.76*groove*groove;
let window=smoothstep(.021,.88,uv.y)+.21*uv.x;
let y=(p.y-.4)*1.7;
let bounce=exp(-6.*(y*y+p.x*p.x));
let colors=mix(deep,tint,.067+.65*fade+.13*glass);
let rgb=mix(colors,highlight,min(.51,.2*glass*fade+.43*edge+.13*bounce));
let grain=fract(52.982*fract(dot(position.xy,vec2<f32>(.06711056,.00583715))))-.5;
return vec4<f32>(mix(deep,rgb,frame.params.y*window)+grain*.014,1.);
