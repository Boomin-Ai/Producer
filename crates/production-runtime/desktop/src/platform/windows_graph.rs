//! DX12 compositor for Windows scenes and the shared Producer render/1 graph.
use super::{Draw, Frame, GraphSpec, Texture};
use anyhow::{anyhow, bail, ensure, Context, Result};
use bytemuck::{Pod, Zeroable};
use std::{
    borrow::Cow,
    collections::BTreeMap,
    ffi::CStr,
    num::NonZeroU64,
    sync::{mpsc, Arc, Mutex, OnceLock},
    time::Duration,
};
use wgpu::util::DeviceExt;
use wgpu::*;

#[path = "windows_geometry.rs"]
mod geometry;
#[path = "motion_shapes.rs"]
mod motion_shapes;
pub(crate) use motion_shapes::MotionShapes;

const COLOR: TextureFormat = TextureFormat::Bgra8Unorm;
const FULLSCREEN: &str = r#"
@vertex fn fullscreen(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(select(-1.0,3.0,i==1u),select(-1.0,3.0,i==2u),0,1);
}
"#;
// Matches the Metal camera grade. The first four floats are pass dimensions
// and clocks, with exposure, contrast, saturation and warmth directly after.
const CAMERA_GRADE: &str = r#"
struct Uniforms {
 frame: vec4f, grade: vec4f, flags: vec4u, eq: vec4f, shadows: vec4f,
 midtones: vec4f, highlights: vec4f, curves: array<vec4u,128>
}
@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var camera: texture_2d<f32>;
fn curve(i:u32, channel:u32) -> f32 {
 let word = u.curves[i/2u][(i%2u)*2u+channel/2u];
 return f32((word >> ((channel%2u)*16u)) & 65535u)/65535.;
}
fn yuv(c:vec3f)->vec3f {
 let y=dot(c,vec3f(.299,.587,.114));
 return vec3f(y,(c.b-y)/1.772,(c.r-y)/1.402);
}
fn to_rgb(v:vec3f)->vec3f {
 return saturate(v.xxx+v.y*vec3f(0,-.344136,1.772)+v.z*vec3f(1.402,-.714136,0));
}
fn slog(c:vec3f)->vec3f {
 let code=c*876.+64.;
 let cine=select((code-95.)*(.01125/76.21029469),.19*pow(vec3f(10),(code-420.)/261.5)-.01,code>=vec3f(171.21029469));
 let lin=max(vec3f(0),u.eq.x*vec3f(dot(cine,vec3f(1.62694741,-.54013854,-.08680887)),
 dot(cine,vec3f(-.17851553,1.41794093,-.23942540)),dot(cine,vec3f(-.04443612,-.19591997,1.24035608))));
 let shoulder=max(lin-.4,vec3f(0));
 let x=min(lin,vec3f(.4))+.6*shoulder/(.6+shoulder);
 return select(x*4.5,1.099*pow(x,vec3f(.45))-.099,x>=vec3f(.018));
}
@fragment fn render_fragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
 let src=textureLoad(camera,vec2i(position.xy),0);
 var c=src.rgb;
 if u.flags.x!=0u { c=slog(c); }
 let g=u.grade;
 c=c*exp2(g.x/2.2)*vec3f(1+.2*g.w,1,1-.2*g.w);
 c=(c-.5)*(1+g.y)+.5;
 c=saturate(mix(vec3f(dot(c,vec3f(.2126,.7152,.0722))),c,1+g.z));
 if u.flags.w==0u {return vec4f(c,src.a);}
 if u.flags.x==0u {c=saturate(c*u.eq.x);}
 if u.eq.y!=1. || u.eq.z!=1. {
  let v=yuv(c);
  let gain=floor(u.eq.yzz*4096.)/4096.;
  let scale=vec3f(219,224,224);
  let bias=vec3f(16,128,128);
  let eq=floor(round(v*scale+bias)*gain)-floor(128.*gain)+127.;
  c=to_rgb(select((clamp(eq,vec3f(0),vec3f(255))-bias)/scale,v,u.eq.yzz==vec3f(1)));
 }
 if u.flags.y!=0u {
  let lum=max(c.r,max(c.g,c.b))+min(c.r,min(c.g,c.b));
  let lo=saturate((.333-lum)*4.+.5);
  let hi=saturate((lum-.667)*4.+.5);
  c=saturate(c+.7*(lo*u.shadows.xyz+(1.-lo)*(1.-hi)*u.midtones.xyz+hi*u.highlights.xyz));
 }
 if (u.flags.z&1u)!=0u {
  var v=yuv(c);
  v.x=curve(u32(round(saturate(v.x)*219.)),0u);
  c=to_rgb(v);
 }
 let i=vec3u(round(saturate(c)*255.));
 if (u.flags.z&2u)!=0u {c.r=curve(i.r,1u);}
 if (u.flags.z&4u)!=0u {c.g=curve(i.g,2u);}
 if (u.flags.z&8u)!=0u {c.b=curve(i.b,3u);}
 return vec4f(c,src.a);
}
"#;

