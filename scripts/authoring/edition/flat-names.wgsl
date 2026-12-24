let swapped=frame.params.x>.5;
var coords=uv;
if(swapped&&uv.y>.2){
  if(tall){coords.y=uv.y+select(-.43,.43,uv.y<.55);}
  else{coords.x=uv.x+select(-.489,.489,uv.x<.5);}
}
let ink=textureSampleLevel(input1,linear_sampler,coords,0.);
return vec4<f32>(ink.rgb+(1.-ink.a)*textureSampleLevel(input0,linear_sampler,uv,0.).rgb,1.);
