// One folded column becomes a six-line masthead. The long brass rule is
// continuous through all story shots, leaving the host unobstructed.
let n=@SHOT;
let mast= n<.5 || n>4.5;
let opener= n<.5;
let nameplate= abs(n-1.)<.1;
let accent=@ACCENT;
let time=frame.info.z;
let sweep=.5+.5*sin(time*.78+uv.y*2.2);
let px=1./frame.info.xy;
let local=uv.x-select(.034,.051,tall);
let d=abs(uv.y-select(.083,.074,tall));
let src=textureSampleLevel(input0,linear_sampler,uv,0.).rgb;
let y=uv.y;
let x=uv.x;
var rgb=src*(1.-.61*smoothstep(.51,.92,y)-.43*(1.-smoothstep(.02,.28,y)));
let hue=accent*(.84+.26*sweep);
let band=select(.748,.72,tall);
let fade=smoothstep(-px.y,px.y,y-band);
let rule=1.-smoothstep(.00075,.00075+px.y,abs(y-band));
let ink=vec3<f32>(.032,.04,.056);
if (nameplate) {
  let left=select(.042,.045,tall);
  let width=select(.51,.881,tall);
  let box=vec2<f32>(left+width*.5,select(.79,.79,tall));
  let halfsize=vec2<f32>(width*.5,select(.093,.062,tall));
  if(all(abs(uv-box)<halfsize)) {
    rgb=mix(src,ink,.92*frame.params.y);
    if(x<left+.009){rgb=accent;}
  } else {
    rgb=src;
  }
}else{
  if(mast) {
    let line=uv.x+uv.y*.29;
    let bend=sin(time*.59+uv.y*2.6)*.027;
    let fold=select(.432,.318,tall)+.45*(1.-smoothstep(0.,.56,time));
    let seam=fract((line+bend-fold)*5.8);
    let pleat=.74+.23*seam-.19*exp(-19.*seam);
    // Retract the fold quickly so the host stays in the clear.
    let gate=1.-smoothstep(-px.x,px.x,line+bend-fold);
    let paper=mix(ink,hue*pleat,.94);
    rgb=mix(rgb,paper,gate*.92*frame.params.y);
    let ridge=1.-smoothstep(.001,.001+px.x,abs(seam-.953));
    rgb+=vec3<f32>(ridge*.19*gate);
  }
  let foot=mix(ink,hue,select(.035,.71,mast)*(1.-.29*x));
  rgb=mix(rgb,foot,fade*frame.params.y);
  rgb=mix(rgb,vec3<f32>(.99,.97,.89),.35*rule);
  let brand=select(.026,.041,tall);
  if(local>=0. && local<brand && d<select(.021,.013,tall)){
    let f=fract(local*3./brand);
    if(f<.71){rgb=select(hue,vec3<f32>(1.,.99,.94),mast);}
  }
  if(abs(y-select(.114,.104,tall))<px.y&&x>.047&&x<.953){rgb=mix(rgb,vec3<f32>(1.),.27);}
  let column=(x-.057)/.297;
  if(column>0.&&column<3.&&fract(column)<.957&&abs(y-select(.931,.866,tall))<.003){
    rgb=select(vec3<f32>(.30,.32,.34),accent*1.42,abs(floor(column)-n+2.)<.5);
    if(mast){rgb=vec3<f32>(.98,.93,.87)*select(.32,.91,opener&&column<1.||!opener&&column>2.);}
  }
}
let letter=textureSampleLevel(input1,linear_sampler,uv,0.);
return vec4<f32>(letter.rgb+(1.-letter.a)*rgb,1.);