pub(super) struct GraphBank {
    passes: Vec<Pass>,
}

struct Pass {
    width: u32,
    height: u32,
    inputs: [i32; 2],
    params: [f32; 4],
    kind: PassKind,
}

enum PassKind {
    Layers(u64),
    Fragment(RenderPipeline),
    Geometry(geometry::Geometry),
}

impl GraphBank {
    pub(super) fn prepare(specs: &[GraphSpec], images: &[Texture]) -> Result<Option<Self>> {
        if specs.is_empty() {
            return Ok(None);
        }
        let gpu = gpu()?;
        let mut passes = Vec::with_capacity(specs.len());
        for spec in specs {
            let kind = if spec.groups != 0 {
                PassKind::Layers(spec.groups)
            } else if !spec.geometry.is_null() {
                gpu.geometry()?;
                // Visuals owns these prepared, validated bytes through this call.
                let bytes = unsafe { CStr::from_ptr(spec.geometry) }.to_bytes();
                PassKind::Geometry(geometry::Geometry::prepare(
                    gpu,
                    bytes,
                    spec.width < spec.height,
                )?)
            } else {
                ensure!(!spec.source.is_null(), "Missing WGSL source");
                // Visuals retains the validated NUL-terminated program until preparation finishes.
                let source = unsafe { CStr::from_ptr(spec.source) }.to_str()?;
                PassKind::Fragment(gpu.fragment_pipeline(source)?)
            };
            passes.push(Pass {
                width: spec.width,
                height: spec.height,
                inputs: spec.inputs,
                params: spec.params,
                kind,
            });
        }
        for image in images {
            image.view(gpu);
        }
        Ok(Some(Self { passes }))
    }
}

pub(super) struct Surface {
    texture: wgpu::Texture,
    view: TextureView,
    width: u32,
    height: u32,
}

impl Surface {
    fn new(gpu: &Gpu, width: u32, height: u32, usage: TextureUsages) -> Self {
        let texture = gpu.device.create_texture(&TextureDescriptor {
            label: Some("Producer graph surface"),
            size: extent(width, height),
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: COLOR,
            usage,
            view_formats: &[],
        });
        let view = texture.create_view(&TextureViewDescriptor::default());
        Self {
            texture,
            view,
            width,
            height,
        }
    }

    fn matches(&self, w: u32, h: u32) -> bool {
        self.width == w && self.height == h
    }

    fn write(&self, queue: &Queue, bgra: &[u8]) {
        queue.write_texture(
            self.texture.as_image_copy(),
            bgra,
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(self.width * 4),
                rows_per_image: None,
            },
            extent(self.width, self.height),
        );
    }
}

fn extent(width: u32, height: u32) -> Extent3d {
    Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}

impl Texture {
    fn view(&self, gpu: &Gpu) -> &TextureView {
        &self
            .gpu
            .get_or_init(|| {
                let surface = Surface::new(
                    gpu,
                    self.width as u32,
                    self.height as u32,
                    TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                );
                surface.write(&gpu.queue, &self.bgra);
                surface
            })
            .view
    }
}

struct Gpu {
    info: AdapterInfo,
    device: Device,
    queue: Queue,
    layer_layout: BindGroupLayout,
    fragment_layout: BindGroupLayout,
    layer_pipeline: RenderPipeline,
    camera_grade: RenderPipeline,
    sampler: Sampler,
    empty: Surface,
    fragments: Mutex<BTreeMap<String, RenderPipeline>>,
    geometry: OnceLock<Result<geometry::Resources, String>>,
}

fn gpu() -> Result<&'static Gpu> {
    static GPU: OnceLock<Result<Gpu, String>> = OnceLock::new();
    GPU.get_or_init(|| Gpu::new().map_err(|err| format!("{err:#}")))
        .as_ref()
        .map_err(|err| anyhow!("{err}"))
}

pub(super) fn device_id() -> u64 {
    gpu().map_or(0, |gpu| {
        (u64::from(gpu.info.vendor) << 32) | u64::from(gpu.info.device)
    })
}

