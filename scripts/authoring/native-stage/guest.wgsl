// The other aperture shares the host's stepped collar and lens plane.
@VIEW
let wall = textureSampleLevel(input0,linear_sampler,uv,0.);
if (origin.z*sight.z >= 0.) {return wall;}
let ray = sight.xy/sight.z;
let panel = .5+(origin.xy-ray*origin.z)/@AXES;
let g = @GUEST;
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
let x = max(back,y-1.55);
let size = vec2<f32>(textureDimensions(input1));
let ratio = (shape.x*size.y)/(shape.y*size.x);
let crop = min(vec2<f32>(1.),vec2<f32>(ratio,1./ratio));
let raw = textureSampleLevel(input1,linear_sampler,(p-.5)*crop+.5,0.);
// Either a feed or the idle mark fills this display.
let connected = true;
var host = raw.rgb*frame.params.x;

// An empty seat retains its engraved portrait mark while RTC connects.
if (raw.a<.01) {
  let f = local/shape.y;
  let r = length(f);
  let head = length(f+vec2<f32>(0.,.067))-.082;
  let shoulders = length(f-vec2<f32>(0.,.184))-.157;
  let bust = max(r-.188,min(head,shoulders));
  let ring = abs(r-.25);
  let nickel = vec3<f32>(.84,.91,1.)*(.58-f.y);
  let emblem = nickel*(1.-smoothstep(-.006,.004,bust));
  let glow = vec3<f32>(1.,.85,.64)*exp(-ring*115.);
  host = vec3<f32>(.038,.049,.068)+emblem+glow;
}
if (x< -4.) {return vec4<f32>(host,1.);}

@SURROUND
