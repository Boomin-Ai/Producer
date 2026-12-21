#include <metal_stdlib>
using namespace metal;

// Resonance. The hall, pipe banks, kinetic brass crown and light rig share
// one world-space camera. The host composites the presenter over the stage.
struct Layer {
    float4 id;       // primitive, instance count, seed, envelope
    float4 pose;     // center XYZ, size
    float4 paint;    // albedo RGB, roughness
    float4 form;     // spread, twist, rate, emission
};
struct Scene {
    float4 frame;     // seconds, voice, width, height
    float4 sound;     // bass, music, beat, cue envelope
    float4 eye;       // position, vertical FOV
    float4 target;    // focus point, exposure
    float4 metal;     // brass, roughness
    float4 lamp;      // phosphor, motion amount
    float4 rig;       // spin, haze, reflectivity, guest
    float4 sky;
    Layer layers[7];
};

constant float tau = 6.2831853;
float noise01(uint n) {
    n = (n ^ (n >> 16)) * 0x7feb352du;
    n = (n ^ (n >> 15)) * 0x846ca68bu;
    return float(n ^ (n >> 16)) * 2.3283064365e-10;
}
float2 corner(uint v) {
    constexpr float2 uv[] = {{0,0},{1,0},{0,1},{0,1},{1,0},{1,1}};
    return uv[v];
}
float3x3 viewBasis(constant Scene &s) {
    float3 f = normalize(s.target.xyz-s.eye.xyz);
    float3 r = normalize(cross(f,float3(0,1,0)));
    return float3x3(r, cross(r,f), f);
}
float4 project(float3 p, constant Scene &s) {
    float3 d = (p-s.eye.xyz) * viewBasis(s);
    float2 xy = float2(d.x*s.frame.w/s.frame.z,d.y) / tan(s.eye.w*tau/720.);
    return float4(xy,d.z-.01,d.z);
}
float ground(constant Scene &s) {
    return s.frame.z < s.frame.w ? -1.21 : -1.53;
}
float grain(float2 p) {
    return fract(52.982*fract(dot(p,float2(.06711,.00584))))-.5;
}
float bell(float x) {return exp2(-x*x);}

struct Hall {
    float4 clip [[position]];
    float3 ray;
};
vertex Hall res_hall_vertex(uint v [[vertex_id]], constant Scene &s [[buffer(0)]]) {
    float2 xy = float2(v==1, v==2)*4.-1.;
    float2 d = xy*float2(s.frame.z/s.frame.w,1)*tan(s.eye.w*tau/720.);
    return {float4(xy,0,1),viewBasis(s)*float3(d,1)};
}
fragment half4 res_hall_fragment(Hall h [[stage_in]], constant Scene &s [[buffer(0)]]) {
    float3 p = s.eye.xyz + h.ray*((s.eye.z+2.) / max(.01,-h.ray.z));
    if (s.sky.w>0.) {
        float3 key=s.layers[0].paint.rgb;
        float3 fill=s.layers[uint(s.sky.w)-1].paint.rgb;
        float3 air=s.sky.rgb*(.51+.72*bell((p.y-.4)*.44));
        float3 fog=key*bell((p.x+2.3)*.42)+fill*bell((p.x-2.3)*.57);
        air+=fog*(.23+.12*s.frame.y)*bell((p.y+.4)*.58)*s.rig.y;
        if (p.y<ground(s)) {
            float3 f=s.eye.xyz+h.ray*((ground(s)-s.eye.y)/min(h.ray.y,-.001));
            float sheen=bell((f.z+.9)*.45)*(.81+.26*grain(floor(h.clip.xy*float2(.018,1.))));
            air=s.sky.rgb*.58+sheen*(.18*fog+.19*key*bell((length(f.xz)-2.1)*4.));
        }
        return half4(half3(air*(.46+.54*s.target.w)+.016*grain(h.clip.xy)),1);
    }
    float r = length(p.xy);
    float3 air = float3(.007,.019,.047) + float3(.009,.027,.063)*bell(r*.23);
    air += s.lamp.rgb * (.13+.08*s.frame.y) * bell((r-2.)*1.25);
    air += s.metal.rgb * .18 * bell((p.y+.8)*.42) * bell((abs(p.x)-3.)*.93);
    if (p.y < ground(s)) {
        float3 f = s.eye.xyz+h.ray*((ground(s)-s.eye.y)/min(h.ray.y,-.001));
        air = float3(.008,.018,.039) + s.lamp.rgb*.075*bell((length(f.xz)-1.9)*2.);
        air += s.metal.rgb*.09*bell((abs(f.x)-2.2)*2.)*bell(f.z*.55);
    }
    return half4(half3(air*(.52+.48*s.target.w) + .012*grain(h.clip.xy)),1);
}

