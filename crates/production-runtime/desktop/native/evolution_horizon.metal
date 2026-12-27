// Distant illumination and coastal silhouettes for Kestrel. The same angular
// field can be queried by a primary ray, a reflected ray or the wet shore.
// Heights use the vertical component of a unit ray, with y = 0 at sea level.
#include <metal_stdlib>
using namespace metal;

namespace kestrelCoast {
inline float4 lattice(uint4 a) {
    a ^= a >> 16u;
    a *= 0x21f0aaadu;
    a ^= a >> 15u;
    return float4(a&0xffffu)*(1.f/65535.f);
}
inline float vapor(float2 p) {
    uint2 u=as_type<uint2>(int2(floor(p)));
    constexpr uint dx=0x5063981du,dy=0x75e2a975u;
    float4 n=lattice(u.x*dx+u.y*dy+uint4(0,dx,dy,dx+dy));
    float2 f=fract(p);f=f*f*(3.f-2.f*f);
    float2 g=mix(n.xz,n.yw,f.x);
    return mix(g.x,g.y,f.y);
}
// Wrapped lattice frequencies keep the mountain silhouette continuous at
// the yaw seam. Azimuth is measured in revolutions.
inline float coast(float angle,uint count,uint seed) {
    float x=angle*float(count);
    uint i=uint(int(floor(x)));
    float f=fract(x);
    uint2 p=uint2(i,i+1u)&(count-1u);
    uint2 a=(p+seed)*0x83df3a71u;
    a^=a>>15u;
    a*=0x76543c97u;
    float2 v=float2(a&0xffffu)*(1.f/65535.f);
    return mix(v.x,v.y,f*f*(3.f-2.f*f));
}
inline float3 islands(float3 rd, float3 skyColor, float3 light, float clearAir, float shine) {
    float y=rd.y;
    if(y>.212f || y<-.003f)return skyColor;
    float a=atan2(rd.x,-rd.z)*.1591549431f+.5f;
    float base=coast(a,16,13);
    float rough=coast(a,256,28), teeth=coast(a,1024,11);
    float ledge=coast(a,4096,424);
    float rubble=coast(a,4096u,39);
    float back=.129f*base+.05f*coast(a,64,105)+.021f*rough+.009f*teeth
             +.0023f*ledge+.0011f*rubble-.034f;
    float front=(base*.056f+.079f*coast(a,32,19)+.033f*coast(a,128,8)
                 +.016f*rough+.009f*teeth+.0027f*ledge+.0016f*rubble)-.081f;
    // Pairs of sea stacks rise out of a few otherwise open stretches.
    float sector=floor(a*8.f);
    float off=fract(a*8.f)-.31f;
    float seed=fract(sector*.61803399f+.21f);
    float g=off+.034f*(rough-.5f)+.007f*(teeth-.5f)+.002f*(ledge-.5f);
    g*=.74f+seed;
    float peak=max(.85f-abs(g)*10.f,.61f-abs(g-.128f)*15.f);
    peak+=.20f*smoothstep(.52f,.89f,peak);
    float spire=.136f*peak*(.42f+.65f*seed)+.015f*rough+.011f*teeth+.002f*ledge+.0015f*rubble-.016f;
    float head=max(front,spire);
    if(y>max(head,back)+.002f)return skyColor;
    // Inclined strata break the reflected sky into thin rock bands.
    float d=vapor(rd.xz*98.f+rd.y*54.f);
    float fleck=vapor(rd.xz*234.f-rd.y*168.f);
    float tilt=a+rd.y*.042f+.0024f*d+.00086f*fleck;
    float rim=coast(tilt,512,3);
    float flutes=coast(tilt+y*.034f,2048,9);
    float stratum=vapor(float2(y*443.f+8.f*d+5.f*fleck,(rd.z+rd.x)*158.f));
    stratum=.55f*stratum+.45f*vapor(rd.xz*384.f-y*485.f);
    float streak=smoothstep(.56f,.72f,.22f*rim+.28f*flutes+.26f*stratum+.24f*fleck);
    float uplift=smoothstep(.012f,.18f,y);
    float3 rock=float3(.028f,.046f,.073f)*(.21f+.66f*rim+.41f*flutes+.72f*stratum);
    rock+=light*(.012f+.162f*streak)*(.181f+.931f*uplift)*(.83f-.53f*shine);
    rock+=light*.055f*smoothstep(.54f,.76f,flutes*.51f+.31f*stratum+.19f*d);
    float3 mist=(skyColor*.308f+float3(.049,.064,.096))*(.89f+.11f*d);
    float3 farLand=mix(mist,rock,.34f*clearAir+.11f);
    float3 nearLand=mix(mist,rock,.55f+.42f*clearAir);
    float3 c=mix(skyColor,farLand,1.f-smoothstep(back-.0018f,back+.0018f,y));
    c=mix(c,nearLand,1.f-smoothstep(head-.00086f,head+.00086f,y));
    return mix(c,mist,(.31f+.29f*(1.f-clearAir))*exp(-max(y,0.f)*(58.f-15.f*d)));
}
inline float2 oct(float2 q) {
    return float2(q.x*1.77f+q.y*1.07f,q.y*1.77f-q.x*1.07f);
}
} // namespace kestrelCoast

