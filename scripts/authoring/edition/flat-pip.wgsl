let broad=@BROAD;
let canvas=frame.info.xy;
let base=textureSampleLevel(input0,linear_sampler,uv,0.).rgb;
let size=vec2<f32>(textureDimensions(input1));
if(!broad&&frame.params.w>2.5){return vec4<f32>(base,1.);}
let lengthPx=frame.params.z*min(canvas.x,canvas.y);
let normal=vec2<f32>(lengthPx);
let hero=select(vec2<f32>(.36,.77),vec2<f32>(.84,.5),tall)*canvas;
let box=select(normal,hero,broad);
let safe=vec2<f32>(.033,.045)*canvas;
let center=select(safe+box*.5+frame.params.xy*(canvas-2.*safe-box),select(vec2<f32>(.741,.50),vec2<f32>(.50,.631),tall)*canvas,broad);
let radius=select(select(.5,select(.15,.0,frame.params.w>1.5),frame.params.w>.5),.053,broad)*min(box.x,box.y);
let p=uv*canvas-center;
let q=abs(p)-box*.5+radius;
let d=length(max(q,vec2<f32>(0.)))+min(0.,max(q.x,q.y))-radius;
let border=select(.008,.003,broad)*min(box.x,box.y);
let ratio=box.x*size.y/(size.x*box.y);
let crop=min(vec2<f32>(1.),vec2<f32>(ratio,1./ratio));
let shot=textureSampleLevel(input1,linear_sampler,p/box*crop+.5,0.);
var rgb=shot.rgb;
if(shot.a<.01){
  if(!broad){return vec4<f32>(base,1.);}
  let local=p/min(box.x,box.y);
  let accent=vec3<f32>(.07,.53,.67);
  let wall=base*.29+vec3<f32>(.016);
  let display=false;
  @SEAT
}
let rim=1.-smoothstep(border-.55,border+.55,d);
let shadow=base*(1.-.51*exp(-max(0.,d)*.045));
let bezel=mix(shadow,vec3<f32>(.92,.99,.95),rim*.86);
return vec4<f32>(mix(rgb,bezel,smoothstep(-1.,0.,d)),1.);
