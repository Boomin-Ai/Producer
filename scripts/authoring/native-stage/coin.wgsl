// Ray through a perspective camera into a finite turned cylinder. Work
// in radius units, z positive toward viewer, local +x along the face.

let time = frame.info.z*frame.params.z;
@VIEW
// Translate into the solid's frame, then rotate the ray into its die.
let delta = (origin-@CENTRE)/@RADIUS;
let yaw = @YAW+.149*sin(time*.57);
let cs = cos(yaw);
let sn = sin(yaw);
let a1 = vec2<f32>(cs,sn);
let a2 = vec2<f32>(-sn,cs);
let dir = vec3<f32>(dot(sight.xz,a1),-sight.y,dot(sight.xz,a2));
let eye = vec3<f32>(dot(delta.xz,a1),-delta.y,dot(delta.xz,a2));
if (dir.z >= -.001 || eye.z <= 0.) {return vec4<f32>(0.);}
let k = -eye.z/dir.z;
let hit = eye+dir*k;
let f = hit.xy;
let rad = length(f);


let steel = vec3<f32>(.85,.90,1.);

let purple = @TINT;
let lime = vec3<f32>(.814,1.,.047);
let strength = frame.params.x*@LIGHT;
if (rad>1.) {
  let v = dir.xy/dir.z;
  let a = dot(v,v);
  let b = dot(v,f);
  let discr = b*b-a*(rad*rad-1.);
  if (b<=0. || discr<0.) { return vec4<f32>(0.); }
  let z = (-b+sqrt(discr))/max(.0001,a);
  if (z < -.176) { return vec4<f32>(0.); }
  let side = f+z*v;
  let rib = cos(194.*atan2(side.y,side.x));
  let glint = exp(-abs(side.y+.31)*9.);
  let groove = .71+.27*rib;
  let color = (steel*(.12+glint*.59)+purple*.34)*groove + lime*exp(-abs(z+.116)*153.)*.76;
  return vec4<f32>(color*strength,1.);
}
// Finite-difference normal on the engraved face, with a rolled edge.
let coord = .5+.5*f;
let die = textureSampleLevel(input0,linear_sampler,coord,0.);
let dx = vec2<f32>(max(.0015,.962/frame.info.y),0.);
let hx = textureSampleLevel(input0,linear_sampler,coord+dx,0.).r-textureSampleLevel(input0,linear_sampler,coord-dx,0.).r;
let hy = textureSampleLevel(input0,linear_sampler,coord+dx.yx,0.).r-textureSampleLevel(input0,linear_sampler,coord-dx.yx,0.).r;
let turned = f*(.155+1.62*smoothstep(.974,.999,rad));
let n = normalize(vec3<f32>(turned-vec2<f32>(hx,hy)*frame.params.y*2.52,1.));
let incoming = normalize(dir);
let bounce = reflect(incoming,n);
let ray = vec2<f32>(dot(bounce.xz,vec2<f32>(cs,-sn)),bounce.y);
// Integrate camera return on the turned metal and moving studio strip lights.
let sampleAt = clamp(.5+vec2<f32>(-.51,.52)*ray,vec2<f32>(.01),vec2<f32>(.99));
let back = textureSampleLevel(input1,linear_sampler,sampleAt*@PROBE,0.).rgb;
let strip = abs(ray.x+.27*ray.y+.27+.374*sin(.63*time));
let key = exp(-abs(ray.y+.415)*6.)+.39*exp(-strip*22.);
let kicker = exp(-abs(ray.x-ray.y*.31-.43)*4.);
let grazing = pow(max(0.,1.-abs(dot(n,incoming))),3.);
let lamp = steel*key + purple*kicker;
let rough = fract(position.x*.39);
let grain = .5+.5*cos(rad*600.+rough);
let base = vec3<f32>(.038,.035,.048) + vec3<f32>(.026*grain);
let emboss = smoothstep(.11,.55,die.r);
let polish = .085+emboss*.68;
let fill = back*(.235+.28*emboss);
var metal = base+(.018+.29*emboss)*steel + strength*(lamp*polish+fill+steel*grazing*.68);
// Contact shadow thrown by the raised type onto the recessed blank.
let shade = textureSampleLevel(input0,linear_sampler,coord-vec2<f32>(.003,.006),0.).g;
metal *= 1.-.62*shade;
let edge = saturate(dot(n,vec3<f32>(-.45,-.73,.51)));
let typeColor = mix(steel,lime,die.b);
let ink = typeColor*(.50+.61*edge+.09*grain+.23*key)+.10*lamp+.075*back;
metal = mix(metal,ink,die.g);
return vec4<f32>(metal,1.);
