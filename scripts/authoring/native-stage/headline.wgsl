// An engraved glass strip just in front of the host monitor. The live
// typography is a pair of independently editable layout branches.
let layer = textureSampleLevel(input0,linear_sampler,uv,0.);
@VIEW


let acid = vec3<f32>(.82,1.,.04);
let open = smoothstep(.0,.45,frame.stageLook.z);
if (open>0. && sight.z < -.001) {
  let hit = origin.xy+sight.xy*((.026-origin.z)/sight.z);
  let g = @GLASS;
  let p = (.5+hit/@AXES-g.xy)/g.zw;
  let width = .925;
  let height = select(.243,.195,@TALL);
  let f = (p-vec2<f32>(.0375,.954-height+.044*(1.-open)))/vec2<f32>(width,height);
  let d = abs(f-.5)-.5;
  let edge = max(d.x*4.92,d.y);
  if (edge<.12) {
    let copy = textureSampleLevel(input1,linear_sampler,f*vec2<f32>(1024.,208.)/
      select(vec2<f32>(1920.,1080.),vec2<f32>(1080.,1920.),@TALL),0.);
    let glint = exp(-abs(f.x+.12*f.y-.57-.62*cos(frame.info.z*.83))*13.);
    let seam = exp(-abs(edge+.014)*95.);
    let key = 1.-smoothstep(.006,.012,f.x);
    let film = layer.rgb*.093+.023+@TINT*.069*(1.-f.y)+vec3<f32>(.82,.9,1.)*(.105*glint+.4*seam)+acid*key;
    let face = copy.rgb+(1.-copy.a)*film;
    let backing = layer.rgb*(1.-open*.55*exp(-max(0.,edge)*22.));
    return vec4<f32>(mix(backing,face,open*(1.-smoothstep(-.006,.005,edge))),1.);
  }
}
@PLINTH
