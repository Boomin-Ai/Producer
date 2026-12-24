// Pure render/1 optics. Distances in the cross section are in half-widths.
// No texture access or history. One invocation per helper per fragment.
struct Flute {
    lane: f32,
    x: f32,
    z: f32,
    coverage: f32,
}

// Intersect a periodic bank of half-ellipses on the local tangent plane.
// u is where the ray meets the backing. Projected silhouettes can overlap:
// choose the nearest one in the direction of the eye before solving for z.
fn opticFlute(u: f32, slope: f32, depth: f32, pixel: f32) -> Flute {
    let width = .435;
    let k = slope*depth;
    let den = 1.+k*k;
    let radius = sqrt(den);
    let lane = floor(u-sign(k)*max(0.,width*radius-.5));
    let q = (u-lane-.5)/width;
    let h = sqrt(max(0., den-q*q));
    let x = clamp((q-k*h)/den,-1.,1.);
    let z = max(0.,(q*k+h)/den);
    let margin = min(radius-abs(q),select(radius,1.-abs(q),k*q<0.));
    let aa = max(.0001,pixel*1.12);
    return Flute(lane,x,z,smoothstep(-aa,aa,margin));
}

// Follow a transmitted ray through the crystal to a recessed opal emitter.
// Its two bright shoulders and a reflected return sit behind a clear shell.
fn opticGuide(x: f32, z: f32, slope: f32, depth: f32, pixel: f32, focus: f32, height: f32) -> vec3<f32> {
    let axis = normalize(vec2<f32>(depth*x,z));
    let incoming = normalize(vec2<f32>(slope,-1.));
    let ray = refract(incoming,axis,1./1.516);
    let shift = ray.x*(depth*z+.11)/max(.04,-ray.y);
    let exitX = abs(x+shift);
    let spread = .048+.046*focus;
    let width = spread+pixel*.38;
    let core = exp(-exitX*exitX/(width*width))*spread/width;
    let opal = exp(-exitX*exitX/(.087+spread*spread));
    let edge = abs(exitX-.455);
    let caustic = exp(-edge/(.019+.54*pixel))/(1.+pixel*25.);
    let inner = exp(-abs(exitX-.75)*14.);
    let dispersion = clamp(shift*3.,-1.,1.)*sign(x+shift);
    let fire = mix(vec3<f32>(1.,.61,.27),vec3<f32>(.36,.74,1.),.5+dispersion*.5);
    // A fine diffuser behind the surface, seen through the refracted ray.
    // Fade the milling and the optical return below their Nyquist limits.
    let contact = max(0.,height-.26);
    let visibility = 1.-smoothstep(.004,.039,pixel);
    let dots = abs(fract((contact+.03*shift)*11.)-.5);
    let relief = 1.-visibility*.115*smoothstep(.27,.48,dots);
    let halo = exp(-contact*3.7);
    let band = exp(-abs(contact-.054)*37.)+.42*exp(-abs(contact-.14)*64.);
    let shoulder = exp(-abs(exitX-.22)/(.012+.48*pixel))/(1.+31.*pixel);
    let mirror = exp(-abs(z-.49)/(.017+.65*pixel))/(1.+29.*pixel);
    let beam = (3.1*core+.31*opal)*relief+.11*inner+shoulder*.73;
    // Bright, thin second surface where the core ends inside the sleeve.
    let torus = abs(contact-.031-.047*(1.-z));
    let seal = exp(-torus/(.004+pixel*.48))/(1.+87.*pixel);
    return vec3<f32>(beam*(.83+halo)+band*.64+mirror*1.45)+fire*(caustic*1.18+seal*2.5);
}