inline float3 evoSky(float3 rd,float weather,float time) {
    using namespace kestrelCoast;
    float w=clamp(weather,0.f,4.f);
    float4 blend=saturate(1.f-abs(float4(0,1,2,3)-w));
    blend*=blend*(3.f-2.f*blend);
    float golden=blend.x, sunset=blend.y, blue=blend.z, storm=blend.w;
    float clearSky=smoothstep(3.f,4.f,w);
    float3 low=float3(1.11,.835,.571)*golden+float3(1.26,.477,.233)*sunset
              +float3(.466,.422,.495)*blue+float3(.337,.37,.397)*storm+float3(.94,1.1,1.26)*clearSky;
    float3 high=float3(.063,.181,.372)*golden+float3(.078,.111,.242)*sunset
              +float3(.014,.044,.116)*blue+float3(.042,.062,.095)*storm+float3(.048,.247,.571)*clearSky;
    if(rd.y<-.003f)return low*(.13f-.07f*rd.y);
    float h=max(0.f,rd.y);
    float3 sun=normalize(float3(.38,.34,-.86));
    float3 light=float3(1,.69,.395)*golden+float3(1,.44,.201)*sunset
                +float3(.251,.294,.48)*blue+float3(.26,.29,.32)*storm+float3(1,.893,.7)*clearSky;
    float d2=length_squared(rd-sun);
    float facing=saturate(dot(rd,sun));
    float haze=exp(-8.85f*h);
    float3 middle=mix(float3(.32,.47,.625),low*.48f,.60f*sunset+.72f*storm+.78f*blue);
    float3 sky=mix(high,middle,exp(-2.66f*h));
    sky=mix(sky,low,haze*(.66f+.34f*facing));
    sky+=light*(.145f*facing*facing+.082f/(d2+.139f))*(1.f-.65f*storm);

    // Two sheared atmospheric layers. Sample a second light-facing position
    // on the broad form for self-shading, keeping detail out of the shadow.
    float2 p=rd.xz*float2(1.82,2.6)/(h+.105f)+float2(.027,-.004)*time;
    float2 q=oct(p)+5.41f, u=oct(q), v=oct(u);
    float base=vapor(p);
    float2 detail=oct(v);
    float f=.476f*base+.242f*vapor(q)+.132f*vapor(u)+.076f*vapor(v)+.047f*vapor(detail)+.027f*vapor(oct(detail));
    float grad=base-vapor(p+float2(.11,-.24));
    float cover=f-.581f+.067f*sunset+.029f*blue+.304f*storm-.168f*clearSky;
    float density=smoothstep(-.076f,.103f,cover)*smoothstep(.008f,.128f,h);
    float silver=(1.f-smoothstep(.006f,.07f,abs(cover)))*(.11f+.079f/(d2+.04f));
    float shade=saturate(.614f+1.59f*grad-1.5f*cover);
    float3 cloud=mix(.257f*middle+high*.28f,low*.74f+light*.81f,shade);
    cloud=mix(cloud,.14f*middle+.36f*low*shade,storm);
    cloud+=light*silver;
    float veil=smoothstep(.46f,.83f,vapor(p*float2(.68,1.16)+u*.19f+9.f));
    sky=mix(sky,low*.58f+light*.34f,.23f*veil*(1.f-storm)*saturate(h*7.f));
    sky=mix(sky,cloud,density*(.86f+.13f*storm));

    // Finite solar disc with two scales of forward scatter. Values remain
    // scene linear, allowing the compositor to handle the highlight shoulder.
    float beam=(1.f-density*.94f)*(1.f-storm*.90f-blue*.84f);
    float disc=1.f-smoothstep(.000053f,.000085f,d2);
    sky+=light*beam*(disc*26.f+.0037f/(d2+.00073f)+.015f/(d2+.012f));
    return islands(rd,sky,light,.87f+.13f*clearSky-.58f*storm-.18f*sunset,facing);
}
