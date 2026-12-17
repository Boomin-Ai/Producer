// Matches motion_compositor.metal for the supported shape layers.
// The same normalized, sampled layer data drives both orientations.
struct Layer { shape:vec4f, params:vec4f, paint:vec4f, accent:vec4f }
struct Inputs { frame:vec4u, layers:array<Layer,16> }
@group(0) @binding(0) var<uniform> u:Inputs;
@group(0) @binding(1) var<storage,read_write> pixels:array<u32>;

fn grain(pt:vec2f, seed:u32)->f32 {
    let cell=vec2u(vec2i(floor(pt*964.0)));
    var x=cell.x*197411u+cell.y*794311u+seed;
    x=(x^(x>>16u))*0x7feb352du;
    x=(x^(x>>15u))*0x846ca68bu;
    return f32((x^(x>>16u))>>8u)/16777216.0-0.5;
}

@compute @workgroup_size(16,16)
fn paint(@builtin(global_invocation_id) id:vec3u) {
    if any(id.xy>=u.frame.xy){return;}
    let dims=vec2f(u.frame.xy);
    let side=min(dims.x,dims.y);
    var dst=vec4f(0.);
    for(var i=0u;i<u.frame.z;i++){
        let l=u.layers[i];
        var a=saturate(l.params.y);
        if a<=0. || l.shape.w<=0. {continue;}
        let r=max(l.shape.w*side,0.25);
        let delta=vec2f(id.xy)+0.5-l.shape.yz*dims;
        let angle=radians(l.params.x);
        let local=vec2f(dot(delta,vec2f(cos(angle),sin(angle))),
                        dot(delta,vec2f(-sin(angle),cos(angle))))/side;
        let pt=local*(side/r);
        let width=saturate(l.params.z);
        let detail=saturate(l.paint.x);
        var k=saturate(0.5+pt.y);
        var noise=0.;
        if l.shape.x==6. {
            let d=1.-length(pt);
            a*=saturate(d*r+0.5)*saturate((width-d)*r+0.5);
            if a<=0. {continue;}
            k=fract(atan2(pt.y,pt.x)*0.159154943-l.params.w);
            if k>detail {continue;}
        } else if l.shape.x!=0. {
            let q=vec2f(pt.x,pt.y/max(width,0.002));
            let d=select(max(abs(q.x),abs(q.y)),length(q),l.shape.x==7.);
            a*=saturate(0.5+(1.-d)*r);
            if a<=0. {continue;}
            k=saturate(0.5+0.5*q.y);
            noise=grain(local,u.frame.w+u32(l.accent.w)*0x7f4a7c15u)*0.126*detail;
        }
        let rgb=saturate(mix(l.paint.yzw,l.accent.xyz,k)+noise);
        dst=vec4f(dst.rgb*(1.-a)+rgb*a,dst.a+(1.-dst.a)*a);
    }
    let rgba=select(vec4f(0.),vec4f(dst.rgb/max(dst.a,0.00196),dst.a),dst.a>=0.00196);
    pixels[id.y*u.frame.x+id.x]=pack4x8unorm(floor(saturate(rgba)*255.0+0.50001)/255.0);
}
