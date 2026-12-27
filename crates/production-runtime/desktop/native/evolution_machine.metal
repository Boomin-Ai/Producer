// Kestrel surveyor. Artist units are metres: X forward, Y up, Z starboard.
// The input ray is already in the travelling frame. All geometry is evaluated
// from the requested time, including the hydraulic links and wheel rotation.
#include <metal_stdlib>
using namespace metal;

struct EvoHit {
    float t;
    float3 n, albedo, emission;
    float metal, rough, ao;
};

namespace kestrel {
using F3 = float3;
using F2 = float2;
constant float pi = 3.14159265359f;
constant F3 X(1,0,0), Y(0,1,0), Z(0,0,1);

enum Finish {
    Steel, Gold, Ceramic, Sole, Piston, Carbon, Plate, Beacon, Scan, Axle,
    Housing, Aperture, Crown, Tyre, Gear, Foil, Float, Vent, Stern
};

struct Ray { F3 o, d; };
struct Face { float t; F3 n, q; int id; };

inline F2 turn(F2 p,float a) {
    float c=cos(a),s=sin(a);
    return F2(p.x*c-p.y*s,p.x*s+p.y*c);
}
inline bool bound(Ray r, F3 center, float radius, float limit) {
    F3 v=center-r.o;float t=clamp(dot(v,r.d),0.f,limit);
    return length_squared(v-r.d*t) <= radius*radius;
}
// Surface coordinates are kept on the closest hit. In particular, finish,
// knurling and circular fasteners are shaded only once per visible pixel.
[[clang::noinline]] void shell(Ray r,thread Face &h,F3 c,F3 size,int id) {
    F3 v=(r.o-c)/size,d=r.d/size;
    float b=dot(v,d), a=dot(d,d), delta=b*b-a*(dot(v,v)-1.f);
    if (delta>0.f) {
        float t=(-b-sqrt(delta))/a;
        if(t>.0005f && t<h.t) {
            F3 q=v+t*d;
            h={t,normalize(q/size),q,id};
        }
    }
}
[[clang::noinline]] void ball(Ray r,thread Face &h,F3 c,float size,int id) {
    F3 v=c-r.o;
    float b=dot(v,r.d), delta=size*size-length_squared(v-b*r.d);
    if(delta>0.f) {
        float t=b-sqrt(delta);
        if(t>.0005f && t<h.t) {
            F3 n=(r.d*t-v)/size;
            h={t,n,n,id};
        }
    }
}
// Closed, lathed solids with a rolled edge. For shafts q.x is axial distance
// normalised to [0,1]. For hubs q.xy is a radial disc and q.z is axial.
[[clang::noinline]] void shaft(Ray r,thread Face &h,F3 a,F3 b,float R,int id) {
    F3 v=b-a, p=r.o-a;
    float il=rsqrt(max(dot(v,v),.00000001f));
    F3 axis=v*il;
    float z=dot(axis,p), dz=dot(axis,r.d);
    F3 w=p-z*axis, d=r.d-dz*axis;
    float alpha=max(1.e-9f,dot(d,d)), beta=dot(w,d);
    float disc=alpha*R*R - length_squared(cross(w,d));
    if(disc<0.f) return;
    float t=(-beta-sqrt(disc))/alpha, u=(z+t*dz)*il;
    bool end=u<0.f || u>1.f || alpha<1.e-8f;
    if(end) {
        u=float(dz<0.f);
        t=(u/il-z)/(dz==0.f?1.e-9f:dz);
    }
    if(t<.0005f || t>=h.t) return;
    F3 perp=(w+d*t)/R;
    float mag=dot(perp,perp);
    if(end && mag>1.f) return;
    float signZ=u>.5f ? 1.f:-1.f;
    float bevel=clamp((sqrt(mag)-1.f)*5.f+.5f+min(u,1.f-u)/max(.26f*il*R,.001f),0.f,1.f);
    F3 N=normalize(mix(axis*signZ,perp,bevel));
    // Hubs and optical rings face along either local Z or local X.
    F3 q=id>=Axle ? F3(abs(axis.z)>.5f ? perp.x:perp.z,perp.y,u) :
                      F3(u,perp.y,perp.x-perp.z);
    h={t,N,q,id};
}
inline void link(Ray r,thread Face &h,F3 a,F3 b,float R) {
    shaft(r,h,a,b,R*.59f,Steel);
    shaft(r,h,a,mix(a,b,.54f),R,Piston);
}
inline void hinge(Ray r,thread Face &h,F3 c,float R) {
    shaft(r,h,c-Z*R*.68f,c+Z*R*.68f,R,Gear);
}
// Cylindrical lens assembly on a real yaw/pitch gimbal. The head can look
// independently of the carriage through the entire remodelling sequence.
void head(Ray r,thread Face &h,float time,float active,float glide,float giant) {
    float yaw=.29f*sin(time*1.56f+.5f)+.13f*sin(time*2.64f);
    float pitch=mix(-.16f,.06f+.10f*sin(time*1.76f)-.22f*giant,active)-.11f*glide;
    float c=cos(yaw),s=sin(yaw),v=cos(pitch),w=sin(pitch);
    float3x3 axes(F3(c*v,w,s*v), F3(-c*w,v,-s*w), F3(-s,0,c));
    r.o = r.o*axes;
    r.d = r.d*axes;
    Face m={h.t,F3(0),F3(0),0};
    shell(r,m,F3(-.04,0,0),F3(.57,.495,.48),Crown);
    shaft(r,m,X*-.54f,X*-.638f,.22f,Stern);
    shaft(r,m,X*.285f,X*.49f,.381f,Housing);
    shaft(r,m,X*.485f,X*.546f,.321f,Housing);
    shaft(r,m,X*.54f,X*.56f,.28f,Axle);
    shell(r,m,X*.542f,F3(.104,.244,.244),Aperture);
    shaft(r,m,-Z*.515f,Z*.515f,.198f,Gear);
    // Twin reception vanes pivot out of the cowl as the surveyor awakens.
    for(int i=0;i<2;i++) {
        float side=i?1.f:-1.f, a=active*(.96f+.095f*sin(4.2f*time+side)-.51f*glide);
        F3 root=F3(-.27,.29,.278*side), tip=root+F3(-.336*cos(a),.316*sin(a),.124*side);
        if(!bound(r,mix(root,tip,.5f),.255f,m.t))continue;
        shaft(r,m,root,tip,.014f,Steel);
        shaft(r,m,root,mix(root,tip,.45f),.03f,Gold);
        ball(r,m,tip,.031f,Beacon);
    }
    if(m.t<h.t) {m.n=axes*m.n;h=m;}
}
// Find the knee on the circle common to two link spheres. The pole fixes
// the flexion plane while telescoping rams absorb over-extension.
inline F3 joint(F3 base,F3 foot,F3 pole,float upper,float lower) {
    F3 d=foot-base;
    float L=max(.001f,length(d));
    F3 axis=d/L, tangent=pole-dot(pole,axis)*axis;
    float a=.5f*(L+(upper*upper-lower*lower)/L);
    return base+axis*a+tangent*sqrt(max(.0001f,upper*upper-a*a)/max(.0001f,dot(tangent,tangent)));
}
// The foot's horizontal velocity exactly cancels the chassis over the
// stance half-cycle. The return half swings clear of the surface.
inline F2 stride(float phase,float travel,float lift) {
    float u=fract(phase*(.5f/pi))*2.f;
    if(u<=1.f)return F2((.5f-u)*travel,0);
    float q=u-1.f;
    return F2((q*q*(3.f-2.f*q)-.5f)*travel,sin(q*pi)*lift);
}
void undercarriage(Ray r,thread Face &h,float y,float gait,float open,float drive,float fold) {
    float deploy=open*(1.f-fold);
    if(deploy<.01f)return;
    float wheel=drive*(1.f-fold);
    #pragma clang loop unroll(disable)
    for(int leg=0;leg<4;leg++) {
        float side=(leg&1)?1.f:-1.f, fore=(leg&2)?1.f:-1.f;
        if(!bound(r,F3(.68f*fore,y*.52f,.68f*side),.88f,h.t))continue;
        F2 step=stride(gait*2.f+(side==fore?pi:0.f),.56549f,.215f)*(1.f-drive);
        F3 hip(.255f*fore,y-.185f,.309f*side);
        F3 foot=F3((.72f+.03f*drive)*fore+step.x,.10f+.26f*drive+step.y,(.84f-.013f*drive)*side);
        F3 knee=joint(hip,foot,F3(fore,.42f,side*.65f),.65f-.098f*drive,.81f-.186f*drive);
        knee=mix(hip,knee,deploy);
        foot=mix(hip,foot,deploy);
        float scale=.48f+.52f*deploy;
        hinge(r,h,hip,.114f);
        shaft(r,h,hip,knee,.076f*scale,Plate);
        link(r,h,hip-Y*.096f,knee-Y*.094f,.043f*scale);
        if(!bound(r,mix(knee,foot,.5f),.68f,h.t)) continue;
        hinge(r,h,knee,.118f*scale);
        link(r,h,knee,foot,.068f*scale);
        F3 offset(.070f*fore,0,.052f*side);
        shaft(r,h,knee+offset,foot+.74f*offset,.036f*scale,Gold);
        if(drive<.99f){
            float s=deploy*(1.f-drive);
            hinge(r,h,foot,.082f*scale);
            shell(r,h,foot+F3(.065,-.044,0)*s,F3(.181,.059,.094)*s,Sole);
        }
        if(wheel>.001f){
            shaft(r,h,foot-Z*wheel*.114f,foot+Z*wheel*.114f,wheel*.36f,Tyre);
            hinge(r,h,foot,.191f*wheel);
        }
    }
}
// A center section, two articulating spar joints and a swept outboard
// laminate. The same pins move down and out to become outrigger mounts.
void wings(Ray r,thread Face &h,float y,float time,float extension,float water) {
    if(extension+water<.012f)return;
    #pragma clang loop unroll(disable)
    for(int i=0;i<2;i++) {
        float s=i?1.f:-1.f;
        F3 mount=F3(-.12,y-.02,.34*s);
        if(extension>.01f) {
            float dihedral=.19f+.095f*sin(2.1f*time)+s*.13f*cos(2.f*time)+.8f*(1.f-extension);
            float co=cos(dihedral),si=sin(dihedral);
            float3x3 basis(X,F3(0,co,-si*s),F3(0,si,co*s));
            F3 root=mount+F3(0,.018,0);
            Ray w={(r.o-root)*basis, r.d*basis};
            w.o/=extension;
            Face blade={h.t/extension,F3(0),F3(0),0};
            if(bound(w,F3(-.23,0,1.2),1.47f,blade.t)) {
                shell(w,blade,F3(-.13,.016,.72),F3(.686,.083,.905),Foil);
                shaft(w,blade,F3(.322,0,.05),F3(.185,0,1.38),.047f,Gold);
                hinge(w,blade,F3(.18,0,1.31),.073f);
                float bend=-.24f+.1f*cos(time*2.1f)-.78f*(1.f-extension);
                float3x3 outer(F3(.954,0,.300),F3(.300*sin(bend),cos(bend),-.954*sin(bend)),
                               F3(-.300*cos(bend),sin(bend),.954*cos(bend)));
                Ray tip={(w.o-F3(-.127,0,1.22))*outer,w.d*outer};
                Face tipHit={blade.t,F3(0),F3(0),0};
                shell(tip,tipHit,F3(-.067,0,.448),F3(.451,.042,.879),Foil);
                shaft(tip,tipHit,F3(.278,0,0),F3(.21,0,1.09),.026f,Gold);
                ball(tip,tipHit,F3(.21,0,1.09),.038f,Beacon);
                if(tipHit.t<blade.t) {tipHit.n=outer*tipHit.n;blade=tipHit;}
                if(blade.t*extension<h.t && blade.t>0.f && dot(blade.n,blade.n)>.1f){
                    blade.n=basis*blade.n;blade.t*=extension;h=blade;
                }
            }
            F3 tail=F3(-1.16*extension,y+.12*extension,.21*extension*s);
            shaft(r,h,mount,tail,.041f*extension,Piston);
            F3 finRoot=tail-F3(-.098,0,0)*extension;
            shell(r,h,finRoot,F3(.256,.039,.318)*extension,Foil);
            shaft(r,h,tail,tail+F3(-.07,.27,.085*s)*extension,.028f*extension,Gold);
        }
        if(water>.01f) {
            F3 deck=mix(mount,F3(-.06,.206,.784*s),water);
            if(!bound(r,deck,1.53f*water+.08f,h.t))continue;
            for(int j=0;j<2;j++) {
                float f=j?1.f:-1.f;
                link(r,h,mount+X*.292f*f,deck+X*.57f*f,.073f*water);
            }
            shell(r,h,deck,F3(1.407,.211,.261)*water,Float);
            shaft(r,h,deck-X*.955f*water,deck-X*1.417f*water,.141f*water,Stern);
            ball(r,h,deck+F3(.906,.168,0)*water,.036f*water,Beacon);
        }
    }
}
// Heavy frame. The thoracic cage extends from the old axle, and the paired
// pontoon mounts travel upwards into two independent tool-bearing arms.
void sentinel(Ray r,thread Face &h,float y,float time,float gait,float rise) {
    if(rise<.01f)return;
    float S=.28f+.72f*rise;
    float walk=smoothstep(.70f,.975f,rise);
    F3 neck(0,y-.245f,0);
    F3 chest=neck-F3(.05,.60,0)*S;
    F3 hip=neck-F3(.138,1.35,0)*S;
    shaft(r,h,hip,neck,.238f*S,Piston);
    shell(r,h,hip,F3(.314,.24,.512)*S,Vent);
    shell(r,h,chest,F3(.44,.52,.736)*S,Crown);
    shaft(r,h,chest+X*.29f*S,chest+X*.467f*S,.212f*S,Axle);
    shell(r,h,chest+X*.464f*S,F3(.056,.146,.146)*S,Scan);
    #pragma clang loop unroll(disable)
    for(int i=0;i<2;i++) {
        float s=i?1.f:-1.f, phase=gait*.68f+i*pi;
        F3 pelvis=hip+Z*.327f*s*S;
        F2 step=stride(phase,1.6632f,.296f)*walk;
        F3 ankle=F3(-.1+step.x,.205+step.y,.428*s)*S;
        F3 knee=joint(pelvis,ankle,F3(1,0,.19*s),.89f*S,.986f*S);
        if(bound(r,mix(ankle,pelvis,.5f)+X*.2f*S,1.31f*S,h.t)) {
            hinge(r,h,pelvis,.235f*S);
            shaft(r,h,pelvis,knee,.151f*S,Plate);
            link(r,h,pelvis-X*.16f*S,knee-X*.217f*S,.082f*S);
            hinge(r,h,knee,.209f*S);
            link(r,h,knee,ankle,.134f*S);
            shaft(r,h,mix(knee,ankle,.16f)+X*.12f*S,mix(knee,ankle,.76f)+X*.13f*S,.105f*S,Plate);
            link(r,h,knee-X*.152f*S,ankle-X*.162f*S,.059f*S);
            hinge(r,h,ankle,.165f*S);
            shell(r,h,ankle+F3(.085,-.092,0)*S,F3(.378,.113,.211)*S,Sole);
            shell(r,h,ankle+F3(.205,-.038,0)*S,F3(.244,.092,.176)*S,Carbon);
        }
        F3 shoulder=chest+F3(-.024,.137,.752*s)*S;
        float unfold=smoothstep(.15f,.85f,rise);
        float swing=-.14f-.45f*cos(phase)*walk+.25f*sin(time*1.3f);
        F3 elbow=shoulder+F3(.61*sin(swing),-.61*cos(swing)*unfold,s*(1.f-.81f*unfold)*.63f)*S;
        float reach=.57f+s*.36f+.35f*cos(time*1.3f)-.35f*cos(phase)*walk;
        F3 wrist=elbow+F3(.66*sin(reach),-.66*cos(reach),.066*s)*S;
        if(!bound(r,mix(shoulder,wrist,.5f),1.22f*S,h.t))continue;
        shaft(r,h,chest+Z*.34f*s*S,shoulder,.171f*S,Piston);
        shell(r,h,shoulder,F3(.29,.294,.19)*S,Ceramic);
        hinge(r,h,shoulder+Z*.089f*S*s,.241f*S);
        link(r,h,shoulder,elbow,.128f*S);
        link(r,h,shoulder-X*.129f*S,elbow-X*.138f*S,.047f*S);
        hinge(r,h,elbow,.157f*S);
        shaft(r,h,elbow,wrist,.13f*S,Plate);
        ball(r,h,wrist,.134f*S,Gold);
        F3 reachAxis(sin(reach),-cos(reach),0);
        for(int j=0;j<2;j++) {
            float hand=j?1.f:-1.f;
            F3 knuckle=wrist+(reachAxis*.185f+Z*hand*(.126f+.043f*sin(time*3.f)))*S;
            shaft(r,h,wrist,knuckle,.065f*S,Steel);
            shaft(r,h,knuckle,knuckle+(reachAxis*.125f-Z*.051f*hand)*S,.04f*S,Gold);
        }
    }
}

inline float line(float v,float width,float aa) {
    return 1.f-smoothstep(width-aa,width+aa,abs(v));
}
inline float hash3(F3 v) {
    v=fract(v*.1031f);
    v+=dot(v,v.yzx+33.33f);
    return fract((v.x+v.y)*v.z);
}
inline float repeat1(float u) {return fract(u+.5f)-.5f;}
// Repeated recessed screw, with a slot on the raised metal center.
inline float bolts(float x,float y,float spacing,float radius,float aa) {
    x=repeat1(x/spacing)*spacing;
    float d=length(F2(x,y));
    float pitch=line(d,radius,aa);
    return pitch*(1.f-.78f*line(d,radius*.71f,aa)*(1.f-line(x-y,radius*.16f,aa)));
}
// Salt deposits sit in recesses, edge rub exposes bright bare metal. Both
// masks live in the component's local coordinates, including rotating hubs.
inline float salt(F2 p) {
    F2 k=floor(p), u=fract(p);
    u=u*u*(3.f-2.f*u);
    float4 a=k.x+float4(0,1,0,1)+67.f*(k.y+float4(0,0,1,1));
    a=fract(a*.1031f); a*=a+33.33f; a=fract((a+a)*a);
    F2 z=mix(a.xy,a.zw,u.y);
    return mix(z.x,z.y,u.x);
}
inline float scoring(F2 p,float aa) {
    F2 u=p*F2(4.8,32);
    F2 key=floor(u);
    float rand=hash3(F3(key,1));
    F2 f=fract(u)-.5f;
    float scratch=abs(f.y+.46f*(rand-.5f)*f.x);
    return line(scratch,.046f,min(.166f,aa*17.f)) *
           saturate((rand-.62f)*5.5f)*saturate(1.2f-abs(f.x)*2.5f);
}
EvoHit finish(Face h,float gait,float time,float awake) {
    constexpr F3 steel(.21,.246,.274), alloy(.075,.095,.115), seam(.009,.013,.017);
    constexpr F3 brass(.82,.45,.121), gold(.92,.628,.291), porcelain(.735,.672,.511);
    constexpr F3 cyan(.01,.814,1.);
    F3 base=steel, emission=F3(0);
    float m=.86f,rough=.29f,ao=1;
    float aa=clamp(h.t*.00125f,.003f,.023f);
    F3 q=h.q;
    F2 surface=q.xy+F2(.206f,.384f)*q.z;
    float recess=0.f, polish=0.f;
    float lit=awake*(.94f+.055f*sin(time*3.2f));
    if(h.id==Aperture) q=q.zyx;
    if(h.id==Sole || h.id==Carbon) {
        m=.12f;rough=.58f;base=alloy*.47f;
        float tread=line(repeat1(q.x*6.f+.3f*abs(q.z)),.135f,.064f);
        if(h.id==Sole)base*=1.f-.61f*tread;
    } else if(h.id==Beacon) {
        base=gold;emission=cyan*(lit*4.f);rough=.15f;
    } else if(h.id==Gold) {
        base=brass;rough=.22f;
    } else if(h.id==Ceramic) {
        base=porcelain;rough=.28f;m=.12f;
    } else if(h.id==Plate || h.id==Piston) {
        float t=q.x;
        surface=F2(t,.46f*q.z+.63f*q.y);
        float ring=line(t-.164f,.028f,aa)+line(t-.837f,.029f,aa);
        float plate=smoothstep(.12f,.126f,t)*(1.f-smoothstep(.79f,.80f,t));
        float groove=line(repeat1(t*19.f),.16f,.08f);
        base=mix(alloy,brass,plate);
        base=mix(base,steel*2.f,saturate(ring));
        base*=1.f-.33f*groove*(1.f-plate);
        // Crimp collars, a narrow hydraulic wiper and two inspection marks.
        float collar=line(t-.671f,.054f,aa);
        float groove2=line(abs(t-.671f)-.052f,.011f,aa);
        base=mix(base,alloy,collar);
        base=mix(base,steel*1.6f,groove2);
        base=mix(base,F3(.57,.071,.011),line(t-.722f,.016f,aa));
        recess=saturate(line(t-.8f,.021f,aa)+line(t-.119f,.025f,aa)+line(t-.60f,.015f,aa));
        polish=ring;
        if(h.id==Plate) {
            m=mix(m,.12f,plate);base=mix(base,porcelain,plate);
            base=mix(base,brass,line(t-.251f,.035f,aa));
            base=mix(base,alloy,line(t-.31f,.012f,aa));
        }
        ao=.58f+.42f*smoothstep(.025f,.18f,min(t,1.f-t));
    } else if(h.id==Crown || h.id==Vent) {
        // Independent raised ceramic panels over a dark fabric bellows.
        float seamY=q.y+.12f+.16f*q.x;
        float seamX=q.x+.462f-.18f*q.y;
        float d=min(abs(seamY)-.049f,abs(seamX)-.023f);
        float lug=length(q.xy);
        float plate=smoothstep(0.f,aa,d)*smoothstep(.384f,.407f,lug);
        float enamel=plate*float(seamY>0.f && seamX>0.f && h.id!=Vent);
        float slot=line(repeat1(q.y*10.f),.23f,.075f)*line(q.x+.683f,.126f,aa)*line(q.y-.06f,.325f,aa);
        float screw=bolts(q.x,abs(seamY)-.111f,.263f,.025f,aa);
        base=mix(seam,alloy,plate);
        base=mix(base,porcelain,enamel);
        // Crown joint, brass datum line and three identifier bars cut
        // into the enamel on each side of the turret.
        float panel=q.x+.16f*q.y-.362f;
        float jointLine=line(panel,.012f,aa)+line(q.z,.012f,aa);
        float edge=abs(lug-.425f);
        float rim=line(edge,.024f,aa);
        float dome=line(q.y-.793f,.011f,aa);
        float stud=bolts(q.x,q.y-.751f,.153f,.017f,aa);
        float vents=line(repeat1((q.x-.015f)*13.f),.264f,.067f)*line(q.x-.015f,.111f,aa)
                   *line(q.y-.565f,.071f,aa);
        base=mix(base,brass,enamel*line(q.z,.097f,aa));
        base=mix(base,brass,rim);
        base=mix(base,seam,enamel*saturate(.87f*jointLine+vents+.77f*dome+stud));
        // Twin side access doors, stencilled chevrons and a serial strip.
        F2 tag=F2(q.x+.119f*q.y-.457f,q.y-.413f);
        float door=max(abs(tag.x)-.192f,abs(tag.y)-.156f);
        float stripe=line(repeat1((tag.x+.031f+abs(tag.y-.035f)*.68f)*18.f),.23f,.093f)
                    *line(tag.x+.037f,.087f,aa)*line(tag.y-.035f,.059f,aa);
        float bar=step(.38f,hash3(F3(floor(tag.x*113.f),3,5)));
        float serial=bar*line(tag.x,.133f,aa)*line(tag.y+.093f,.021f,aa);
        base=mix(base,seam,enamel*saturate(.81f*stripe+serial+.72f*line(door,.009f,aa)));
        base=mix(base,F3(.78,.112,.019),line(tag.x-.091f,.023f,aa)*line(tag.y-.035f,.061f,aa)*enamel);
        recess=saturate((1.f-smoothstep(.0f,.13f,d))*.84f+line(edge,.055f,aa)
                       +line(door,.035f,aa)*.65f+line(panel,.039f,aa)*.6f+vents+screw+slot);
        polish=saturate(line(edge-.028f,.009f,aa)+line(door-.016f,.007f,aa)+line(d-.037f,.013f,aa));
        h.n=normalize(h.n+enamel*.16f*line(abs(panel)-.02f,.008f,aa)*sign(panel)*X);
        m=mix(m,.124f,enamel);
        base=mix(base,brass,line(abs(seamY)-.214f,.031f,aa)*plate);
        base=mix(base,seam,saturate(slot+screw));
        ao=.55f+.45f*smoothstep(0.f,.16f,d);
        h.n=normalize(h.n+.16f*line(d-.013f,.012f,aa)*
                     (abs(seamY)<abs(seamX)?-sign(seamY)*Y:-sign(seamX)*X));
    } else if(h.id==Foil || h.id==Float) {
        F2 uv=h.id==Foil?q.xz:q.zx;
        float u=uv.x, t=uv.y;
        float ribs=line(repeat1(t*6.f+.28f*u),.019f,.055f);
        float lip=line(u-.415f,.019f,aa);
        float edge=abs(t-.60f);
        float ivory=step(-.7f,u)*step(-.31f,q.y);
        base=mix(alloy,porcelain,ivory);
        m=mix(m,.18f,ivory);
        base=mix(base,brass,saturate(line(edge,.073f,aa)+lip));
        base=mix(base,seam,line(edge-.126f,.014f,aa));
        base*=1.f-.41f*ribs;
        base*=1.f-.8f*bolts(t,u-.36f,.072f,.011f,aa);
        surface=uv;
        recess=saturate(.6f*ribs+lip);
        polish=line(abs(u)-.92f,.036f,aa);
        if(h.id==Float)base=mix(base,brass,line(q.y-.092f,.089f,aa));
    } else if(h.id==Scan){
        float r=length(q.yz);
        float iris=line(r-.668f,.133f,aa)+.77f*line(r-.318f,.046f,aa);
        base=mix(alloy,brass,line(r-.917f,.045f,aa));
        emission=cyan*lit*(.104f+iris*(2.14f+.82f*sin(time*3.f)));
    } else if(h.id>=Axle) {
        float r=length(q.xy), t=q.z;
        float angle=atan2(q.y,q.x+.0000001f)/(2.f*pi);
        float materialStep=line(t-.5f,.21f,aa);
        if(h.id==Aperture) {
            // Parallax comes from the curved glass. The baffle closes over
            // the optic at rest and blinks when re-calibrating the scanner.
            float shutter=awake*(1.f-.94f*powr(saturate(cos(time*1.89f)),150.f));
            float mask=smoothstep(-.012f,.015f,.98f*shutter-abs(q.y));
            float eye=1.f-smoothstep(.024f,.042f,r);
            float iris=line(r-.619f,.091f,aa);
            float tick=line(repeat1(angle*36.f),.051f,.034f);
            float inner=line(r-.418f,.015f,aa);
            float glass=length(q.xy-F2(.29,.37));
            float glint=line(glass,.102f,.038f)+.44f*line(length(q.xy-F2(.139,.53)),.047f,.016f);
            base=mix(alloy,F3(.011,.042,.066),mask);
            m=.38f;
            rough=.09f+.2f*(1.f-mask);
            emission=(cyan*(.048f+3.6f*iris*(1.f-tick)+.82f*inner+eye*.46f+
                     .31f*line(r-.619f,.28f,.135f))+F3(glint*1.72f))*lit*mask;
            base*=1.f-line(q.y,.018f,aa)*(1.f-mask);
        } else if(h.id==Housing || h.id==Axle) {
            float face=1.f-smoothstep(.942f,.984f,r);
            float notch=line(repeat1(angle*64.f),.29f,.084f);
            float inner=bolts(angle*(2.f*pi),r-.892f,2.f*pi/12.f,.034f,aa);
            float lock=line(repeat1(angle*12.f),.035f,.012f)*line(t-.489f,.263f,aa);
            float scale=line(repeat1(angle*96.f),.118f,.053f)*line(r-.94f,.032f,aa);
            base=mix(brass,alloy,materialStep);
            base*=1.f-.81f*notch*materialStep;
            base=mix(base,steel*1.5f,lock);
            base=mix(base,seam,line(t-.13f,.024f,aa));
            base=mix(base,alloy,face);
            base=mix(base,gold,line(r-.931f,.026f,aa));
            base*=1.f-saturate(inner*.964f+scale*.74f);
            base=mix(base,F3(.68,.058,.009),line(abs(angle-.25f),.006f,.002f)*line(r-.94f,.055f,aa));
            recess=saturate(.63f*notch*materialStep+inner+line(r-.962f,.019f,aa));
            polish=line(r-.985f,.012f,aa);
            surface=F2(angle*6.28f,t*.31f+r);
            rough=.228f;
        } else if(h.id==Gear || h.id==Stern || h.id==Tyre) {
            float a=angle+gait/(2.f*pi);
            if(h.id==Tyre){
                float tread=line(repeat1(a*28.f+.57f*abs(t-.5f)),.105f,.047f);
                float slick=line(abs(t-.5f)-.322f,.028f,aa);
                base=F3(.026,.032,.037)*(1.f-.56f*saturate(tread+slick));
                m=.08f;rough=.56f;
                if(r<.8f){
                    float spoke=line(repeat1(7.f*a+r*.161f),.156f,.025f);
                    base=mix(seam,steel,spoke);m=.89f;rough=.224f;
                    base=mix(base,brass,line(r-.752f,.034f,aa));
                    emission=cyan*lit*.88f*line(r-.667f,.018f,aa);
                }
            } else {
                float teeth=line(repeat1(angle*24.f),.168f,.048f)*line(r-.737f,.134f,aa);
                float rim=line(r-.91f,.056f,aa)+line(r-.511f,.027f,aa);
                float key=bolts(angle*(2.f*pi)*.68f,r-.68f,2.f*pi*.68f/6.f,.061f,aa);
                base=mix(alloy,brass,saturate(rim+teeth));
                base*=1.f-.96f*key;
                recess=saturate(key+line(t-.09f,.125f,aa)+line(r-.49f,.039f,aa));
                polish=rim;
                if(r<.428f) {
                    base=steel*1.47f;
                    float hex=r*cos(repeat1(angle*6.f)*pi/3.f);
                    base=mix(base,seam,1.f-smoothstep(.178f,.193f,hex));
                }
                if(h.id==Stern && r<.9f)emission=cyan*lit*(.25f+1.2f*line(r-.43f,.1f,aa));
            }
        }
    }
    if(h.id!=Aperture && h.id!=Scan && h.id!=Beacon) {
        float micro=hash3(floor(q*239.f));
        float cast=salt(surface*12.2f);
        float pit=salt(surface*54.f);
        float grit=.35f*cast+.40f*pit+.25f*micro;
        float grime=saturate(grit-.48f)*.53f+smoothstep(.58f,.91f,grit)*.34f
                   +recess*(.19f+.56f*grit);
        float scratch=scoring(surface,aa)+scoring(F2(surface.y+.43f*surface.x,-surface.x+.25f*surface.y),aa);
        float bare=saturate(scratch*.70f+polish*smoothstep(.31f,.82f,grit));
        base*=.78f+.39f*grit;
        base=mix(base,steel*1.86f,bare);
        base=mix(base,F3(.071,.045,.022),saturate(grime));
        m=mix(m,.79f,bare);
        rough=clamp(rough+grime*.39f+(grit-.51f)*.32f-.13f*bare,.117f,.8f);
        h.n=normalize(h.n+F3(pit-.5f,micro-.5f,cast-.5f)*(.043f+.097f*recess));
        ao*=1.f-.46f*recess;
    }
    return {h.t,h.n,base,emission,m,rough,ao};
}
} // namespace kestrel