struct Piece {
    float4 clip [[position]];
    float2 uv;
    float elevation;
    float3 finish; // specular, lamp current, diffuse
    half4 material [[flat]];
    half2 response [[flat]];
    uint family [[flat]];
    uint mirror [[flat]];
};


// One quad per instance except for curved petals (ten strips per blade)
// and liquid (four independently twisting bands sharing a sample count).
Piece worldPiece(uint vid, uint instance, constant Scene &s) {
    uint layer=(instance/800)%7, j=instance%800;
    Layer l=s.layers[layer];
    uint kind=uint(l.id.x);
    float n=l.id.y, drive=clamp(l.id.w,0.,2.);
    float2 uv=corner(vid%6);
    float u=uv.x, v=uv.y;
    bool tall=s.frame.z<s.frame.w;
    float sx=tall?.4:1., size=l.pose.w;
    float spread=l.form.x, twist=l.form.y, t=s.frame.x*s.lamp.w*l.form.z;
    float phase=noise01(as_type<uint>(l.id.z)+437)*tau;
    uint hash=as_type<uint>(l.id.z)+j;
    float a=noise01(hash+173), b=noise01(hash+901);
    float x=(j+.5)/n-.5;
    float floorY=ground(s);
    float3 p=float3(0.);
    float spec=a;
    if(kind==1 || kind==7) {
        bool fin=kind==1;
        float angle=tau*(j+u*(fin?.88:1.))/n+phase+t*.096;
        float ripple=sin(angle*5.+t+phase)+.45*cos(angle*11.-t*.7);
        float lift=fin ? (.58+.27*ripple+.28*a)*(1.+drive*.53) : .055+.035*drive;
        float radius=(fin?1.66:2.02)*spread + .14*drive + v*lift;
        angle+=twist*(fin?v*.14:.067*ripple);
        float spin=angle*3.+t*.59;
        p=float3(cos(angle)*radius,sin(angle)*radius,.23*twist*sin(spin)+v*.14);
        p*=size*(tall?.66:1.);
        spec=.5+.5*sin(2.*angle+s.eye.x*.25+v+sin(spin)*2.);
    } else if(kind==2 || kind==5) {
        bool city=kind==2;
        float width=11.*sx*spread/n;
        float cycle=sin(phase+6.*x+t*.71);
        float height=city?1.4+3.65*a*a:3.95+cycle*.93+.57*a;
        height+=drive*(.2+.4*b);
        p.x=11.*sx*spread*x+(u-.5)*width*(city?1.17:.86);
        p.y=floorY+v*size*height;
        p.z=(city?-.8:0.)+.59*b+twist*(cycle*.43+.42*abs(u-.73));
        spec=(city?.55:.72)+.21*cycle+.18*a;
    } else if(kind==3) {
        float fall=fract(b-t*(.36+a*.41));
        p.y=floorY+5.9*fall+v*size*(.02+.24*b*b);
        p.x=13.*sx*spread*(a-.5)+(u-.5)*size*(.004+.009*b)+twist*.11*p.y;
        p.z=3.*noise01(hash+251)-1.55;
        spec=.23+.57*b+.31*drive;
    } else if(kind==4) {
        v=(vid/6+v)/10.;
        uv.y=v;
        float turn=j*2.399963+phase+.047*t;
        float open=.71+.25*sin(3.*turn+t*.47)+.29*drive;
        float radius=spread*(1.25+2.11*(.5-x))*open;
        float width=(u-.5)*min(.86,13./n)*sin(v*2.94)*sqrt(v);
        turn+=v*twist*.37+.1*sin(t*.8+turn)*v;
        float2 axis=float2(cos(turn),sin(turn));
        p.xy=axis*(v*radius)+float2(-axis.y,axis.x)*width;
        p.z=.46*sin(v*3.1)+.19*b+.66*x;
        p*=size*(tall?.66:1.);
        spec=.64+.34*sin(turn*2.+v+.33*t);
    } else {
        float row=float(vid/6);
        float span=(j+u)/n-.5;
        float theta=span*(7.+twist*2.)+phase+t*.73+row*.86;
        float roll=sin(theta*.89+row+t*.37);
        float wave=sin(theta)*(.65+drive*.41)+.39*sin(2.7*theta+row*.2);
        p.x=span*12.*sx*spread;
        p.y=size*(wave+(row-1.5)*.82+(v-.5)*(.69+.39*roll));
        p.z=size*(.33*cos(theta)+v*roll*.32+row*.075);
        spec=.5+.5*sin(theta*1.42+v*2.+s.eye.x);
        uv.x=span+.5;
    }
    p+=float3(sx*l.pose.x,l.pose.yz);
    Piece o={};
    o.uv=uv;
    o.mirror=instance<5600;
    o.elevation=p.y-floorY;
    if (o.mirror) p.y=floorY-o.elevation;
    o.clip=project(p,s);
    o.finish=float3(spec,a,b);
    // Clip triangles against the stage before fragment shading. This pass
    // has no depth buffer so the Metal near plane can represent the floor.
    o.clip.z=o.elevation*.001;
    o.material=half4(l.paint);
    o.response=half2(drive,l.form.w);
    o.family=kind;
    return o;
}

