let wallpaper=textureSampleLevel(input0,linear_sampler,uv,0.).rgb;
let size=vec2<f32>(textureDimensions(input1));
// The native fallback texture is transparent. Keep whole-frame detection
// independent of the current pixel, so a partly transparent slide is safe.
let empty=all(size<=vec2<f32>(1.))&&textureSampleLevel(input1,linear_sampler,vec2<f32>(.5),0.).a<.01;
let imageRatio=select(size.x/max(size.y,1.),16./9.,empty);
let isDetail=@DETAIL;
let inset=frame.params.w;
let wide=1.-2.*inset;
let h=select(select(.74,.445,tall)-.48*inset,1.-2.*inset,@CLEAN);
let box=vec2<f32>(wide,h);
let center=vec2<f32>(.5,select(select(.458,.324,tall),.5,@CLEAN));
let extent=select(min(box,vec2<f32>(box.y*imageRatio/aspect,box.x*aspect/imageRatio)),box,isDetail);
let p=(uv-center)/extent;
let pixels=(uv-center)*frame.info.xy;
let a=extent*frame.info.xy;
let radius=min(.07*a.y,22.*frame.info.x/1920.);
let q=abs(pixels)-.5*a+radius;
let d=length(max(q,vec2<f32>(0.)))+min(0.,max(q.x,q.y))-radius;
let outside=wallpaper*(1.-.56*exp(-max(0.,d)*.025));
let z=select(1.,1.54,isDetail)*max(1.,frame.params.z);
let ratio=extent.x*aspect/(extent.y*imageRatio);
let view=min(vec2<f32>(1.),vec2<f32>(ratio,1./ratio))/z;
let tex=(p+.5)*view+(1.-view)*frame.params.xy;
let shot=textureSampleLevel(input1,linear_sampler,tex,0.);
var content=shot.rgb;
if(empty&&d<1.){
  // A native demonstration slide keeps framing, focus and magnification
  // editable before a screen is connected. All coordinates are source UV.
  let clock=frame.info.z;
  let sun=vec2<f32>(.57,.423);
  let ray=(tex-sun)*vec2<f32>(imageRatio,1.);
  let r=length(ray);
  let light=vec3<f32>(1.,.819,.501);
  let sky=mix(vec3<f32>(.041,.193,.318),vec3<f32>(1.,.693,.404),smoothstep(-.15,.67,tex.y));
  let disc=1.-smoothstep(.104,.107,r);
  content=mix(sky+light*.27*exp(-r*5.),vec3<f32>(1.,.968,.813),disc);
  let x=tex.x;
  let y=tex.y;
  let ridge=.43+.097*sin(x*5.3-.93)+.021*sin(x*18.)+.011*sin(x*37.);
  let hill=.614+.084*cos(x*4.2-.23)+.074*sin(x*8.1-.47);
  let front=.743+.178*sin(x*5.24+.24)+.021*cos(x*13.9);
  content=mix(content,mix(vec3<f32>(.19,.23,.369),vec3<f32>(.735,.46,.377),exp(-r*2.7)),smoothstep(ridge-.002,ridge+.002,y));
  content=mix(content,vec3<f32>(.105,.209,.264)+vec3<f32>(.083,.117,.139)*x,smoothstep(hill-.002,hill+.002,y));
  if(y>.672){
    let wave=sin(y*433.+sin(x*45.-clock*.7)*2.4+clock*.9);
    let gloss=exp(-abs(x-sun.x)*18.)*(.29+.24*wave);
    content=mix(vec3<f32>(.113,.366,.423),vec3<f32>(.869,.593,.413),exp(-abs(x-sun.x)*3.8))+light*gloss;
  }
  content=mix(content,vec3<f32>(.025,.079,.123),smoothstep(front-.002,front+.002,y));
  let grain=fract(52.982*fract(dot(position.xy,vec2<f32>(.06711056,.00583715))))-.5;
  content+=vec3<f32>(grain*.018);
}
let border=.24*(1.-smoothstep(.25,1.5,abs(d)));
let rgb=mix(content,outside,smoothstep(-1.,.3,d))+border;
return vec4<f32>(rgb,1.);
