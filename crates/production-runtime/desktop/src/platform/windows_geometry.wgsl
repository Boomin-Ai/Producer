// Shared Producer geometry semantics through DX12.
struct Shot {
    eye: vec4f,
    right: vec4f,
    up: vec4f,
    forward: vec4f,
    projection: vec4f,
    sun: vec4f,
    sunlight: vec4f,
    ambient: vec4f,
}
struct Object {
    position: vec4f,
    size: vec4f,
    rotation: vec4f,
    color: vec4f,
    surface: vec4f,
    detail: vec4f,
}
struct Uniforms { shot: Shot, obj: Object }
@group(0) @binding(0) var<uniform> scene: Uniforms;
@group(0) @binding(1) var<storage, read> mesh: array<u32>;
@group(0) @binding(2) var first: texture_2d<f32>;
@group(0) @binding(3) var second: texture_2d<f32>;
@group(0) @binding(4) var environment_map: texture_2d<f32>;
@group(0) @binding(5) var video_sampler: sampler;
@group(0) @binding(6) var probe_sampler: sampler;

struct Vertex {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    @location(3) albedo_metal: vec4f,
    @location(4) emission_rough: vec4f,
}

fn rotate_xyz(v: vec3f, r: vec3f) -> vec3f {
    let c = cos(r);
    let s = sin(r);
    let a = vec3f(v.x, c.x*v.y-s.x*v.z, s.x*v.y+c.x*v.z);
    let b = vec3f(c.y*a.x+s.y*a.z, a.y, -s.y*a.x+c.y*a.z);
    return vec3f(c.z*b.x-s.z*b.y, s.z*b.x+c.z*b.y, b.z);
}

fn i16_at(offset: u32) -> f32 {
    let packed = mesh[offset / 2u] >> ((offset & 1u) * 16u);
    return f32(bitcast<i32>(packed << 16u) >> 16u);
}

fn unpack_pose(offset: u32) -> vec3f {
    return vec3f(i16_at(offset),i16_at(offset+1u),i16_at(offset+2u));
}

fn vertex_vec(offset: u32) -> vec4f {
    return bitcast<vec4f>(vec4u(mesh[offset],mesh[offset+1u],mesh[offset+2u],mesh[offset+3u]));
}

@vertex fn mesh_vertex(@builtin(vertex_index) index: u32) -> Vertex {
    let shot = scene.shot;
    let obj = scene.obj;
    let kind = u32(obj.detail.z);
    var uv = vec2f(0);
    if kind < 4u {
        uv = vec2f(f32(index % 129u)/128, f32(index / 129u)/48);
    }
    let u = uv.x*6.2831853;
    let v = uv.y*6.2831853;
    var p: vec3f;
    var n: vec3f;
    var albedo = vec4f(obj.color.rgb,obj.surface.y);
    var emission = vec4f(0,0,0,obj.surface.x);
    if kind == 5u {
        let count = mesh[0];
        let indices = mesh[1];
        let frames = mesh[2];
        let fps = mesh[3];
        let id = mesh[4u+index];
        let colors = 4u+indices;
        let poses = (colors+count)*2u;
        let time = (max(0,shot.eye.w+obj.position.w)*f32(fps)) % f32(frames);
        let frame = u32(time);
        let a = poses+8u*(frame*count+id);
        let b = poses+8u*(((frame+1u)%frames)*count+id);
        p = mix(unpack_pose(a),unpack_pose(b),fract(time))/8192;
        n = normalize(mix(unpack_pose(a+4u),unpack_pose(b+4u),fract(time))+vec3f(0.00001));
        let color = unpack4x8unorm(mesh[colors+id]).rgb;
        albedo = vec4f(pow(color,vec3f(2.2))*obj.color.rgb,obj.surface.y);
    } else if kind == 4u {
        let offset = index*16u;
        p = vertex_vec(offset).xyz;
        let normal = vertex_vec(offset+4u);
        n = normal.xyz;
        albedo = vertex_vec(offset+8u);
        emission = vec4f(vertex_vec(offset+12u).xyz,normal.w);
    } else if kind == 0u {
        let a = uv.y*3.14159265;
        n = vec3f(cos(u)*sin(a),cos(a),sin(u)*sin(a));
        p = n;
    } else if kind == 1u {
        let axis = vec2f(cos(u),sin(u));
        n = vec3f(axis*cos(v),sin(v));
        p = vec3f(axis,0)+obj.surface.w*n;
    } else {
        p = vec3f(uv.x*2-1,1-uv.y*2,0);
        n = vec3f(0,0,1);
    }
    let world = rotate_xyz(p*obj.size.xyz,obj.rotation.xyz)+obj.position.xyz;
    let normal = normalize(rotate_xyz(n/obj.size.xyz,obj.rotation.xyz));
    let delta = world-shot.eye.xyz;
    let z = dot(delta,shot.forward.xyz);
    let near = shot.projection.z;
    let far = shot.projection.w;
    let clip = vec4f(dot(delta,shot.right.xyz)*shot.projection.x,
        dot(delta,shot.up.xyz)*shot.projection.y,far*(z-near)/(far-near),z);
    return Vertex(clip,world,normal,uv,albedo,emission);
}

