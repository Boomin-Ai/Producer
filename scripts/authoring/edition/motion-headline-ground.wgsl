// A wet avenue becomes a panorama. Before the crane cut the ray meets
// either side of the canyon, or its reflection in the pavement.
let style=frame.params;
let t=now*style.z;
let air=shot>=2.;
let lift=smoothstep(2.,3.,shot+progress);
let p=(uv-.5)*aperture;
let q=p+vec2<f32>(.044*sin(t),select(.05,.106-.191*lift,air));
let h=.29-.162*smoothstep(1.,4.8,now);
let curb=h*abs(q.x);
let wet=select(0.,step(curb,q.y),!air);
let grit=fract(52.982*fract(dot(position.xy,vec2<f32>(.06711056,.00583715))));
let ripple=wet*(sin(q.y*661.+t)*.006+(grit-.5)*.033);
let x=q.x+ripple;
let z=max(.054,abs(x));
let y=q.y+wet*(2.*(curb-q.y)+ripple);
let cobalt=select(vec3<f32>(.24,.47,1.),vec3<f32>(.04,.83,.81),style.x>.5);
let amber=select(vec3<f32>(1.,.492,.142),vec3<f32>(1.,.134,.289),style.x>1.5);
let heat=surge.x+energy.x;
let haze=exp(-abs(y)*5.);
let flare=exp(-length(vec2<f32>(x,y))*6.);
let sky=vec3<f32>(.012,.016,.069)+cobalt*(.048+.3*haze)+amber*flare*(.39+.32*heat);

// Distant blocks in the rain, behind the parapets.
let lane=x*21.+t*.28;
let farSeed=fract(73.15*sin(floor(lane)*83.7));
let farY=y+farSeed*.233;
let distant=step(0.,farY)*step(.08,fract(lane));
let motes=step(.82,fract(lane*4.))*step(.77,fract(farY*97.));
let city=mix(sky,sky*.47+amber*motes*(.11+.21*heat),distant);

// Moving facades. Keep the same sill and window scale on the street
// and in the virtual reflection beneath the kerb.
let u=select(sign(x)*(1./z+t*1.17+surge.y*7.),x*6.7+t*.81,air);
let v=select(h-y/z,.45-y*3.14+.229*lift,air);
let id=floor(u);
let seed=fract(sin(87.831*id)*127.132);
let edge=fract(u);
let flank=abs(edge-.42);
let side=step(.42,edge);
let roof=.18+seed*1.04+step(flank,.251)*.129-flank*.266;
let below=roof-v;
let wall=step(.042,edge)*step(0.,below);
let panes=vec2<f32>(u*11.,v*13.);
let grid=fract(panes);
let light=fract(sin(dot(floor(panes),vec2<f32>(73.91,37.73)))*223.1);
let front=abs(length(vec2<f32>(x,v*.17))-surge.z);
let pulse=exp(-front*19.)*heat;
let on=step(.951-.52*pulse-.372*surge.y,light);
let lamp=mix(cobalt,amber,step(.28,seed));
let pane=step(.29,grid.x)*step(.41,grid.y)*on;
let rim=exp(-abs(below)*69.)+exp(-flank*57.);
let tint=cobalt*(.068+.082*side);
let lit=lamp*(pane*(.23+.55*light+pulse)+.077*on+.26*rim);
let fog=select(smoothstep(.047,.297,z),1.,air);
let scene=mix(city,tint+lit,wall*fog);

// Amber lane lines, a broken puddle and fine diagonal streaks.
let paint=exp(-abs(abs(x)*h/max(.01,q.y)-.44)*85.);
let road=scene*(.24+.55*grit)+amber*paint*.49;
let rain=(p+vec2<f32>(p.y*.134,-t*1.37))*vec2<f32>(158.,8.);
let drop=fract(sin(dot(floor(rain),vec2<f32>(51.2,26.7)))*183.39);
let trail=step(.94,drop)*step(.85,fract(rain.x))*fract(rain.y);
let rgb=mix(scene,road,wet)+style.w*(trail*(.19+energy.z*.47)+(grit-.5)*.037);
return vec4<f32>(rgb,1.);