// Analytic strip lights and an overhead softbox reflected by the interface.
// The projected pixel footprint widens small highlights, conserving energy.
fn opticReflection(ray: vec3<f32>, normal: vec3<f32>, pixel: f32, spill: vec3<f32>, height: f32) -> vec3<f32> {
    let v = reflect(ray,normal);
    let eta = clamp(1.+dot(ray,normal),0.,1.);
    let fresnel = .042+.958*eta*eta*eta*eta*eta;
    let blur = min(pixel*2.2,.23);
    let card = abs(v.x*.89+v.z*.456-.06*v.y);
    let strip = exp(-card/(.014+blur))*(.014/(.014+blur));
    let cooler = vec3<f32>(.75,.89,1.);
    let warm = vec3<f32>(1.,.86,.69);
    let box = abs(v.x*.65-v.z*.76+.09*v.y);
    let key = 1.-smoothstep(.046,.09+blur,box);
    let edge = exp(-abs(box-.115)/(.009+blur))*(.009/(.009+blur));
    let overhead = 1.-smoothstep(.02,.20,abs(v.y+.29+.11*v.x));
    let halo = .75*exp(-card*9.)+.48*exp(-box*7.);
    let room = .024+.34*halo+.51*overhead+3.*max(0.,v.z)*spill*spill;
    let window = cooler*(key*4.+edge*13.)+warm*strip*65.;
    // Two dark flags break up the softbox. The return on the interior
    // interface is a displaced, weaker copy of the specular highlight.
    let mask = .13+.87*smoothstep(-.015,.035,v.y+.35+.31*v.x);
    let r = abs(v.x*.89+v.z*.456-.06*v.y-.092);
    let ghost = exp(-r/(.009+blur))*.009/(.009+blur);
    let bounce = abs(v.y+.155+v.x*.16+.12*height);
    let rail = exp(-bounce/(.005+pixel))*.005/(.005+pixel);
    let sparkle = exp(-abs(height-.35)*13.);
    let boxEdge = exp(-abs(card-.035)/(.005+blur))*.005/(.005+blur);
    let lamps = window*(.24+.75*overhead)*mask+cooler*(ghost*11.+rail*12.+boxEdge*10.);
    // Reflected ceiling baffles. Only resolve their narrow gaps when
    // viewed close up. Keep the grazing rim free of a screen-space pattern.
    let baffle = abs(v.x+.18*v.y-.33*v.z);
    let frame = 1.-smoothstep(.035,.038+blur,baffle);
    let top = 1.-smoothstep(.16,.17+blur,abs(v.y+.13));
    let seam = abs(fract((v.y+.36)*19.)-.5);
    let grid = smoothstep(.018,.045+blur,seam);
    let softbox = (frame*grid*top)*(.42+.58*overhead);
    return fresnel*room+min(.23,fresnel)*(lamps*(1.+4.*sparkle)+softbox*cooler*6.);
}

// Contoured collar at each end. Local height is measured in rod diameters.
fn opticSocket(x: f32, height: f32, pixel: f32, light: vec3<f32>) -> vec3<f32> {
    let t = clamp(height*1.62,0.,.42);
    let edge = min(t,.42-t);
    let bevel = smoothstep(.0,.056,edge);
    let polished = x+.13*(1.-bevel)*sign(.2-t);
    let sheen = exp(-abs(polished+.44)*8.)+.77*exp(-abs(polished-.71)*14.);
    let cut = abs(t-.31);
    let lip = exp(-abs(edge-.026)/(.009+.39*pixel));
    let groove = smoothstep(.003,.015+pixel*.31,cut);
    let steel = vec3<f32>(.78,.87,1.)*(.003+.21*sheen+lip*.90);
    let gold = vec3<f32>(1.,.84,.62)*exp(-abs(t-.271)/(.012+.26*pixel));
    // Diamond knurl on a smoked titanium ferrule. Isolate high-frequency
    // machining to the collar and fade it out on distant fittings.
    let magnified = 1.-smoothstep(.001,.014,pixel);
    let brushed = sin(462.*t+6.*polished)*magnified;
    let pitch = vec2<f32>(x*21.,t*8.);
    let grooves = abs(fract(pitch.xx+vec2<f32>(pitch.y,-pitch.y))-.5);
    let knurl = smoothstep(.075,.13,min(grooves.x,grooves.y));
    let belt = smoothstep(.058,.072,t)*(1.-smoothstep(.184,.19,t));
    let texture = mix(1.,.10+1.23*knurl,magnified*belt);
    let cutLine = exp(-abs(t-.12)/(.005+.33*pixel));
    let black = smoothstep(.008,.021,abs(t-.205));
    let metal = texture*steel*(.05+.95*groove)*(.13+.87*black)*(1.+.095*brushed);
    let glint = exp(-abs(polished+.38)/(.014+pixel))/(1.+34.*pixel);
    return metal+gold*(.19+3.*sheen)+light*(.015+.37*exp(-edge*21.))
        +vec3<f32>(.83,.94,1.)*(glint*.73+cutLine*sheen*.14);
}