const REHEARSAL_TIMESTAMPS: Features =
    Features::TIMESTAMP_QUERY.union(Features::TIMESTAMP_QUERY_INSIDE_ENCODERS);

impl Gpu {
    fn new() -> Result<Self> {
        // Use the same API that backs the Rune window. The program renderer owns
        // its device so output preparation and resizing never block the UI queue.
        let mut desc = InstanceDescriptor::new_without_display_handle();
        desc.backends = Backends::DX12;
        let adapter =
            pollster::block_on(Instance::new(desc).request_adapter(&RequestAdapterOptions {
                power_preference: PowerPreference::HighPerformance,
                ..Default::default()
            }))
            .context("Find the Windows DX12 Set adapter")?;
        let (device, queue) = pollster::block_on(adapter.request_device(&DeviceDescriptor {
            label: Some("Producer Windows Set renderer"),
            required_features: adapter.features() & REHEARSAL_TIMESTAMPS,
            ..Default::default()
        }))
        .context("Start the Windows Set device")?;
        let layer_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Producer layer bindings"),
            entries: &[
                uniform_entry(160, ShaderStages::VERTEX_FRAGMENT, true),
                texture_entry(1),
                sampler_entry(2),
            ],
        });
        let fragment_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Producer render/1 bindings"),
            entries: &[
                uniform_entry(0, ShaderStages::FRAGMENT, false),
                texture_entry(1),
                texture_entry(2),
                sampler_entry(3),
            ],
        });
        let sampler = device.create_sampler(&SamplerDescriptor {
            label: Some("Producer linear sampler"),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        let layer_pipeline = pipeline(
            &device,
            &layer_layout,
            "Producer layers",
            include_str!("windows_layers.wgsl"),
            "layer_vertex",
            "layer_fragment",
            Some(BlendState::ALPHA_BLENDING),
            None,
        )?;
        let camera_grade = pipeline(
            &device,
            &fragment_layout,
            "Producer camera lighting and color",
            &format!("{CAMERA_GRADE}\n{FULLSCREEN}"),
            "fullscreen",
            "render_fragment",
            None,
            None,
        )?;
        Ok(Self {
            info: adapter.get_info(),
            // The one-pixel input is initialized below before any frame uses it.
            empty: empty_input(&device, &queue),
            layer_layout,
            fragment_layout,
            layer_pipeline,
            camera_grade,
            sampler,
            device,
            queue,
            fragments: Mutex::new(BTreeMap::new()),
            geometry: OnceLock::new(),
        })
    }

    fn geometry(&self) -> Result<&geometry::Resources> {
        self.geometry
            .get_or_init(|| geometry::Resources::new(&self.device).map_err(|e| format!("{e:#}")))
            .as_ref()
            .map_err(|error| anyhow!("{error}"))
    }

    fn fragment_pipeline(&self, wgsl: &str) -> Result<RenderPipeline> {
        let mut cache = self.fragments.lock().unwrap();
        if let Some(pipeline) = cache.get(wgsl) {
            return Ok(pipeline.clone());
        }
        let pipeline = pipeline(
            &self.device,
            &self.fragment_layout,
            "Producer render/1 pass",
            &format!("{wgsl}\n{FULLSCREEN}"),
            "fullscreen",
            "render_fragment",
            None,
            None,
        )?;
        if cache.len() >= 128 {
            cache.pop_first();
        }
        cache.insert(wgsl.to_owned(), pipeline.clone());
        Ok(pipeline)
    }
}