// Draw the virtual stage below the stone first, then the real stage.
// A bank is drawn back to front. The bottom of each piece meets its
// mirror on the ground plane independent of the camera's dolly or pan.
vertex Piece res_stage_vertex(uint vid [[vertex_id]], uint instance [[instance_id]],
                              constant Scene &s [[buffer(0)]]) {
    if(s.sky.w>0.) return worldPiece(vid,instance,s);
    uint id = instance%3072;
    bool narrow = s.frame.z<s.frame.w;
    float y0 = ground(s);
    float t = s.frame.x*s.lamp.w;
    float voice = s.frame.y, cue = s.sound.w;
    Piece o={};
    float2 uv = corner(vid);
    o.uv = uv;
    o.mirror = instance < 3072;
    float3 p;
    if (id<512) {
        // Paired choir lofts. Shorter front ranks reveal the scalloped
        // tops of the ranks behind them. The wings curve toward the eye.
        uint bank = id/128;
        uint pipe = 63-(id/2)%64;
        float side = (id&1) ? 1. : -1.;
        float step = (narrow?.079:.117) + bank*.006;
        float x = (pipe+.5)*step + bank*.24;
        float z = -2.71+.54*bank + x*x*.101;
        float wave = t*(.72+.084*bank)-x*2.4+bank*.9;
        float group = abs(fract((pipe+bank*4.)/18.)-.5);
        float top = 2.78-bank*1.53+.44*x+.62*sin(2.35*x+.86*bank)-group*1.72;
        top += (.07+.26*s.sound.y)*sin(wave)+(.18*s.sound.x+.41*cue)*cos(4.*x);
        if(narrow) top += .55;
        // Only the high gallery spans the entire room.
        if (bank>0 && x<(narrow?.91:1.57)+bank*.11) top=y0;
        if (x>6.1) top=y0;
        top = max(top,y0);
        float depth = .054*(uv.x-.5);
        p = float3(side*(x+(uv.x-.5)*step*.91),mix(y0,top,uv.y),z+depth);
        float shine = sin(x*3.64+bank*2.2-.27*t+.74*s.eye.x);
        float light = bell(2.7*sin(wave*.5));
        // The guest opens a second pool of footlights on stage right.
        light += .65*s.rig.w*saturate(side)*bell((x-2.4)*1.36);
        o.finish = float3(.11+.75*shine*shine,
            (.12+light*(.8+.74*s.sound.y)+.63*cue)*(.52+.25*bank),
            .25+.21*bank);
        o.family = 0;
    } else if(id<2816) {
        // Twelve rings, each split into 192 facets. Angular offsets keep
        // the operating gaps, minute marks and moving blades independent.
        uint row=(id-512)/192;
        uint j=id%192;
        constexpr float radii[] = {2.79,2.66,2.62,2.47,2.44,2.39,2.27,2.235,2.185,2.105,2.06,2.025};
        constexpr float widths[] = {.019,.034,.14,.022,.052,.118,.014,.046,.078,.047,.019,.028};
        float R = radii[row], W = widths[row];
        float spin = t * s.rig.x * ((row&1)?.085:-.062) * (row==2?1.8:1.) + row*1.4;
        float a = tau*(j+uv.x)/192.+spin;
        uint family = 1;
        if(row==2 || row==5) {
            // Radial keys lift on bass transients.
            float height = .5+.5*cos(12.*(tau*j/192.+spin) + .6*t);
            W *= row==2 ? .53+height*(1.19+s.sound.x*2.1)+cue : 1.;
            R += W-widths[row];
            float gap = row==2?.64:.93;
            a = tau*(j+uv.x*gap)/192.+spin;
            family = 2;
        }
        if(row==0 || row==4 || row==8) {
            if(j%48>=(row==0?35:45)) W=0.;
        }
        float2 axis = float2(cos(a),sin(a));
        float radius = (R - W*uv.y)*(narrow?.698:1.);
        radius += (.042*s.sound.x+.019*s.sound.z+.03*voice)*s.lamp.w;
        p = float3(axis*radius+float2(0,.19), -1.+.064*row);
        float glint = sin(3.*a+.23*t+.174*row+s.eye.x*.5);
        float key = bell(glint*3.7);
        float current = (row==0||row==6||row==10) ? .9+.5*voice : 0.;
        if(row==2) current = (.3+1.4*voice+.75*s.sound.z)*bell(2.*sin(a*5.+t));
        if(row==5 && j%8==0) current=.7;
        o.finish = float3(.21+.38*glint*glint+.63*key,current+cue*.55,.74);
        o.family = family;
    } else {
        // Projecting apron, polished lip and recessed footlights.
        uint tier = (id-2816)/128;
        float a = ((float(id%128)+uv.x)/128.-.5)*3.15;
        float radius = (narrow?1.28:2.04)+tier*.23;
        p = float3(radius*sin(a),y0+(.115+.081*(1.-tier))*uv.y,radius*.48*cos(a)-.37);
        o.finish = float3(.23+.7*bell(sin(a*4.+.2*t)*3.),
                          .43+.4*cos(a*8.-t)+voice+.73*cue,.48);
        o.family = 3;
    }
    o.elevation = p.y-y0;
    if(o.mirror) p.y=y0-o.elevation;
    o.clip=project(p,s);
    return o;
}

