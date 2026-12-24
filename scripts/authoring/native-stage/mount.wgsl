// The dial is seated in a milled collar. The front of the collar overlaps
// the die. Its bottom ring terminates at the physical deck plane.
let radius = @RADIUS;
let axis = origin-@CENTRE;
let width = @BASE*radius;
let scaleXZ = vec2<f32>(1.,1.98);
let ray = sight.xz*scaleXZ;
let pedestalOffset = axis.xz*scaleXZ;
let a = dot(ray,ray);
let b = dot(pedestalOffset,ray);
let disc = b*b-a*(dot(pedestalOffset,pedestalOffset)-width*width);
if (disc<=0. || b>=0.) {return layer;}
let hit = origin+sight*((-b-sqrt(disc))/max(a,.0001));
let bottom = @GROUND;
let crown = @CENTRE.y-.958*radius;
let cap = length(pedestalOffset+ray*((crown-origin.y)/min(-.0001,sight.y)))/width;
let steel = vec3<f32>(.83,.88,.95);
let gold = vec3<f32>(1.,.779,.493);
let tint = @TINT;
if (hit.y>crown && sight.y<0. && cap<1.) {
  if (layer.a>.5) {return layer;}
  let edge = smoothstep(.73,.95,cap);
  let col = (.017+edge*.16)*steel+gold*exp((cap-1.)*105.);
  return vec4<f32>(col,1.);
}
if (hit.y<bottom || hit.y>crown) {return layer;}
let h = (hit.y-bottom)/max(.001,crown-bottom);
let x = (hit.x-@CENTRE.x)/width;
let strip = abs(x-.29-.08*sin(frame.info.z*.62));
let roll = exp(-strip*9.)*.43+exp(-abs(x+.67)*31.)*.51;
let groove = (.92+.08*cos(154.*x))*(.048+roll);
let trim = exp(-abs(h-.88)*55.)+.74*exp(-abs(h-.135)*58.);
let rim = exp((h-1.)*37.);
let finish = steel*groove+tint*(.05+.27*x*x)*@LIGHT;
let foot = smoothstep(0.,.23,h);
return vec4<f32>(finish*(.15+.85*foot)+gold*trim+steel*rim,1.);