fn empty_input(device: &Device, queue: &Queue) -> Surface {
    let texture = device.create_texture(&TextureDescriptor {
        label: Some("Producer transparent input"),
        size: extent(1, 1),
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: COLOR,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = texture.create_view(&TextureViewDescriptor::default());
    let surface = Surface {
        texture,
        view,
        width: 1,
        height: 1,
    };
    surface.write(queue, &[0, 0, 0, 0]);
    surface
}

fn uniform_entry(bytes: u64, visibility: ShaderStages, dynamic: bool) -> BindGroupLayoutEntry {
    BindGroupLayoutEntry {
        binding: 0,
        visibility,
        count: None,
        ty: BindingType::Buffer {
            ty: BufferBindingType::Uniform,
            has_dynamic_offset: dynamic,
            min_binding_size: NonZeroU64::new(bytes),
        },
    }
}

fn texture_entry(binding: u32) -> BindGroupLayoutEntry {
    BindGroupLayoutEntry {
        binding,
        visibility: ShaderStages::FRAGMENT,
        count: None,
        ty: BindingType::Texture {
            sample_type: TextureSampleType::Float { filterable: true },
            view_dimension: TextureViewDimension::D2,
            multisampled: false,
        },
    }
}

fn sampler_entry(binding: u32) -> BindGroupLayoutEntry {
    BindGroupLayoutEntry {
        binding,
        visibility: ShaderStages::FRAGMENT,
        count: None,
        ty: BindingType::Sampler(SamplerBindingType::Filtering),
    }
}

fn pipeline(
    device: &Device,
    bindings: &BindGroupLayout,
    label: &str,
    source: &str,
    vertex: &str,
    fragment: &str,
    blend: Option<BlendState>,
    depth: Option<DepthStencilState>,
) -> Result<RenderPipeline> {
    let scope = device.push_error_scope(ErrorFilter::Validation);
    let shader = device.create_shader_module(ShaderModuleDescriptor {
        label: Some(label),
        source: ShaderSource::Wgsl(Cow::Borrowed(source)),
    });
    let layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: &[Some(bindings)],
        immediate_size: 0,
    });
    let program = device.create_render_pipeline(&RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(&layout),
        vertex: VertexState {
            module: &shader,
            entry_point: Some(vertex),
            buffers: &[],
            compilation_options: Default::default(),
        },
        primitive: Default::default(),
        depth_stencil: depth,
        multisample: Default::default(),
        fragment: Some(FragmentState {
            module: &shader,
            entry_point: Some(fragment),
            compilation_options: Default::default(),
            targets: &[Some(ColorTargetState {
                format: COLOR,
                blend,
                write_mask: ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    });
    if let Some(error) = pollster::block_on(scope.pop()) {
        bail!("{label}: {error}");
    }
    Ok(program)
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LayerUniform {
    vectors: [[f32; 4]; 9],
    opacity: f32,
    kind: u32,
    source: u32,
    reserved: u32,
}

impl From<Draw> for LayerUniform {
    fn from(draw: Draw) -> Self {
        Self {
            vectors: [
                draw.rect,
                draw.uv,
                draw.color,
                draw.color_to,
                draw.border,
                draw.metrics,
                draw.surface,
                draw.accent,
                draw.material,
            ],
            opacity: draw.opacity,
            kind: draw.kind,
            source: draw.source,
            reserved: draw.reserved,
        }
    }
}

#[derive(Default)]
pub(super) struct Scratch {
    outputs: Vec<Option<Surface>>,
    live: [Option<LiveTexture>; 8],
    output: Option<Surface>,
    readback: Option<Buffer>,
    depth: Option<(TextureView, u32, u32)>,
}

struct LiveTexture {
    surface: Surface,
    origin: std::sync::Weak<Frame>,
    graded: Option<Surface>,
    grade: [f32; 4],
    had_color: bool,
}

impl LiveTexture {
    fn picture(&self) -> &TextureView {
        &self.graded.as_ref().unwrap_or(&self.surface).view
    }
}

impl Scratch {
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn render(
        &mut self,
        width: u32,
        height: u32,
        draws: &[Draw],
        frames: &[Option<Arc<Frame>>; 8],
        grades: &[[f32; 4]; 8],
        inputs_grade: Option<&crate::live_sources::GradeTable>,
        images: &[Texture],
        title: Option<&Texture>,
        bank: Option<&GraphBank>,
        profile: bool,
    ) -> Result<(Vec<u8>, Option<serde_json::Value>)> {
        let gpu = gpu()?;
        let passes = bank.map_or(&[][..], |bank| bank.passes.as_slice());
        let mut encoder = gpu
            .device
            .create_command_encoder(&CommandEncoderDescriptor {
                label: Some("Producer Windows graph frame"),
            });
        let timestamps =
            (profile && gpu.device.features().contains(REHEARSAL_TIMESTAMPS)).then(|| {
                gpu.device.create_query_set(&QuerySetDescriptor {
                    label: Some("Private rehearsal timestamps"),
                    ty: QueryType::Timestamp,
                    count: 2,
                })
            });
        if let Some(queries) = &timestamps {
            encoder.write_timestamp(queries, 0);
        }
        for (index, frame) in frames.iter().enumerate() {
            let Some(frame) = frame else {
                self.live[index] = None;
                continue;
            };
            let (width, height) = (frame.width as u32, frame.height as u32);
            if self.live[index]
                .as_ref()
                .is_none_or(|texture| !texture.surface.matches(width, height))
            {
                self.live[index] = Some(LiveTexture {
                    surface: Surface::new(
                        gpu,
                        width,
                        height,
                        TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                    ),
                    origin: std::sync::Weak::new(),
                    graded: None,
                    grade: [0.; 4], had_color: false,
                });
            }
            let texture = self.live[index].as_mut().unwrap();
            let origin = Arc::downgrade(frame);
            let changed = !texture.origin.ptr_eq(&origin);
            if changed {
                texture.surface.write(&gpu.queue, &frame.bgra);
                texture.origin = origin;
            }
            let grade = grades[index];
            let color = inputs_grade.and_then(|t| t[index].as_deref());
            if grade == [0.; 4] && color.is_none() {
                texture.graded = None;
            } else if changed || grade != texture.grade || color.is_some() || texture.had_color {
                let target = texture.graded.get_or_insert_with(|| {
                    Surface::new(
                        gpu,
                        width,
                        height,
                        TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
                    )
                });
                fragment(
                    gpu,
                    &mut encoder,
                    target,
                    &gpu.camera_grade,
                    [&texture.surface.view, &gpu.empty.view],
                    &Draw::solid([0., 0., 1., 1.], [1.; 4]),
                    grade, Some(color),
                );
            }
            texture.grade = grade;
            texture.had_color = color.is_some();
        }

        let mut active = [false; 64];
        for draw in draws.iter().filter(|d| matches!(d.kind, 4 | 5)) {
            ensure!(
                draw.reserved <= draw.source && (draw.source as usize) < passes.len(),
                "Invalid Set pass range"
            );
            for index in draw.reserved..=draw.source {
                let pass = &passes[index as usize];
                active[index as usize] = !(draw.kind == 5 && index == draw.source);
                if active[index as usize] {
                    self.outputs
                        .resize_with(self.outputs.len().max(index as usize + 1), || None);
                    let target = &mut self.outputs[index as usize];
                    if target
                        .as_ref()
                        .is_none_or(|t| !t.matches(pass.width, pass.height))
                    {
                        *target = Some(Surface::new(
                            gpu,
                            pass.width,
                            pass.height,
                            TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
                        ));
                    }
                }
            }
        }
        for (slot, is_active) in self.outputs.iter_mut().zip(active) {
            if !is_active {
                *slot = None;
            }
        }
        if self
            .output
            .as_ref()
            .is_none_or(|t| !t.matches(width, height))
        {
            self.output = Some(Surface::new(
                gpu,
                width,
                height,
                TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            ));
            self.readback = None;
        }

        let output = self.output.as_ref().unwrap();
        let title = title.map(|t| t.view(gpu));
        let mut explicit_output = false;
        let mut ready = [false; 64];
        let mut depth = self.depth.take();
        for draw in draws.iter().filter(|d| matches!(d.kind, 4 | 5)) {
            explicit_output |= draw.kind == 5;
            for index in draw.reserved..=draw.source {
                let graph_pass = &passes[index as usize];
                let final_output = draw.kind == 5 && index == draw.source;
                let target = if final_output {
                    output
                } else {
                    self.outputs[index as usize].as_ref().unwrap()
                };
                ensure!(
                    // Layout thumbnails rasterize the final pass into a smaller viewport.
                    final_output || target.matches(graph_pass.width, graph_pass.height),
                    "Graph target size changed"
                );
                match &graph_pass.kind {
                    PassKind::Layers(mask) => self.layers(
                        gpu,
                        &mut encoder,
                        target,
                        *mask,
                        draws,
                        images,
                        title,
                        &ready,
                        Some(Color::TRANSPARENT),
                    ),
                    PassKind::Fragment(program) => {
                        let inputs = graph_pass
                            .inputs
                            .map(|input| self.input(gpu, images, draw, index, input));
                        fragment(
                            gpu,
                            &mut encoder,
                            target,
                            program,
                            inputs,
                            draw,
                            graph_pass.params, None,
                        );
                    }
                    PassKind::Geometry(geometry) => {
                        let inputs = graph_pass
                            .inputs
                            .map(|input| self.input(gpu, images, draw, index, input));
                        let depth = depth_for(gpu, &mut depth, target.width, target.height);
                        geometry.draw(gpu, &mut encoder, target, depth, inputs, draw)?;
                    }
                }
                ready[index as usize] = !final_output;
            }
        }
        if !explicit_output {
            let clear = if bank.is_some() {
                Color {
                    r: 0.018,
                    g: 0.027,
                    b: 0.038,
                    a: 1.0,
                }
            } else {
                Color::BLACK
            };
            self.layers(
                gpu,
                &mut encoder,
                output,
                0,
                draws,
                images,
                title,
                &ready,
                Some(clear),
            );
        } else if let Some(marker) = draws.iter().find(|d| d.kind == 5 && (1..64).contains(&d.group)) {
            // The authored material doesn't sample show-cues. Preserve its
            // result and blend only the missing cue group over the final pass.
            self.layers(gpu, &mut encoder, output, 1u64 << marker.group, draws,
                        images, title, &ready, None);
        }
        self.depth = depth;
        let row = width * 4;
        let pitch = row.div_ceil(COPY_BYTES_PER_ROW_ALIGNMENT) * COPY_BYTES_PER_ROW_ALIGNMENT;
        let image_bytes = u64::from(pitch) * u64::from(height);
        let readback = self.readback.get_or_insert_with(|| {
            gpu.device.create_buffer(&BufferDescriptor {
                label: Some("Producer BGRA monitor readback"),
                size: image_bytes + 16,
                usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        encoder.copy_texture_to_buffer(
            output.texture.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: readback,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(pitch),
                    rows_per_image: None,
                },
            },
            extent(width, height),
        );
        if let Some(queries) = &timestamps {
            encoder.write_timestamp(queries, 1);
            let resolve = gpu.device.create_buffer(&BufferDescriptor {
                label: Some("Private rehearsal timestamp resolve"),
                size: 16,
                usage: BufferUsages::QUERY_RESOLVE | BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            });
            encoder.resolve_query_set(queries, 0..2, &resolve, 0);
            encoder.copy_buffer_to_buffer(&resolve, 0, readback, image_bytes, 16);
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let read_bytes = image_bytes + if timestamps.is_some() { 16 } else { 0 };
        // Register the map with the submission itself. A map requested after
        // queue.submit can require a later poll on software Vulkan.
        encoder.map_buffer_on_submit(readback, MapMode::Read, ..read_bytes, move |result| {
            let _ = tx.send(result);
        });
        let submission = gpu.queue.submit([encoder.finish()]);
        if let Err(error) = gpu.device.poll(PollType::Wait {
            submission_index: Some(submission),
            timeout: Some(Duration::from_millis(350)),
        }) {
            self.readback = None;
            return Err(anyhow!("Windows Set readback: {error}"));
        }
        // Another renderer thread may be delivering the callback outside the
        // device lock. Do not leave a mapped buffer in the reusable readback.
        if let Err(error) = rx.recv_timeout(Duration::from_millis(350))
            .context("Set readback callback timed out").and_then(|result| result.map_err(Into::into)) {
            self.readback = None;
            return Err(error);
        }
        let view = readback.slice(..read_bytes).get_mapped_range()?;
        let mut pixels = Vec::with_capacity((row as usize) * (height as usize));
        for line in view[..image_bytes as usize].chunks_exact(pitch as usize) {
            pixels.extend_from_slice(&line[..row as usize]);
        }
        let timing = timestamps.map(|_| {
            let rounded = &view[image_bytes as usize..];
            let start = u64::from_le_bytes(rounded[..8].try_into().unwrap());
            let end = u64::from_le_bytes(rounded[8..].try_into().unwrap());
            serde_json::json!({
                "device": gpu.info.name,
                "scope": "private rehearsal",
                "measurement": "dx12TimestampQueries",
                "commandBufferMs": end.saturating_sub(start) as f64
                    * f64::from(gpu.queue.get_timestamp_period()) / 1_000_000.
            })
        });
        drop(view);
        readback.unmap();
        if !draws.iter().any(|draw| draw.kind == 5 && draw.accent[0] == 3.) {
            for px in pixels.chunks_exact_mut(4) { px[3] = 255; }
        }
        Ok((pixels, timing))
    }

    fn input<'a>(
        &'a self,
        gpu: &'a Gpu,
        images: &'a [Texture],
        draw: &Draw,
        index: u32,
        input: i32,
    ) -> &'a TextureView {
        match input {
            0..=7 if (draw.accent[1] as u32) & (1 << input) != 0 => {
                self.live[input as usize].as_ref().map(LiveTexture::picture)
            }
            8..=135 => images.get(input as usize - 8).map(|t| t.view(gpu)),
            previous if previous >= 136 && previous - 136 < index as i32 => self
                .outputs
                .get(previous as usize - 136)
                .and_then(Option::as_ref)
                .map(|t| &t.view),
            _ => None,
        }
        .unwrap_or(&gpu.empty.view)
    }

    fn layers(
        &self,
        gpu: &Gpu,
        encoder: &mut CommandEncoder,
        target: &Surface,
        groups: u64,
        draws: &[Draw],
        images: &[Texture],
        title: Option<&TextureView>,
        ready: &[bool; 64],
        clear: Option<Color>,
    ) {
        let alignment = gpu.device.limits().min_uniform_buffer_offset_alignment as usize;
        let stride = 160_usize.div_ceil(alignment) * alignment;
        let mut uniforms = Vec::new();
        let mut pictures = Vec::new();
        for draw in draws {
            if draw.kind == 5
                || (groups != 0 && (draw.group >= 64 || groups & (1 << draw.group) == 0))
            {
                continue;
            }
            let mut draw = *draw;
            let index = draw.source as usize;
            let picture = match draw.kind {
                0 => &gpu.empty.view,
                1 => {
                    let Some(live) = self.live.get(index).and_then(Option::as_ref) else {
                        continue;
                    };
                    if draw.reserved == 1 {
                        contain(&mut draw, target, &live.surface);
                    }
                    live.picture()
                }
                2 if draw.source == u32::MAX => {
                    let Some(title) = title else {
                        continue;
                    };
                    title
                }
                2 | 3 => {
                    let Some(image) = images.get(index) else {
                        continue;
                    };
                    image.view(gpu)
                }
                4 if ready.get(index) == Some(&true) => {
                    let Some(output) = self.outputs.get(index).and_then(Option::as_ref) else {
                        continue;
                    };
                    &output.view
                }
                _ => continue,
            };
            let offset = uniforms.len();
            uniforms.resize(offset + stride, 0);
            uniforms[offset..offset + 160]
                .copy_from_slice(bytemuck::bytes_of(&LayerUniform::from(draw)));
            pictures.push(picture);
        }
        let mut pass = begin_with_depth(encoder, target, clear, None);
        if uniforms.is_empty() {
            return;
        }
        let buf = gpu.device.create_buffer_init(&util::BufferInitDescriptor {
            label: Some("Producer layer uniforms"),
            contents: &uniforms,
            usage: BufferUsages::UNIFORM,
        });
        pass.set_pipeline(&gpu.layer_pipeline);
        for (index, picture) in pictures.iter().enumerate() {
            let group = gpu.device.create_bind_group(&BindGroupDescriptor {
                label: Some("Producer layer"),
                layout: &gpu.layer_layout,
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: BindingResource::Buffer(BufferBinding {
                            buffer: &buf,
                            offset: 0,
                            size: NonZeroU64::new(160),
                        }),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: BindingResource::TextureView(picture),
                    },
                    BindGroupEntry {
                        binding: 2,
                        resource: BindingResource::Sampler(&gpu.sampler),
                    },
                ],
            });
            pass.set_bind_group(0, &group, &[(index * stride) as u32]);
            pass.draw(0..6, 0..1);
        }
    }
}

fn contain(draw: &mut Draw, target: &Surface, input: &Surface) {
    let (w, h) = (target.width as f32, target.height as f32);
    let box_w = draw.rect[2] * w;
    let box_h = draw.rect[3] * h;
    let scale = (box_w / input.width as f32).min(box_h / input.height as f32);
    let fit_w = input.width as f32 * scale;
    let fit_h = input.height as f32 * scale;
    draw.rect[0] += (box_w - fit_w) / (2. * w);
    draw.rect[1] += (box_h - fit_h) / (2. * h);
    draw.rect[2] = fit_w / w;
    draw.rect[3] = fit_h / h;
    draw.metrics[1] = fit_w;
    draw.metrics[2] = fit_h;
}

fn depth_for<'a>(
    gpu: &Gpu,
    depth: &'a mut Option<(TextureView, u32, u32)>,
    width: u32,
    height: u32,
) -> &'a TextureView {
    if depth
        .as_ref()
        .is_none_or(|(_, w, h)| (*w, *h) != (width, height))
    {
        let texture = gpu.device.create_texture(&TextureDescriptor {
            label: Some("Producer geometry depth"),
            size: extent(width, height),
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Depth32Float,
            usage: TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        *depth = Some((
            texture.create_view(&TextureViewDescriptor::default()),
            width,
            height,
        ));
    }
    &depth.as_ref().unwrap().0
}

fn begin<'a>(encoder: &'a mut CommandEncoder, target: &Surface, clear: Color) -> RenderPass<'a> {
    begin_with_depth(encoder, target, Some(clear), None)
}

fn begin_with_depth<'a>(
    encoder: &'a mut CommandEncoder,
    target: &Surface,
    clear: Option<Color>,
    depth: Option<&TextureView>,
) -> RenderPass<'a> {
    encoder.begin_render_pass(&RenderPassDescriptor {
        label: Some("Producer Set pass"),
        color_attachments: &[Some(RenderPassColorAttachment {
            view: &target.view,
            resolve_target: None,
            depth_slice: None,
            ops: Operations {
                load: clear.map_or(LoadOp::Load, LoadOp::Clear),
                store: StoreOp::Store,
            },
        })],
        depth_stencil_attachment: depth.map(|view| RenderPassDepthStencilAttachment {
            view,
            depth_ops: Some(Operations {
                load: LoadOp::Clear(1.),
                store: StoreOp::Discard,
            }),
            stencil_ops: None,
        }),
        ..Default::default()
    })
}

