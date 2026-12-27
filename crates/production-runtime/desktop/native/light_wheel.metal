// A stateless contact-light effect. Both passes evaluate the timeline time, in
// seconds, independently. Neither frame history nor a fixed render size is used.
#include <metal_stdlib>
using namespace metal;

struct Params {
    float time, width, height, radius;
    float tube, speed, red, green;
    float blue, intensity, particles, spray;
    float shore, sand, waves, wake;
    float reflection, sky, fog, exposure;
    float yaw, elevation, distance, zoom;
    float panX, panY, sway, glow;
    float path, roll, grain, quality;
    float travel; // CPU-integrated path displacement in metres at the frame midpoint
    float flight, lateral, lift, forward, turn, tilt, lens;
    float weather, machine, stage, altitude, scale, tide;
};
static_assert(sizeof(Params) == 184, "expected 46 packed float controls");

namespace wheel {
using V = float3;
using P = float2;

float hash(P p) {
    V a = fract(p.xyx * V(.1031, .103, .0973));
    a += dot(a, a.yzx + 33.33);
    return fract((a.x + a.y) * a.z);
}

uint h32(uint n) {
    n ^= n >> 16; n *= 0x7feb352du;
    n ^= n >> 15; n *= 0x846ca68bu;
    return n ^ (n >> 16);
}
float h(uint n) { return float(h32(n)) / 4294967296.; }

float noise(P xy) {
    P f = fract(xy), i = floor(xy);
    f = f*f*(3.-2.*f);
    return mix(mix(hash(i), hash(i + P(1, 0)), f.x),
               mix(hash(i + P(0, 1)), hash(i + 1.), f.x), f.y);
}

float fbm(P p) {
    float v = .52 * noise(p);
    p = P(p.x+p.y, p.x-p.y) * 1.46;
    v += .26 * noise(p);
    p = P(p.x+p.y, p.x-p.y) * 1.46;
    v += .14 * noise(p);
    p = P(p.x+p.y, p.x-p.y) * 1.46;
    return v + .08 * noise(p);
}

float zed(float x, float path) { return path * (.43*sin(x*.49) + .20*sin(x*.88)); }
float slope(float x, float path) { return path * (.2107*cos(x*.49) + .176*cos(x*.88)); }
float shore(P p, float edge) {
    float dist = p.x - edge;
    if (abs(dist) > 1.5) return dist;
    return dist + .65*sin(p.y*2) + .5*noise(p*2);
}

struct Camera {
    V eye, front, right, up;
    P center;
    float focus, focal;
};

Camera shot(constant Params& s) {
    float t = s.time, x = s.travel;
    V contact = V(x, max(s.radius,.02), zed(x,s.path));
    float az = s.yaw + .26 + s.sway * (-.59*sin(t*.54)
              - .78*smoothstep(8.f,12.f,t) + .99*smoothstep(13.5f,18.f,t));
    float dist = max(.1f,s.distance) * (3.42 + s.sway * (.71*sin(t*1.05)
               + 1.13*smoothstep(9.f,11.5f,t) + .40*smoothstep(16.f,19.f,t)));
    float height = .27 + s.sway * (.25*cos(.8*t) + .83*smoothstep(8.f,12.f,t)
                 - .95*smoothstep(12.f,16.f,t));
    V eye = contact + dist * V(sin(az), height*.49 + s.elevation, cos(az));
    eye.y = max(eye.y,.05);
    // Preserve the vertical angle of view on wide outputs. On narrow ones
    // follow the ring more tightly to leave space for its trajectory.
    P size = P(s.width,s.height);
    float wide = smoothstep(.55f,1.48f,size.x/size.y);
    V target = contact + V((-.58 + .23*cos(t*.79)) * mix(.28f,1.f,wide),
                           -.06 - .14*smoothstep(5.f,8.f,t),0);
    if (s.machine>0.) {
        float k=s.stage;
        float high=.59+.34*smoothstep(0.f,1.f,k)-.26*smoothstep(1.f,2.f,k)
                  +1.38*smoothstep(4.f,5.f,k);
        float span=2.65+.99*smoothstep(0.f,1.f,k)+2.98*smoothstep(4.f,5.f,k)
                  +2.33*(1.-smoothstep(.0f,1.f,abs(k-3.)));
        target=V(x,s.altitude+s.scale*high,0);
        float angle=s.yaw+.87+s.sway*.21*sin(t*.49);
        float unfold=smoothstep(0.f,.8f,k)*(1.-smoothstep(4.f,5.f,k));
        dist=s.scale*s.distance*span*mix(1.09f+unfold*.28f+.24f*(1.-smoothstep(.0f,.7f,abs(k-3.))),.98f,wide);
        eye=target+dist*V(sin(angle),.12+s.elevation+s.sway*.09*sin(.6*t),cos(angle));
        eye.y=max(.042f,eye.y);
    }
    V front = normalize(target-eye), right = normalize(cross(front,V(0,1,0)));
    float focal = min(size.x*1.40,size.y*(940.f/680.f)) * max(.05f,s.zoom);
    // Dolly poses are the base rig. A piloted pose is a local translation
    // followed by pan/tilt. A zero pose exactly reproduces the base take.
    if(s.flight>0.) {
        V up=cross(right,front);
        eye+=s.flight*(right*s.lateral+up*s.lift+front*s.forward);
        eye.y=max(.025f,eye.y);
        float yaw=s.turn*s.flight, pitch=clamp(s.tilt*s.flight,-1.56f,1.56f);
        V horizon=front*cos(yaw)+right*sin(yaw);
        right=right*cos(yaw)-front*sin(yaw);
        front=horizon*cos(pitch)+up*sin(pitch);
        focal*=mix(1.f,s.lens,s.flight);
        dist=max(.12f,length(target-eye));
    }
    return {eye,front,right,cross(right,front),size*(.5+P(s.panX,s.panY)),dist,focal};
}

P project(Camera c, V delta) {
    return c.center + c.focal * P(dot(delta,c.right),-dot(delta,c.up)) / dot(delta,c.front);
}

// Reconstruct each flying grain or droplet from a stable birth id. Reducing
// particle density thins the population without changing the surviving paths.
[[host_name("particles")]] kernel void particles(device atomic_uint* sparks [[buffer(1)]],
                      constant Params& s [[buffer(2)]],
                      uint n [[thread_position_in_grid]]) {
    if (n >= 20480 || s.particles <= 0) return;
    float t = s.time;
    uint id = uint((t+4)*14300) - n;
    uint k = h32(id);
    if (h(k+6) >= s.particles) return;
    float born = float(id)/14300.-4., age = t-born;
    if (age >= 1.1) return;
    float x = s.travel - age*s.speed;
    V start = V(x,.012,zed(x,s.path));
    float wet = smoothstep(-.3f,.3f,shore(start.xz,s.shore));
    float a = h(k), b = h(k+1), c = h(k+2), d = h(k+3), e = h(k+4), f = h(k+5);
    float rise = (.18 + 3.85*a*a)*(.78+.22*sin(x*12.))*(.8+.2*wet);
    float grav = mix(6.3f,9.81f,wet);
    V vel = V(.45-2.5*b+(wet*1.45),rise,(c-.5)*(.7+3.7*wet)*(.45+.7*a))*s.spray;
    if(s.machine>0.) {
        start.y+=s.tide;
        start.z=(b>.5 ? .55 : -.55)*s.scale;
        if(wet>.5) {
            start.z+=.5*(c-.5);
            start.x+=.68*(d-.5);
            vel.z+=(c-.5)*1.72;
        }
        start.x-=.43*s.scale;
        vel.x=-abs(vel.x);
        vel.y*=.64;
    }
    V pos = start + vel*age;
    pos.y -= .5*age*age*grav;
    if (pos.y < (s.machine>0. ? s.tide : 0.)) return;

    Camera cam = shot(s);
    V r = pos-cam.eye;
    float dep = dot(r,cam.front);
    if (dep < .065) return;
    P p = project(cam,r);
    float hot = float(e>.925);
    float size = mix(.63+1.1*f,.86+1.8*d,wet)+abs(dep-cam.focus)*.38;
    float nearLens = smoothstep(.3f,1.f,1.f/dep);
    size *= 1.+nearLens*min(6.f,1.4/dep);
    bool fog = f>.75 && hot==0 && wet<.6;
    // Filter only the soft, low-energy dry dust; keep all hot sparks
    // and droplets. Stable sampling leaves the expected light unchanged.
    if (fog && h(k+7)>.25) return;
    float scale = clamp(cam.focal/940.f,.25f,2.5f);
    size = max(.42f,(fog ? 11.+d*15. : size)*scale);
    float brightness = mix(.049f,.195f,wet)+hot*(.45+5.3*d*d);
    brightness *= fog ? 1.28 : 1.;
    float fade = 1.-saturate(age/1.1);
    brightness *= fade*fade*(.45f+.55f*abs(sin(28.*age+e*43.)));
    brightness *= mix(1.f,1.7f,smoothstep(.4f,1.f,wet));
    brightness *= smoothstep(.065f,.24f,dep);
    size=min(size,56.f);
    int radius = int(ceil(size+hot*3*scale));
    int2 center = int2(floor(p));
    int2 lo = max(int2(0),center-radius);
    int2 hi = min(int2(s.width,s.height)-1,center+radius);
    if (any(lo > hi)) return;
    V st = vel - V(s.speed,grav*age,0);
    P stretch = normalize(project(cam,r+st*.005)-p+P(.001,0));
    float power = -2.5/(size*size), trail = -.19/(scale*scale);
    for (int j=lo.y; j<=hi.y; ++j) {
        int ix = j*int(s.width);
        for (int i=lo.x; i<=hi.x; ++i) {
            P q = P(i,j)+.5-p;
            float acc = dot(q,stretch);
            float m = dot(q,q)-hot*.81*acc*acc;
            float val = brightness*exp(power*m) + .042*hot*brightness*exp(trail*dot(q,q));
            if (nearLens>0. && wet>.5 && !fog) {
                float rr=dot(q,q)/(size*size);
                val+=brightness*nearLens*exp(-55.*(rr-.58)*(rr-.58))*(.6-.5*q.y/size);
            }
            if (val>1e-5) atomic_fetch_add_explicit(sparks+ix+i,uint(val*100000.),memory_order_relaxed);
        }
    }
}

// The angular sky is visible above the horizon and in reflected directions.
V environment(P p) {
    float y = p.y;
    float sunset = exp(-abs(p.x+.16)*3.);
    V top = V(.004,.015,.033), bottom = V(.16,.39,.62) + sunset*V(.88,.38,.11);
    V col = mix(top,bottom,exp(-y*8.));
    float cloud = fbm(p*P(5,38)+8.);
    col *= .63+.55*cloud;
    // Each octave is bounded. Reject mountain ranges above their peak.
    for (int i=0; i<3; ++i) {
        if (y>.182-.030*i) break;
        float miles = float(i)*8.2;
        float m = fbm(P(5.*p.x,miles))*.151-.030*i;
        if (y > m+.031) continue;
        m += .023*fbm(P(41.*p.x,miles+4.)) + .006*fbm(P(167.*p.x,miles+2.));
        if (y > m+.0015) continue;
        float relief = .92+.33*fbm(P(p.x*58.+y*17.,12.*y+miles));
        float snow = powr(smoothstep(.064f,.144f,m),1.8f)*smoothstep(m-.036,m+.009,y+.066*(relief-1.));
        float shelf = smoothstep(.96f,1.186f,relief+.04*noise(p*330));
        V glint = V(.10,.146,.18)*snow*(.012+.77*shelf);
        col = mix(col,V(.058,.105,.177)*powr(.44f,float(i))*(.51+.51*relief-.18*shelf)+glint,1.-smoothstep(m-.0015,m+.0015,y));
    }
    return col;
}

// Cached per Metal device. RGB holds a square-root encoded HDR sky,
// laid out densely near the horizon. The fourth channel stores lattice
// values for smoothly interpolated, tiled noise in the two surface shaders.
[[host_name("atlas")]] kernel void atlas(texture2d<float,access::write> out [[texture(0)]],
                                        uint2 xy [[thread_position_in_grid]]) {
    P uv = (P(xy)+.5) / P(4096.,1024.);
    P angle = P((uv.x-.5)*6.28318531, uv.y*uv.y);
    float lattice = hash(P(xy)-P(2048,512));
    out.write(float4(sqrt(environment(angle)*.75),lattice),xy);
}

using Atlas = texture2d<half,access::sample>;
V sky(V r, Atlas env) {
    constexpr sampler linear(coord::normalized, address::clamp_to_edge, filter::linear);
    P uv = P(atan2(r.x,-r.z)*.15915494+.5,sqrt(max(0.f,r.y)));
    half3 c = env.sample(linear,uv,level(0)).rgb;
    return V(c*c)*(1./.75);
}

float value(P p, Atlas env) {
    constexpr sampler linear(coord::normalized, address::repeat, filter::linear);
    P f = fract(p);
    P uv = (floor(p)+f*f*(3.-2.*f)+.5)*P(1./4096.,1./1024.)+.5;
    return float(env.sample(linear,uv,level(0)).a);
}

float sand(P u, Atlas env) {
    float l = value(u*1.25,env);
    float rip = sin(u.x*43.+u.y*12.+l*7.+7.*value(u*.6,env)+1.6*value(u*4,env));
    return .026*rip*(.38+.62*l)+.065*value(u*5,env)+.038*value(u*13,env)+.016*value(u*41,env)+.009*value(u*115,env);
}

float sea(P u, constant Params& s, Atlas env) {
    float t = s.time, along = s.travel-u.x;
    float dz = u.y-zed(u.x,s.path);
    float edge = abs(dz)-.39*along;
    float wake = smoothstep(0.f,.5f,along)*exp(-abs(edge)*3.3)*exp(-.36*max(along,.0));
    float l = value(u*2.1+P(t*.45,0),env);
    return s.waves*(.042*sin(u.x*6+u.y*4+t*2+l*8.)+.04*value(u*P(5,11)-t*.87,env)
         + .016*value(u*P(12,26)+t*.34,env)+.007*value(u*P(33,58)-t*.82,env))
         + s.wake*wake*.14*sin(24.*edge+l*8);
}

V grade(V c) {
    c = max(c,V(0));
    c = (c*(2.51*c+.03))/(c*(2.43*c+.59)+.14);
    return pow(saturate(c),V(.478));
}

struct Ring {
    V center, tangent, axis, up;
    float radius, tube;
    V ember, sun;
};

Ring ring(constant Params& s) {
    float x = s.travel;
    float radius = max(s.radius,.02);
    V focus = V(x,radius,zed(x,s.path));
    V tangent = normalize(V(1,0,slope(x,s.path)));
    V axis = normalize(cross(tangent,V(0,1,0)) + V(0,s.roll*.18*sin(.55*x),0));
    V tint = saturate(V(s.red,s.green,s.blue));
    V sun = pow(tint,V(1,.3395,.41447));
    return {focus,tangent,axis,cross(axis,tangent),radius,clamp(s.tube,.002f,radius*.45f),
            tint*s.intensity,sun*s.intensity};
}

constant P spokes[] = {
    P(1,0),P(.92387953,.38268343),P(.70710678,.70710678),P(.38268343,.92387953),
    P(0,1),P(-.38268343,.92387953),P(-.70710678,.70710678),P(-.92387953,.38268343),
    P(-1,0),P(-.92387953,-.38268343),P(-.70710678,-.70710678),P(-.38268343,-.92387953),
    P(0,-1),P(.38268343,-.92387953),P(.70710678,-.70710678),P(.92387953,-.38268343)
};

V surface(V rd, V ground, float depth, Ring w, constant Params& s, Atlas env) {
    P u = ground.xz, delta = u-w.center.xz;
    float wet = smoothstep(-.3f,.35f,shore(u,s.shore));
    float d = max(.002,depth*.00108);
    V sample = 0, albedo = V(.034,.105,.16);
    float dz = abs(u.y-zed(u.x,s.path));
    if (wet<1.) {
        sample = s.sand*V(sand(u,env),sand(u+P(d,0),env),sand(u+P(0,d),env));
        float grain = hash(floor(u*233.));
        float tex = fbm(u*1.05);
        float mark = (1.-smoothstep(.046f,.088f,dz))*smoothstep(.0f,.09f,-delta.x);
        albedo = mix(V(.37,.245,.178)*(.52+tex*.73)*(.42+.67*grain+.24*sample.x*10.)*(1.-.66*mark),albedo,wet);
    }
    if (wet>0.) {
        sample = mix(sample,V(sea(u,s,env),sea(u+P(d,0),s,env),sea(u+P(0,d),s,env)),wet);
    }
    V N = normalize(V(sample.x-sample.y,d*mix(1.25f,2.65f,wet),sample.x-sample.z));
    V mir = reflect(rd,N);
    V col = s.sky*albedo*(V(.03,.06,.12)*(.42+saturate(N.y))+.18*V(.085,.27,.42)*saturate(dot(N,normalize(V(-.3,.2,-.8)))));
    if (wet>0.) {
        float fres = .05+.95*powr(1.-saturate(dot(-rd,N)),5.);
        col += wet*(.21+.55*fres)*sky(mir,env)*s.sky*s.reflection;
        float band = abs(dz+.39*delta.x);
        float foam = wet*exp(-4.*band)*exp(min(0.f,.42*delta.x))*smoothstep(.0f,.3f,-delta.x);
        col += V(.85,.58,.34)*foam*(.05+.6*powr(noise(u*80.+s.time),3.))*s.wake;
    }
    float light=0, spec=0;
    // Sample a circular area emitter. Its reflections follow the same animated
    // geometry and material as the visible ring.
    int step = s.quality < .5 ? 2 : 1;
    for (int j=0; j<16; j+=step) {
        P a = spokes[j];
        V to = (w.center-ground) + w.radius*.91*(a.x*w.tangent+a.y*w.up);
        float rr = dot(to,to);
        V L = to*rsqrt(rr);
        float gloss = saturate(dot(L,mir));
        light += saturate(dot(N,L))/(rr+.012);
        // Approximate log(gloss) at the extremely narrow specular peaks.
        // Outside that region both lobes are already visually negligible.
        float z = gloss-1.;
        float l = z*(1.-.5*z);
        spec += (exp2(l*238.04468)*1.6+exp2(l*2164.04256)*7.)/(.45+rr*.52);
    }
    col += albedo*light*step*mix(.089f,.061f,wet)*mix(w.ember,w.sun,V(.5,.55882,.53125));
    col += spec*step*(.086+.82*wet)*w.sun*s.reflection;
    col += w.ember*(wet*.1+.03)/(dot(delta,delta)+.045);
    return col;
}

V wheelShade(V rd, V col, Camera cam, Ring w, float depth, constant Params& s, Atlas env) {
    V o = cam.eye-w.center;
    float closest = -dot(o,rd);
    float start = max(.0,closest-w.radius-.15);
    float stop = closest+w.radius+.25;
    float minD = 100, hit = 0;
    float major = w.radius-w.tube;
    for (int k=0; k<21; ++k) {
        V p = o+rd*start;
        float line = dot(w.axis,p);
        V q = p-line*w.axis;
        float radial = length(q)-major;
        float dist = sqrt(radial*radial+line*line)-w.tube;
        if (dist<minD) { minD=dist; hit=start; }
        if (dist<.00045 || start>depth || start>stop) break;
        start += dist;
    }
    if (minD<.002 && start<=depth) {
        V p = o+rd*hit;
        V q = p-dot(w.axis,p)*w.axis;
        V hitN = normalize(p-normalize(q)*major);
        float phase = atan2(dot(q,w.up),dot(q,w.tangent))+s.travel/w.radius;
        float ridge = .5+.5*cos(72.*phase);
        float gap = smoothstep(.86f,.96f,cos(9.*phase));
        float stripe = abs(length(q)-major)*(.047/w.tube);
        float lines = smoothstep(.012f,.022f,stripe);
        float cable = 1.-smoothstep(.0035f,.005f,abs(stripe-.026));
        float bright = lines*(1.-gap*.995)+cable*2.;
        V lit = w.ember*(.25+.24*ridge)+mix(w.sun,w.ember,V(0,0,.15625))*(.6+4.*bright);
        float edge = powr(1.-saturate(dot(hitN,-rd)),3.);
        V body = sky(reflect(rd,hitN),env)*.95*s.sky*s.reflection+w.ember*(.095+.62*edge+.12*ridge);
        col = mix(col,mix(body,lit,saturate(bright)),1.-smoothstep(.0f,.002f,minD));
    }
    float md = max(0.f,minD);
    col += w.ember*s.glow*(.066*exp(-md*3.1)+.25*exp(-md*16)+.52*exp(-md*66));
    return col;
}

[[host_name("draw")]] kernel void draw(texture2d<float,access::write> pixels [[texture(0)]],
                 Atlas env [[texture(1)]],
                 const device uint* sparks [[buffer(1)]],
                 constant Params& s [[buffer(2)]],
                 uint2 xy [[thread_position_in_grid]]) {
    if (xy.x>=pixels.get_width() || xy.y>=pixels.get_height()) return;
    Camera cam = shot(s);
    Ring w = ring(s);
    P uv = (P(xy)+.5-cam.center)/cam.focal;
    V rd = normalize(cam.front+uv.x*cam.right-uv.y*cam.up);
    float depth = cam.eye.y/max(.0001,-rd.y);
    V col = 0;
    if (rd.y<-.001) col = surface(rd,cam.eye+rd*depth,depth,w,s,env);
    if (rd.y>=-.001 || (depth>9. && s.fog>0.)) {
        float fog = rd.y>=-.001 ? 1. : 1.-exp(-max(0.f,depth-9.)*.053*s.fog);
        col = mix(col,s.sky*sky(rd,env),fog);
    }
    if (s.weather>0.) {
        V tint=s.weather==1. ? V(1.7,.85,.48) : s.weather==2. ? V(.51,.55,1.17) :
               s.weather==3. ? V(.51,.54,.59) : V(1.28,1.59,1.86);
        col*=tint;
        if (s.weather==3.) col=mix(col,V(.09,.113,.15),1.-exp(-min(25.f,depth)*.061*s.fog));
    }
    if(dot(w.center-cam.eye,rd)>-w.radius) col = wheelShade(rd,col,cam,w,depth,s,env);
    float halo = dot(w.center-cam.eye,cam.front)>.001 ? length(project(cam,w.center-cam.eye)-P(xy))*940./cam.focal : 1e5;
    col += w.sun*.064*exp(-halo*.006)*s.glow;
    float intensity = float(sparks[xy.x+uint(s.width)*xy.y])*.00001;
    float wet = smoothstep(-5.22f,3.48f,s.travel-s.shore);
    V particle = mix(w.ember,w.sun,V(0,.088235,.109375));
    col += intensity*mix(particle,V(.83,.75,.59)*s.intensity,wet*.88)+intensity*intensity*.34*w.sun;
    col *= 1.12*s.exposure*max(.25,1.-.61*dot(uv,uv));
    V c = grade(col)+(hash(P(xy))-.5)*.016*s.grain;
    pixels.write(float4(saturate(c),1.),xy);
}
} // namespace wheel
