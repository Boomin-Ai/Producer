// A placeholder only for vacant camera seats. The blank frame remains black
// if the actual connected source is deliberately sending black.
let r=length(local);
let head=length(local+vec2<f32>(0.,.052))-.056;
let body=length(local-vec2<f32>(0.,.133))-.113;
let cut=max(r-.146,min(head,body));
let ring=1.-smoothstep(.0004,.002,abs(r-.18-.004*cos(frame.info.z*1.6)));
let glow=exp(-r*3.);
let pin=length(fract(local*34.)-.5);
let dotGrid=(1.-smoothstep(.018,.104,pin))*smoothstep(.19,.35,r);
let shine=.5+.5*sin(frame.info.z*1.23+local.x*7.+local.y*4.);
let tint=mix(vec3<f32>(.19,.28,.43),accent,.35);
rgb=wall+tint*(.062+.44*glow+.13*dotGrid+.44*shine*ring);
if(display){
  // A vacant screen share has a display glyph, distinct from a guest seat.
  let icon=abs(local)-vec2<f32>(.117,.073);
  let outline=length(max(icon+.012,vec2<f32>(0.)))+min(0.,max(icon.x,icon.y)+.012)-.012;
  let stand=max(abs(local.x)-.054,abs(local.y-.101));
  rgb+=vec3<f32>(.69)*(1.-smoothstep(.003,.006,min(abs(outline),stand)));
}else{
  rgb+=vec3<f32>(.61)*(1.-smoothstep(-.002,.002,cut));
}