fragment half4 res_stage_fragment(Piece p [[stage_in]], constant Scene &s [[buffer(0)]]) {
    float u=p.uv.x, v=p.uv.y;
    float g=grain(p.clip.xy);
    float shine=p.finish.x, current=p.finish.y*s.target.w;
    float rough=s.metal.w;
    float3 gold=s.metal.rgb, led=s.lamp.rgb;
    float3 rgb;
    if(s.sky.w>0.) {
        uint k=p.family;
        float3 tint=float3(p.material.rgb);
        float drive=float(p.response.x);
        float emit=float(p.response.y)*(.65+.5*drive);
        float3 high=mix(tint,float3(1.),.62);
        float a=p.finish.y, b=p.finish.z;
        rough=saturate(float(p.material.w)+.36*(s.metal.w-.28));
        if(k==2) {
            float2 grid=float2(7.,19.+floor(31.*a))*float2(u,v);
            float2 pane=abs(fract(grid)-.5);
            float lit=step(.39,grain(floor(grid)*float2(.19,.11)+b)+.5);
            float bank=step(pane.x,.34)*step(pane.y,.28)*lit;
            float3 windows=mix(tint,high,b*b)*bank*(.34+emit+.25*b);
            float sign=bell((v-.99)*135.)+step(.87,b)*bell((u-.69)*67.);
            rgb=s.sky.rgb*.61+tint*(.07+.12*(1.-v))+windows+tint*sign*emit;
            rgb*=u>.72?.53:1.;
        }else if(k==5){
            float2 tile=fract(float2(u*2.,v*8.));
            float seam=step(.012,tile.y)*step(.007,tile.x);
            float hole=bell(length(abs(tile-.5)-.32)*32.);
            float shade=(.2+.49*shine)*(.27+.72*v)*(.81+.19*seam-.4*hole);
            rgb=tint*shade*(u>.73?.36:1.)*(1.+.21*g*rough);
            rgb+=high*emit*(bell((u-.727)*100.)+.64*bell((v-.993)*201.));
        }else if(k==3){
            float opacity=saturate(shine*(.44+emit)*bell((u-.5)*3.)*(1.-v))*step(0.,p.elevation);
            if(p.mirror) opacity*=.13*s.rig.z;
            return half4(half3(high*opacity),half(opacity));
        }else if(k==4) {
            float vein=bell((u-.5)*56.)+.23*bell(4.*sin(51.*v-11.*abs(u-.5)));
            float sheen=bell((u-.39-.14*sin(v*5.))*5.);
            float edge=bell((u-.06)*12.)+bell((u-.94)*12.);
            rgb=tint*(.23+.56*v+.24*sheen)*shine;
            rgb+=high*(.24*vein+.33*edge+.51*bell((v-.94)*9.))*(.3+emit)*v;
        }else{
            float fold=shine+.28*sin(v*6.3+shine*2.);
            float flash=bell((fold-.72)*(15.-10.*rough));
            float rim=bell((v-.94)*19.)+bell((v-.07)*28.);
            float bevel=k==1?(.24+.66*bell((u-.22)*3.)+.48*bell((u-.93)*17.)):1.;
            rgb=tint*(.18+.57*shine+.31*bell((fold-.26)*7.))*bevel;
            rgb+=high*(flash*(.73-.41*rough)*bevel+rim*(.27+emit*.46));
            rgb+=tint*emit*(k==7?1.2:.23);
        }
        rgb+=s.sky.rgb*.39;
        rgb*=1.1-.2*rough;
    } else if(p.family==0) {
        float stagger = .21*sin(v*6.+shine*2.);
        float stripe = bell((u-.28-stagger*.34)*(22.-15.*rough))*(1.24-.88*rough);
        float profile = .36*bell((u-.3)*4.5)+.5*stripe+.49*bell((u-.85)*29.);
        float rim = bell((v-.993)*165.);
        float falloff = .21 + .91*bell((v-.78+stagger)*4.)+.48*rim;
        rgb = gold*(.058+profile*shine*falloff*2.2)*p.finish.z;
        rgb += led*current*(.094+.78*bell((u-.08)*19.)+.92*rim)
               *(.29+.78*bell((v-.35-.29*shine)*4.));
        rgb += float3(.013,.018,.033);
    } else {
        float lip=bell((v-.061)*17.)+.67*bell((v-.917)*19.);
        float polish=.19+.55*bell((v-.3)*(6.-3.*rough))+.55*lip;
        if(p.family==2) polish *= .31+.42*u+.4*bell((u-.1)*8.);
        if(p.family==3) polish = .084+.93*lip;
        rgb = gold*shine*polish*(1.53-.6*rough) + .13*led*(1.-v);
        rgb += mix(gold,float3(1.),.42)*max(0.,shine-1.)*(1.-rough);
        float emitter = p.family==3 ? bell((v-.7)*18.) : .18+bell((v-.43)*3.);
        rgb += led*current*emitter;
    }
    rgb *= .6+.4*s.target.w;
    float opacity = step(0.,p.elevation);
    if(p.mirror) {
        opacity *= saturate(s.rig.z*.49)*exp2(-1.98*p.elevation)
                 * (.79+.43*g+.28*grain(floor(p.clip.xy*float2(.027,1.))));
    }
    return half4(half3((rgb+g*.019)*opacity),half(opacity));
}

