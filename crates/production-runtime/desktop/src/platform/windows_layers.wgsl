// Windows layer compositor for the Producer native Draw ABI.
struct Layer {
    rect: vec4f,
    uv: vec4f,
    color: vec4f,
    colorTo: vec4f,
    border: vec4f,
    metrics: vec4f,
    surface: vec4f,
    accent: vec4f,
    material: vec4f,
    opacity: f32,
    kind: u32,
    source: u32,
    reserved: u32,
}
@group(0) @binding(0) var<uniform> draw: Layer;
@group(0) @binding(1) var picture: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;

struct Vertex {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
}
@vertex fn layer_vertex(@builtin(vertex_index) i: u32) -> Vertex {
    let corners = array(vec2f(0,0), vec2f(1,0), vec2f(0,1), vec2f(0,1), vec2f(1,0), vec2f(1,1));
    let uv = corners[i];
    var p = draw.rect.xy + uv * draw.rect.zw;
    if draw.surface.z != 0.0 {
        let center = draw.rect.xy + 0.5 * draw.rect.zw;
        let scale = vec2f(draw.surface.w, 1);
        let v = (p - center) * scale;
        let c = cos(draw.surface.z);
        let s = sin(draw.surface.z);
        p = center + vec2f(v.x*c-v.y*s, v.x*s+v.y*c) / scale;
    }
    return Vertex(vec4f(p.x*2-1, 1-p.y*2, 0, 1), uv);
}

fn contour_field(uv: vec2f, phase: f32) -> f32 {
    let u = uv.x;
    let v = uv.y;
    return 12*u + 3*v + 2.1*sin(6*v+2*u+0.48*sin(phase))
        + 1.3*sin(7*u-3*v+0.44*sin(2*phase)) - phase/6.283185307;
}

@fragment fn layer_fragment(v: Vertex) -> @location(0) vec4f {
    let sz = max(draw.metrics.yz, vec2f(1));
    let radius = clamp(draw.metrics.x, 0, min(sz.x,sz.y)*0.5);
    let centered = (v.uv - 0.5) * sz;
    let q = abs(centered) - sz*0.5 + radius;
    var distance = length(max(q, vec2f(0))) + min(max(q.x,q.y),0) - radius;
    if draw.material.x == 2.0 && distance >= -12.0 {
        distance += 3.5*(1 + sin(5*atan2(centered.y,centered.x)-draw.material.w*1.57079633));
    }
    let aa = max(fwidth(distance),0.7);
    let mask = 1-smoothstep(-aa*0.5,aa*0.5,distance);
    let direction = vec2f(cos(draw.surface.x),sin(draw.surface.x));
    let ramp = clamp(dot(centered,direction)/max(dot(abs(direction),sz),1)+0.5,0,1);
    var color = mix(draw.color,draw.colorTo,ramp);
    let contour = contour_field(v.uv,draw.material.w);
    let gradient = length(vec2f(dpdx(contour),dpdy(contour)));
    if draw.material.x == 1.0 {
        let phase = draw.material.w*draw.material.z*0.08;
        let field = 0.5 + 0.28*sin(v.uv.x*8+v.uv.y*5+phase)+0.16*sin(v.uv.x*17-v.uv.y*11-phase*0.7);
        let blend = clamp(0.5+0.5*sin(v.uv.x*4+v.uv.y*3+field*2),0,1);
        color = mix(mix(draw.color,draw.colorTo,blend),draw.accent,smoothstep(0.15,0.95,v.uv.y)*0.85);
        let dots = 1-smoothstep(0.15,0.27,length(fract(v.uv*sz/max(draw.material.y,2))-0.5));
        color = vec4f(clamp(color.rgb+(dots-0.22)*0.13,vec3f(0),vec3f(1)),color.a*clamp(0.42+field*0.65,0,1));
    }
    if draw.material.x == 3.0 {
        let pixels = abs(contour-round(contour))/max(gradient,0.00001);
        let width = draw.material.y*0.5;
        let line = 1-smoothstep(width-0.5,width+0.5,pixels);
        color = vec4f(draw.color.rgb,draw.color.a*line*(0.22+0.78*v.uv.x));
    }
    if draw.kind == 1u || draw.kind == 3u || draw.kind == 4u {
        color = textureSampleLevel(picture,linear_sampler,draw.uv.xy+v.uv*draw.uv.zw,0);
    }
    if draw.kind == 2u {
        color = vec4f(draw.color.rgb,draw.color.a*textureSampleLevel(picture,linear_sampler,v.uv,0).a);
    }
    if draw.surface.y > 0.0 {
        let noise = fract(sin(dot(floor(v.uv*sz),vec2f(12.9898,78.233)))*43758.5453)-0.5;
        color = vec4f(clamp(color.rgb+noise*draw.surface.y,vec3f(0),vec3f(1)),color.a);
    }
    var stroke = 0.0;
    if draw.metrics.w > 0.0 {
        stroke = smoothstep(-draw.metrics.w-aa*0.5,-draw.metrics.w+aa*0.5,distance)*draw.border.a;
    }
    let alpha = stroke+color.a*(1-stroke);
    let rgb = (draw.border.rgb*stroke+color.rgb*color.a*(1-stroke))/max(alpha,0.000001);
    return vec4f(rgb,alpha*mask*draw.opacity);
}