fn fragment(
    gpu: &Gpu,
    encoder: &mut CommandEncoder,
    target: &Surface,
    program: &RenderPipeline,
    inputs: [&TextureView; 2],
    draw: &Draw,
    params: [f32; 4],
    camera: Option<Option<&crate::live_sources::Uniform>>,
) {
    let mut uniforms = [0.0f32; 20];
    uniforms[..4].copy_from_slice(&[
        target.width as f32,
        target.height as f32,
        draw.accent[2],
        draw.accent[3],
    ]);
    uniforms[4..8].copy_from_slice(&params);
    uniforms[8..11].copy_from_slice(&[
        draw.surface[3].max(1.),
        draw.surface[2],
        draw.surface[1].max(1.),
    ]);
    if draw.kind == 5 {
        uniforms[11..15].copy_from_slice(&[draw.surface[0], draw.uv[0], draw.uv[1], draw.opacity]);
        uniforms[16..].copy_from_slice(&draw.material);
    }
    let mut packed = [0u8; 2160];
    let contents = if let Some(color) = camera {
        packed[..32].copy_from_slice(bytemuck::cast_slice(&uniforms[..8]));
        if let Some(color) = color {
            // Uniform is repr(C), with no padding (size asserted in live_sources/color).
            unsafe { std::ptr::copy_nonoverlapping(std::ptr::from_ref(color).cast::<u8>(), packed[32..].as_mut_ptr(), 2128); }
        }
        &packed[..]
    } else { bytemuck::cast_slice(&uniforms) };
    let uniform = gpu.device.create_buffer_init(&util::BufferInitDescriptor {
        label: Some("Producer render/1 frame"),
        contents,
        usage: BufferUsages::UNIFORM,
    });
    let group = gpu.device.create_bind_group(&BindGroupDescriptor {
        label: Some("Producer render/1 resources"),
        layout: &gpu.fragment_layout,
        entries: &[
            BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            },
            BindGroupEntry {
                binding: 1,
                resource: BindingResource::TextureView(inputs[0]),
            },
            BindGroupEntry {
                binding: 2,
                resource: BindingResource::TextureView(inputs[1]),
            },
            BindGroupEntry {
                binding: 3,
                resource: BindingResource::Sampler(&gpu.sampler),
            },
        ],
    });
    let mut pass = begin(encoder, target, Color::TRANSPARENT);
    pass.set_pipeline(program);
    pass.set_bind_group(0, &group, &[]);
    pass.draw(0..3, 0..1);
}