struct Flare {
    float4 clip [[position]];
    float2 uv;
    half3 color;
    uint type [[flat]];
};
vertex Flare res_glow_vertex(uint vid [[vertex_id]], uint id [[instance_id]],
                             constant Scene &s [[buffer(0)]]) {
    float t=s.frame.x*s.lamp.w;
    bool narrow=s.frame.z<s.frame.w;
    float2 uv=corner(vid);
    float side=(id&1)?1.:-1.;
    Flare o;
    float3 p, rgb;
    float z=noise01(id+17);
    if(s.sky.w>0.) {
        Layer l=s.layers[id%uint(s.sky.w)];
        float angle=t*.24+id*6.421;
        float size=id<16?.72+1.34*z:.005+.022*z*z;
        p=float3((noise01(id+201)-.5)*(narrow?3.6:10.)+.17*sin(angle),
                 ground(s)+4.9*fract(noise01(id+503)+(.007+.014*z)*t),
                 mix(-1.3,1.9,z));
        p.xy+=(uv-.5)*size;
        rgb=l.paint.rgb*s.rig.y*(.25+.75*l.form.w+.46*l.id.w)*
            (.66+.34*sin(angle*2.))*(id<16?.16:.56);
        o.type=2;
    } else if(id<12) {
        float j=id/2;
        float y=uv.y;
        float beam=sin(j*4.1+t*.26);
        float x=(narrow?.34:2.86)+(narrow?.25:.26)*j;
        float aim=(narrow?.92:1.87)+beam*.71+.26*j;
        float w=.38+y*(.59+z*1.08);
        p=float3(side*(mix(x,aim,y)+(uv.x-.5)*w),mix(2.91,ground(s)-.2,y),.14);
        rgb=mix(s.metal.rgb,float3(1.),.23)*s.rig.y*(.163+.151*z+.09*s.sound.y+.17*s.sound.w);
        o.type=0;
    } else if (id<28) {
        float j=id/2-6;
        float x=(narrow?.91:1.66)+j*(narrow?.11:.39);
        p=float3(side*x,ground(s)+.45,-.19);
        p.xy+=(uv-.5)*float2(narrow?.98:1.31,3.2);
        rgb=s.lamp.rgb*(.064+.09*bell(sin(t*.51-x*1.7)*1.8)+.095*s.sound.y+.055*s.sound.x)
            *s.rig.y*(narrow?.43:1.);
        o.type=1;
    } else if(id<48) {
        float a=tau*float(id/2)/10.+t*s.rig.x*.085;
        float r=(narrow?1.46:2.05)+.05*s.sound.x;
        p=float3(float2(cos(a),sin(a))*r+float2(0,.19),-.32);
        p.xy+=(uv-.5)*(side>0?1.53:.53);
        rgb=s.lamp.rgb*(.18+.13*s.frame.y+.12*s.sound.z+.18*s.sound.w)*smoothstep(ground(s)-.20,ground(s)+.27,.19+sin(a)*r);
        o.type=1;
    } else {
        float size=.008+.019*z*z;
        if (id%23==0) size*=3.;
        float angle=t*.36+id*6.421;
        p=float3((noise01(id+201)-.5)*9.+.21*sin(angle),
            ground(s)+5.7*fract(noise01(id+503)+(.013+.043*z)*t),
            mix(-1.3,2.3,z));
        p.xy+=(uv-.5)*size*(1.+s.sound.w);
        rgb=(id%4==0?s.lamp.rgb:mix(s.metal.rgb,float3(1),.3))*(.53+.47*sin(angle*3.));
        rgb*=smoothstep(0.,.5,p.y-ground(s))*(id%23==0?.22:1.);
        o.type=2;
    }
    o.clip=project(p,s);
    o.uv=uv;
    o.color=half3(rgb*s.target.w);
    return o;
}

fragment half4 res_glow_fragment(Flare f [[stage_in]]) {
    float2 q=f.uv*2.-1.;
    float falloff;
    if(f.type==0) {
        falloff = (bell(2.86*q.x)+.22*bell(18.*q.x))*bell(1.86*f.uv.y)*smoothstep(0.,.035,f.uv.y);
    } else {
        falloff = max(0.,exp2(-dot(q,q)*5.)-.032);
    }
    return half4(f.color*half(falloff),0);
}