fn ruling(coord: f32, count: f32) -> f32 {
    let x = coord*count;
    let d = abs(fract(x+0.5)-0.5);
    let w = max(fwidth(x),0.0001);
    return select(0.,(1-smoothstep(0.35*w,1.4*w,d))*(1-smoothstep(0.22,0.65,w)),count>0);
}

@fragment fn mesh_surface(v: Vertex) -> @location(0) vec4f {
    let shot = scene.shot;
    let obj = scene.obj;
    let kind = u32(obj.detail.z);
    let engraving = max(ruling(v.uv.x,obj.detail.x),ruling(v.uv.y,obj.detail.y));
    let xy = 2*v.uv-1;
    if kind == 3u && dot(xy,xy)>1 { discard; }
    let n = normalize(v.normal);
    let l = normalize(shot.sun.xyz);
    let view = normalize(shot.eye.xyz-v.world);
    let nl = max(dot(n,l),0);
    let nv = clamp(dot(n,view),0,1);
    let base = obj.color.rgb;
    let metal = obj.surface.y;
    let h = normalize(l+view+vec3f(0.00001));
    let spec = pow(clamp(dot(h,n),0,1),mix(128.,5.,obj.surface.x));
    let rim = pow(1-nv,3.2);
    var rgb = base*(shot.ambient.rgb+shot.sunlight.rgb*(0.10+0.90*nl)*(1-0.42*metal))
        +shot.sunlight.rgb*mix(vec3f(0.17),base,metal)*spec
        +base*(obj.surface.z+rim*(0.35+metal*0.60))
        +engraving*(base+vec3f(0.10))*0.62;
    if kind == 4u || kind == 5u {
        let m = v.albedo_metal.w;
        let rough = clamp(v.emission_rough.w,0.04,1);
        let reflection = reflect(-view,n);
        let sky = smoothstep(-0.2,0.8,reflection.y);
        let soft = 0.025+rough*0.38;
        let stripe = exp(-abs(reflection.y-0.22)/soft)+0.65*exp(-abs(reflection.x+0.6)/soft);
        var environment = mix(vec3f(0.09,0.043,0.025),vec3f(0.20,0.34,0.54),sky)+vec3f(1.6,0.82,0.27)*stripe;
        if shot.ambient.w>0.5 {
            let env_uv = vec2f(0.5+atan2(reflection.x,reflection.z)/6.2831853,
                acos(clamp(reflection.y,-1,1))/3.14159265);
            let lod = rough*f32(textureNumLevels(environment_map)-1u);
            environment = textureSampleLevel(environment_map,probe_sampler,env_uv,lod).rgb*2.6;
        }
        let c = v.albedo_metal.rgb;
        rgb = c*(shot.ambient.rgb+nl*shot.sunlight.rgb)*(1-m)+environment*mix(vec3f(0.04),c,m)+v.emission_rough.rgb;
        rgb = sqrt(clamp(rgb/(0.65+rgb),vec3f(0),vec3f(1)));
    }
    if obj.detail.w>=0 {
        let a = obj.detail.w<0.5;
        let extent = vec2f(select(textureDimensions(second),textureDimensions(first),a));
        let aspect = (obj.size.x/obj.size.y)/select(extent.x/extent.y,obj.color.w,obj.color.w>0);
        let uv = 0.5+(v.uv-0.5)*min(vec2f(aspect,1/aspect),vec2f(1));
        var video: vec4f;
        if a {
            video = textureSampleLevel(first,video_sampler,uv,0);
        } else {
            video = textureSampleLevel(second,video_sampler,uv,0);
        }
        rgb = mix(rgb,video.rgb,video.a);
    }
    return vec4f(rgb,1);
}
