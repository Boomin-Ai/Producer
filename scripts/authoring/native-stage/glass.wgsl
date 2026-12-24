// The display and its collar are on separate planes. The visible depth
// of the brushed return changes as the camera crosses the opening.
@VIEW
let wall = textureSampleLevel(input0,linear_sampler,uv,0.);
if (wall.a>.5 || origin.z*sight.z >= 0.) {return wall;}
let ray = sight.xy/sight.z;
let panel = .5+(origin.xy-ray*origin.z)/@AXES;
let g = @GLASS;
let shape = g.zw*vec2<f32>(frame.info.x/frame.info.y,1.);
let p = (panel-g.xy)/g.zw;
let local = (p-.5)*shape;
let unit = select(.0064,.00355,@TALL);
let corner = 1.89*unit;
let limits = .5*shape-corner;
let q = abs(local)-limits;
let back = (length(max(q,vec2<f32>(0.)))+min(max(q.x,q.y),0.)-corner)/unit;
let lip = abs(local+ray*vec2<f32>(3.,-3.)*unit)-limits;
let y = (length(max(lip,vec2<f32>(0.)))+min(max(lip.x,lip.y),0.)-corner)/unit;
if (y>8.) {return wall;}
// At grazing angles the near lip occludes a sliver of the screen.
let x = max(back,y-1.55);
let size = vec2<f32>(textureDimensions(input1));
let ratio = (shape.x*size.y)/(shape.y*size.x);
let crop = min(vec2<f32>(1.),vec2<f32>(ratio,1./ratio));
let source = clamp(p-.5,vec2<f32>(-.5),vec2<f32>(.5))*crop/max(1.,frame.controls.x)+.5;
let raw = textureSampleLevel(input1,linear_sampler,source,0.);
let host = raw.rgb*frame.params.x;
let connected = size.x>2. && raw.a>.01;
if (connected && x< -4.) {return vec4<f32>(host,1.);}

// A black seal surrounds the clear glass. The recess catches the screen
// and overhead softbox. The contour facing the stage picks up the tubes.
let pixel = clamp(origin.z*.33,.12,1.5)/(unit*frame.info.y);
let tint = @TINT;
let pearl = vec3<f32>(.84,.91,1.);
let beam = exp(-abs(p.x+.21*p.y-.46-.5*cos(.39*frame.info.z))*11.);
let key = (.16+.54*beam+.15*cos(7.*p.y))*@LIGHT;
let t = saturate(x/max(.15,1.55+x-y));
let returnLight = (.045+.083*t)*raw.rgb+tint*(.055+.107*t*t);
let cheek = returnLight+pearl*(.016+.69*key*t*t+.15*exp(-abs(x-.29)*7.));
let blur = .115+.52*pixel;
let polish = (exp(-abs(y-1.67)/blur)+.74*exp(-abs(y-2.55)/blur))*.144/blur;
let trim = pearl*(.115+.102*cos(5.*y)+polish)*(.48+key);
let champagne = vec3<f32>(1.,.804,.547)*(.47+.7*key)*(1.-smoothstep(.015,.14+pixel,abs(y-2.13)));
let rim = mix(cheek,trim+champagne,smoothstep(1.55-pixel,1.55+pixel,y));
let shade = wall.rgb*(1.-.83*exp(-max(0.,y-2.72)*.52));
let metal = mix(rim,shade,smoothstep(2.72-pixel,2.72+pixel,y));
let surface = select(.062*pearl+.045*tint+.104*beam,host,connected);
let seal = exp(-abs(x)*1.3);
let glass = surface*(1.-seal*.76)+pearl*seal*(.088+.19*beam);
return vec4<f32>(mix(glass,metal,smoothstep(-pixel,pixel,x)),0.);
