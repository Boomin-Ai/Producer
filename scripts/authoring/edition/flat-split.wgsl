// Keep each source in a separate, responsive aperture. The empty seat
// becomes a quiet portrait medallion until the incoming texture is ready.
let side=@SIDE;
let raised=@TOP;
let accent=@ACCENT;
let classic=frame.params.z<.001;
let margin=select(frame.params.z,.009,classic);
let compact=select(select(.133,.116,tall),.014,classic||@CLEAN);
let floorY=select(select(select(.95,.907,tall),select(.754,.724,tall),raised),.986,classic||@CLEAN);
let xMin=select(select(.028,.052,tall),.014,classic||@CLEAN);
let w=1.-2.*xMin;
let h=floorY-compact;
let available=vec2<f32>(w,h);
let part=(uv-vec2<f32>(xMin,compact))/available;
let axis=select(part.x,part.y,tall);
let ratio=select(.5,select(.305,.448,tall),side);
let right=axis>=ratio;
let cutoff=select(0.,ratio,right);
let big=select(ratio,1.-ratio,right);
let axisLens=select(vec2<f32>(1.,0.),vec2<f32>(0.,1.),tall);
let anchor=vec2<f32>(xMin,compact)+axisLens*cutoff*available;
let halfMargin=.5*margin*min(frame.info.x,frame.info.y)/frame.info.xy;
let extent=available*mix(vec2<f32>(1.),vec2<f32>(big),axisLens)-2.*halfMargin;
let p=(uv-anchor-halfMargin)/extent-.5;
let b=extent*frame.info.xy;
let dist=abs(p)*b-.5*b+5.;
let edge=length(max(dist,vec2<f32>(0.)))+min(0.,max(dist.x,dist.y))-5.;
let idle=.012+.016*(1.-uv.y);
let wall=vec3<f32>(idle+.014,idle+.013,idle+.01)+.012*accent;
var paint=wall;
if(edge<1.){
  let switched=(!classic&&frame.params.y>.5);
  let guest=right!=switched;
  let size=select(vec2<f32>(textureDimensions(input0)),vec2<f32>(textureDimensions(input1)),guest);
  let width=b.x*size.y/(size.x*b.y);
  let crop=min(vec2<f32>(1.),vec2<f32>(width,1./width));
  let zoom=select(1.,select(frame.params.x,frame.params.w,guest),!classic);
  let sampleUV=p*crop/zoom+.5;
  let frameIn=select(textureSampleLevel(input0,linear_sampler,sampleUV,0.),textureSampleLevel(input1,linear_sampler,sampleUV,0.),guest);
  var rgb=frameIn.rgb;
  if(guest&&classic&&side){
    let fit=p*max(vec2<f32>(1.),vec2<f32>(width,1./width))+.5;
    rgb=select(wall,textureSampleLevel(input1,linear_sampler,fit,0.).rgb,all(abs(fit-.5)<=vec2<f32>(.5)));
  }
  if(frameIn.a<.01){
    let local=p*b/min(b.x,b.y);
    let display=guest&&classic&&side;
    @SEAT
  }
  paint=mix(rgb,wall,smoothstep(-1.,.5,edge));
}
return vec4<f32>(paint,1.);
