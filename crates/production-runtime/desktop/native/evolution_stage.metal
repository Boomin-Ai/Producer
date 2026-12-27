// Intertidal stage. Use the same local camera and particle field as Light Wheel.
// Distances are metres. Everything, including the tide and machine linkages,
// can be reconstructed from an isolated sample without simulating earlier frames.
namespace wheel {
constant V sunDir = V(.38084,.34075,-.86190);
V sunlight(float weather) {
    return weather==3 ? V(.38,.45,.53) : weather==2 ? V(.83,.66,.78) :
           weather==4 ? V(3.7,3.4,2.97) : V(4.62,2.78,1.38);
}
// The broad reflected horizon, softbox and ground bounce are separate from
// the high-frequency solar lobe. The latter uses a GGX microfacet distribution.
V chassis(EvoHit a, V rd, constant Params &s) {
    V n=a.n;
    V L=sunDir;
    V refl=reflect(rd,n);
    float nl=saturate(dot(n,L)), nv=max(.008f,dot(n,-rd));
    V H=normalize(L-rd);
    float nh=saturate(dot(n,H)), hv=saturate(dot(H,-rd));
    float r=clamp(a.rough,.1f,.96f);
    float alpha=r*r, a2=alpha*alpha;
    float d=1.+(a2-1.)*nh*nh;
    float vis=.5/max(.0001f,nl*(nv*(1.-alpha)+alpha)+nv*(nl*(1.-alpha)+alpha));
    V f0=mix(V(.045),a.albedo,a.metal);
    V F=f0+(1.-f0)*powr(1.-hv,5.f);
    V bounce=mix(V(.34,.209,.135),V(.37,.52,.70),.5+.5*n.y);
    V direct=sunlight(s.weather);
    V color=direct*nl*min(18.f,vis*a2/(3.14159*d*d))*F;
    color+=a.albedo*(1.-a.metal)*(bounce*s.sky + nl*direct*.3183);
    V tint=V(.57,.73,1.);
    float rim=saturate(dot(refl,normalize(V(.7,.5,.64))));
    float strip=exp2(-abs(refl.y-.135)*mix(27.f,5.f,r));
    V env=mix(V(.216,.133,.064),tint*(.63-.47*refl.y),smoothstep(-.18f,.16f,refl.y));
    env+=strip*V(.84,.75,.6)+tint*2.6*powr(rim,10./r);
    env+=V(1.,.8,.58)*smoothstep(.9f,.99f,-refl.x)*2.;
    V fr=f0+(1.-f0)*powr(1.-saturate(nv),5.f);
    color+=env*fr*s.reflection*(1.-.61*r)*s.sky;
    // Cool reflected sky on the camera side helps separate the black enamel.
    color+=a.albedo*(.23+.22*a.metal)*tint*saturate(n.z*.58+n.x*.71+n.y*.34);
    return color*a.ao+a.emission.y*V(s.red,s.green,s.blue)*s.intensity;
}
// Scattered flint nodules. Vary their footprint, orientation, grit, ambient
// occlusion and contact shadow analytically, fading them before they alias.
void pebbles(P p,float freq,float coverage,thread V &albedo,thread V &n) {
    P k=floor(p*freq),v=fract(p*freq)-.5;
    float seed=hash(k+freq);
    float r=.042+.27*seed*seed;
    P q=(v+(P(hash(k+3.),hash(k+1.))-.5)*.28)*P(1.,1.+.7*hash(k+4.))/r;
    float d=dot(q,q);
    if (d>3.6) return;
    float m=coverage*(1.-smoothstep(.78f,1.05f,d));
    V stone= mix(V(.055,.038,.028),V(.66,.49,.28),hash(k-5.));
    albedo*=1.-.79*coverage*(1.-smoothstep(.58f,1.96f,length(q+P(.24,-.52))));
    albedo=mix(albedo,stone,m);
    n=normalize(mix(n,normalize(V(q.x,.34+sqrt(saturate(1.-d)),q.y)),m*.89));
}
V coast(V p,V rd,float depth, V origin,constant Params &s, Atlas env) {
    P u=p.xz;
    float wet=max(smoothstep(.0f,.17f,s.tide),smoothstep(-.42f,.35f,shore(u,s.shore)+.22*sin(2.1*s.time+u.y*1.7)));
    float delta=max(.0025,depth*.00094);
    P dx=P(delta,0),dy=dx.yx;
    V h=0;
    if (wet<1.) h=V(sand(u,env),sand(u+dx,env),sand(u+dy,env))*s.sand*.26;
    if (wet>0.) h=mix(h,V(sea(u,s,env),sea(u+dx,s,env),sea(u+dy,s,env))*.32,wet);
    V N=normalize(V(h.x-h.y,delta,h.x-h.z));
    float grain=value(u*261.,env);
    float patches=value(u*1.18,env)*.58+value(u*5.8,env)*.28+value(u*12.,env)*.14;
    V base=mix(V(.18,.096,.044),V(.55,.38,.21),patches)*(.88+.22*grain);
    if(wet<.8 && depth<17.) {
        pebbles(u,4.6,(1.-wet)*(1.-smoothstep(9.f,17.f,depth)),base,N);
        if(depth<7.)pebbles(u,21.,(1.-wet)*(1.-smoothstep(3.f,7.f,depth)),base,N);
    }
    P rel=(p.xz-origin.xz)/s.scale;
    float trail=(1.-smoothstep(-.15f,.32f,rel.x))*exp(-.18*abs(rel.x));
    float tread=exp(-abs(abs(rel.y)-.66)*18.)*trail;
    float foam=smoothstep(.035f,.075f,h.x+.024*grain)*wet+.72*trail*wet*exp(-7.*abs(abs(rel.y)+.39*rel.x));
    base*=1.-.52*tread*abs(sin(30.*u.x));
    V light=sunlight(s.weather);
    float ao=1.-.87*exp(-1.62*dot(rel,rel)-1.8*s.altitude);
    // Darken the grazing contact at paired axles and at the pontoons.
    P axle=abs(rel)-P(.57,.65);
    ao*=1.-.62*exp(-14.*dot(axle,axle)-7.*s.altitude)*smoothstep(.2f,1.f,s.stage)*(1.-smoothstep(4.f,5.f,s.stage));
    float shadow=1.;
    V local=(p-origin)/s.scale;
    // Reject everything outside the projected sphere before testing links.
    V off=local-V(0,1.6,0);
    if(dot(rel,rel)<400.) {
        V v=off+sunDir*max(0.f,-dot(off,sunDir));
        if (dot(v,v)<11.) {
            bool blocked=evoOccluded(local+V(0,.004,0),sunDir,s.time,s.stage,s.travel/(.36*s.scale),32.);
            if(blocked)shadow=.084;
        }
    }
    V sandLight=base*(V(.33,.38,.47)*s.sky+light*shadow*saturate(dot(N,sunDir))*.4)*ao;
    if(wet<=0.) return sandLight;
    V ray=reflect(rd,N);
    float schlick=.056+.944*powr(1.-saturate(dot(-rd,N)),4.f);
    V ocean=V(.009,.083,.093)*(.28+patches)*s.sky*ao;
    V refl=evoSky(ray,s.weather,s.time)*s.sky;
    if(dot(rel,rel)<65. && ray.y>0. && s.reflection>0.) {
        EvoHit b=evoMachine(local,ray,s.time,s.stage,s.travel/(.36*s.scale),14.);
        if (b.t<14.) refl=chassis(b,ray,s);
    }
    ocean=mix(ocean,refl,schlick*s.reflection);
    ocean+=light*powr(saturate(dot(ray,sunDir)),438.f)*shadow*2.;
    return mix(sandLight,ocean+foam*V(.48,.64,.62),wet);
}
// The lighting pass casts contact shadows, reflected rays and the distant
// sky once per footprint. A separate primary pass evaluates sharp silhouettes.
[[host_name("coastalLight")]] kernel void coastalLight(
    texture2d<half,access::write> pixels [[texture(0)]], Atlas env [[texture(1)]],
    constant Params& s [[buffer(2)]], uint2 xy [[thread_position_in_grid]]) {
    Camera camera=shot(s);
    P screen=(P(xy)+.5)*P(s.width,s.height)/P(pixels.get_width(),pixels.get_height());
    P uv=(screen-camera.center)/camera.focal;
    V ray=normalize(camera.front+camera.right*uv.x-camera.up*uv.y);
    V origin=V(s.travel,s.altitude,0);
    float depth=ray.y<-.0001 ? min(1200.f,-camera.eye.y/ray.y) : 1200.f;
    float waterLevel=s.tide;
    if(waterLevel>0. && camera.eye.y>waterLevel && ray.y<-.0001) depth=(camera.eye.y-waterLevel)/-ray.y;
    V haze=s.weather==3. ? V(.28,.34,.39) : s.weather==2. ? V(.34,.31,.42) :
           s.weather==1. ? V(.86,.47,.33) : V(.68,.62,.53);
    V color=haze*s.sky;
    if(depth<180.) {
        color=coast(camera.eye+ray*depth,ray,depth,origin,s,env);
        float extinction=s.fog*max(0.f,depth-3.)*(s.weather==3 ? .065 : .021);
        color=mix(color,haze*s.sky,max(1.-exp(-extinction),smoothstep(65.f,175.f,depth)));
    } else if(ray.y>=0.) {
        color=mix(haze,evoSky(ray,s.weather,s.time),smoothstep(0.f,.021f,ray.y))*s.sky;
    }
    pixels.write(half4(half3(color),1.h),xy);
}
[[host_name("evolutionDraw")]] kernel void evolutionDraw(
    texture2d<float,access::write> pixels [[texture(0)]], Atlas env [[texture(1)]],
    const device uint *sparks [[buffer(1)]], constant Params& s [[buffer(2)]],
    uint2 xy [[thread_position_in_grid]]) {
    Camera camera=shot(s);
    P uv=(P(xy)+.5-camera.center)/camera.focal;
    V ray=normalize(camera.front+camera.right*uv.x-camera.up*uv.y);
    V origin=V(s.travel,s.altitude,0);
    float depth=ray.y<-.0001 ? min(1200.f,-camera.eye.y/ray.y) : 1200.f;
    float waterLevel=s.tide;
    if(waterLevel>0. && camera.eye.y>waterLevel && ray.y<-.0001) depth=(camera.eye.y-waterLevel)/-ray.y;
    float limit=depth/s.scale;
    EvoHit hit=evoMachine((camera.eye-origin)/s.scale,ray,s.time,s.stage,s.travel/(.36*s.scale),limit);
    V color;
    if(hit.t<limit) {
        color=chassis(hit,ray,s);
        depth=hit.t*s.scale;
        float haze=1.-exp(-s.fog*max(0.f,hit.t*s.scale-3.)*(s.weather==3 ? .065 : .021));
        color=mix(color,V(.66,.63,.55)*s.sky,haze);
    } else {
        constexpr sampler linear(coord::normalized,address::clamp_to_edge,filter::linear);
        color=V(env.sample(linear,(P(xy)+.5)/P(s.width,s.height),level(0)).rgb);
    }
    // Exponential attenuation in the submerged section of each view ray.
    // Refract the sun into moving caustics and scatter suspended particles
    // in a set of depth slices. No clip-specific frame numbers or image cards.
    if(s.tide>0. && camera.eye.y<=s.tide) {
        float under=s.tide-camera.eye.y;
        float surfaceY=ray.y>.0001 ? under/ray.y : 1000.f;
        float reach=min(min(depth,surfaceY),22.f);
        V p=camera.eye+ray*reach;
        P q=(p.xz+p.y*P(.37,-.86))*1.19;
        q+=P(fbm(q*1.51+s.time*.29),fbm(q*2.1-s.time*.15))*1.66;
        float wind=.82*s.time;
        float ridge=sin(5.6*q.x+3.8*q.y+wind+2.3*noise(q+wind*.26))
                 +sin(4.2*q.y-4.1*q.x-wind*.84+2.1*noise(q*1.86-wind*.31));
        float raylet=powr(saturate(1.-abs(ridge)*.82),6.f);
        float fresnel=smoothstep(.39f,.94f,ray.y+.09*ridge);
        float shine=saturate(dot(ray,normalize(V(.32,.79,-.51))));
        V trans=exp(-reach*V(.365,.107,.083));
        float shaft=noise(P(ray.x*14.+ray.y*6.,ray.z*24.+wind*.12));
        V blue=V(.001,.049,.073)*(1.19+.67*ray.y+shaft*shaft);
        if (surfaceY<depth) color=V(.058,.51,.63)*(.12+.69*fresnel+.35*raylet+.079*ridge)+V(.76,1.,1.)*powr(shine,19.f);
        else color*=V(.65,1.34,1.56)*(.93+.71*raylet);
        color=color*trans+blue*(1.-trans)+V(.056,.17,.25)*shaft*powr(shine,6.f);
        for(int i=1;i<=3;i++) {
            float layer=float(i)*1.05;
            P z=(uv+P(s.travel*.034,-s.time*.062)/layer)*layer*38.;
            P cell=floor(z), off=fract(z)-.5;
            off+=(P(hash(cell+.2),hash(cell-.2))-.5)*.7;
            color+=V(.48,.84,.94)*step(.961f,hash(cell))*exp(-dot(off,off)*491.)*min(.88f,.38f*reach);
        }
    }
    float sparkle=float(sparks[xy.x+uint(s.width)*xy.y])*.00001f;
    if(camera.eye.y<=s.tide) sparkle=0.;
    color+=min(sparkle,3.f)*mix(V(.62,.39,.19),V(.48,.69,.83),smoothstep(-1.f,1.f,s.travel-s.shore))*.62;
    float sun=saturate(dot(ray,sunDir));
    color+=sunlight(s.weather)*powr(sun,13.f)*.23*s.glow;
    V c=grade(color*s.exposure*.81*clamp(1.-dot(uv,uv)*.46,.52,1.));
    pixels.write(float4(saturate(c+(hash(P(xy))-.5)*.018*s.grain),1.),xy);
}
} // namespace wheel