inline EvoHit evoTrace(float3 ro,float3 rd,float time,float stage,float gait,float tMax,bool shadow) {
    using namespace kestrel;
    EvoHit miss={tMax,F3(0),F3(0),F3(0),0.f,1.f,1.f};
    float open=smoothstep(.04f,.96f,stage);
    float drive=smoothstep(1.08f,1.95f,stage);
    float fold=smoothstep(2.02f,2.73f,stage);
    float splash=smoothstep(3.04f,3.96f,stage);
    float rise=smoothstep(4.02f,4.98f,stage);
    float span=smoothstep(2.18f,2.98f,stage)*(1.f-smoothstep(3.23f,3.97f,stage));
    float floaters=splash*(1.f-smoothstep(4.15f,4.83f,stage));
    float walk=open*(1.f-drive);
    float center=.556f+.478f*open-.313f*drive-.133f*fold+.069f*splash+2.536f*rise;
    center+=walk*.034f*cos(gait*4.f)+drive*(1.f-fold)*.017f*sin(gait*2.f)
           +span*.043f*sin(time*3.4f)+floaters*.033f*sin(time*2.78f)+rise*.056f*cos(gait*1.36f);
    F3 c(0,center,0);
    float extent=max(1.02f+.846f*open,3.20f*span);
    F3 mid=c*.5f;
    if(!bound({ro,rd},mid,max(extent,2.59f*rise),tMax))return miss;
    // Translate the ray near the rig for robust fine intersections when
    // viewing the same assembly from a distant free camera.
    float offset=max(0.f,dot(mid-ro,rd)-3.35f);
    Ray r={ro+rd*offset,rd};
    Face hit={tMax-offset,F3(0),F3(0),0};
    float awake=smoothstep(.01f,.44f,stage);
    if(bound(r,c,.96f,hit.t)) {
        head({r.o-c,rd},hit,time,awake,span,rise);
        if(stage<4.85f)
            shell(r,hit,c-Y*.385f,F3(.353,.162,.393),Vent);
    }
    if(!shadow || hit.t>=tMax-offset) undercarriage(r,hit,center,gait,open,drive,fold);
    if(!shadow || hit.t>=tMax-offset) wings(r,hit,center,time,span,floaters);
    if(!shadow || hit.t>=tMax-offset) sentinel(r,hit,center,time,gait,rise);
    if(hit.t>=tMax-offset)return miss;
    hit.t+=offset;
    if(shadow){miss.t=hit.t;return miss;}
    return finish(hit,gait,time,awake);
}
EvoHit evoMachine(float3 ro,float3 rd,float time,float stage,float gait,float tMax) {
    return evoTrace(ro,rd,time,stage,gait,tMax,false);
}
bool evoOccluded(float3 ro,float3 rd,float time,float stage,float gait,float tMax) {
    return evoTrace(ro,rd,time,stage,gait,tMax,true).t<tMax;
}