/// Render an editorial geometry layer with transparent background and up to two movie textures.
pub(crate) fn motion_world(scene: &[u8], w: u32, h: u32, seconds: f32,
                           sources: [Option<&image::RgbaImage>; 2]) -> Result<image::RgbaImage> {
    let geometry = geometry::Geometry::prepare(gpu()?, scene, h > w)?;
    let mut inputs = [-1; 2];
    let mut images = Vec::new();
    for (index, source) in sources.into_iter().enumerate() {
        if let Some(source) = source {
            inputs[index] = 8 + images.len() as i32;
            let mut bgra = source.as_raw().clone();
            for pixel in bgra.chunks_exact_mut(4) { pixel.swap(0, 2); }
            images.push(Texture { width: source.width() as usize, height: source.height() as usize,
                bgra: bgra.into_boxed_slice(), gpu: OnceLock::new() });
        }
    }
    let bank = GraphBank { passes: vec![Pass { width:w, height:h, inputs, params:[0.;4],
        kind:PassKind::Geometry(geometry) }] };
    let mut draw = Draw::solid([0.,0.,1.,1.], [1.;4]);
    draw.kind = 5;
    draw.accent = [3.,0.,seconds,0.];
    let (mut pixels, _) = Scratch::default().render(w,h,&[draw],&Default::default(),
        &[[0.;4];8],None,&images,None,Some(&bank),false)?;
    for pixel in pixels.chunks_exact_mut(4) { pixel.swap(0,2); }
    image::RgbaImage::from_raw(w,h,pixels).context("Invalid Motion surface")
}
