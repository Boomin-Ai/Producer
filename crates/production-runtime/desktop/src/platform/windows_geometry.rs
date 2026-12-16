//! Depth-tested geometry resources prepared off the Windows program lane.
use super::{
    begin_with_depth, extent, pipeline, sampler_entry, texture_entry, uniform_entry, Gpu, Surface,
};
use crate::platform::Draw;
use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use producer_production_contract::geometry::ShotKey;
use serde::Deserialize;
use wgpu::{util::DeviceExt, *};

const GRID_INDICES: u32 = 128 * 48 * 6;
const UNIFORM_BYTES: u64 = 224;

pub(super) struct Resources {
    pipeline: RenderPipeline,
    bindings: BindGroupLayout,
    indices: Buffer,
    empty_mesh: Buffer,
    probe_sampler: Sampler,
}

impl Resources {
    pub(super) fn new(device: &Device) -> Result<Self> {
        let bindings = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Producer geometry bindings"),
            entries: &[
                uniform_entry(UNIFORM_BYTES, ShaderStages::VERTEX_FRAGMENT, true),
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::VERTEX,
                    count: None,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                },
                texture_entry(2),
                texture_entry(3),
                texture_entry(4),
                sampler_entry(5),
                sampler_entry(6),
            ],
        });
        let pipeline = pipeline(
            device,
            &bindings,
            "Producer geometry",
            include_str!("windows_geometry.wgsl"),
            "mesh_vertex",
            "mesh_surface",
            None,
            Some(DepthStencilState {
                format: TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(CompareFunction::Less),
                stencil: StencilState::default(),
                bias: DepthBiasState::default(),
            }),
        )?;
        let mut grid = Vec::with_capacity(GRID_INDICES as usize + 6);
        for y in 0..48u16 {
            for x in 0..128u16 {
                let a = y * 129 + x;
                let b = a + 129;
                grid.extend([a, b, a + 1, a + 1, b, b + 1]);
            }
        }
        grid.extend([0, 48 * 129, 128, 128, 48 * 129, 48 * 129 + 128]);
        let indices = device.create_buffer_init(&util::BufferInitDescriptor {
            label: Some("Producer parametric grid indices"),
            contents: bytemuck::cast_slice(&grid),
            usage: BufferUsages::INDEX,
        });
        let empty_mesh = device.create_buffer_init(&util::BufferInitDescriptor {
            label: Some("Producer procedural mesh placeholder"),
            contents: &[0; 4],
            usage: BufferUsages::STORAGE,
        });
        let probe_sampler = device.create_sampler(&SamplerDescriptor {
            address_mode_u: AddressMode::Repeat,
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            mipmap_filter: MipmapFilterMode::Linear,
            ..Default::default()
        });
        Ok(Self {
            pipeline,
            bindings,
            indices,
            empty_mesh,
            probe_sampler,
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SceneSource {
    camera: Vec<ShotKey>,
    portrait_camera: Option<Vec<ShotKey>>,
    light_direction: [f32; 3],
    light_color: [f32; 3],
    ambient: [f32; 3],
    objects: Vec<ObjectSource>,
    probe: Option<ProbeSource>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ObjectSource {
    mesh: String,
    position: [f32; 3],
    scale: [f32; 3],
    rotation: [f32; 3],
    color: [f32; 3],
    roughness: f32,
    metallic: f32,
    emission: f32,
    tube: f32,
    engraving: [f32; 2],
    input: Option<u8>,
    texture_aspect: Option<f32>,
    #[serde(default)]
    phase: f32,
    shared_buffer: Option<usize>,
    vertices: Option<String>,
}

#[derive(Deserialize)]
struct ProbeSource {
    width: u32,
    height: u32,
    pixels: String,
}

struct Object {
    uniforms: [[f32; 4]; 6],
    mesh: Option<(Buffer, u32)>,
    kind: u32,
}

pub(super) struct Geometry {
    keys: Vec<ShotKey>,
    lighting: [[f32; 4]; 3],
    objects: Vec<Object>,
    probe: Option<TextureView>,
}

impl Geometry {
    pub(super) fn prepare(gpu: &Gpu, bytes: &[u8], portrait: bool) -> Result<Self> {
        let source: SceneSource =
            serde_json::from_slice(bytes).context("Read prepared Set geometry")?;
        let mut objects: Vec<Object> = Vec::new();
        for object in source.objects {
            let kind = match object.mesh.as_str() {
                "sphere" => 0,
                "torus" => 1,
                "panel" => 2,
                "disc" => 3,
                "glb" => 4,
                "vertexClip" => 5,
                other => anyhow::bail!("Unsupported mesh {other}"),
            };
            let mesh = if let Some(previous) = object.shared_buffer {
                Some(
                    objects
                        .get(previous)
                        .and_then(|o| o.mesh.clone())
                        .context("Missing shared vertex clip")?,
                )
            } else if kind >= 4 {
                let bytes = STANDARD.decode(object.vertices.context("Unset mesh vertices")?)?;
                let count = if kind == 4 {
                    ensure!(
                        !bytes.is_empty() && bytes.len() % 64 == 0,
                        "Invalid mesh length"
                    );
                    (bytes.len() / 64) as u32
                } else {
                    ensure!(bytes.len() >= 16, "Invalid vertex clip");
                    u32::from_le_bytes(bytes[4..8].try_into()?)
                };
                Some((
                    gpu.device.create_buffer_init(&util::BufferInitDescriptor {
                        label: Some("Producer baked mesh"),
                        contents: &bytes,
                        usage: BufferUsages::STORAGE,
                    }),
                    count,
                ))
            } else {
                None
            };
            let uniforms = [
                vec4(object.position, object.phase),
                vec4(object.scale, 0.),
                vec4(object.rotation.map(f32::to_radians), 0.),
                vec4(object.color, object.texture_aspect.unwrap_or(0.)),
                [
                    object.roughness,
                    object.metallic,
                    object.emission,
                    object.tube,
                ],
                [
                    object.engraving[0],
                    object.engraving[1],
                    kind as f32,
                    object.input.map_or(-1., f32::from),
                ],
            ];
            objects.push(Object {
                uniforms,
                mesh,
                kind,
            });
        }
        let probe = source
            .probe
            .map(|probe| prepare_probe(gpu, probe))
            .transpose()?;
        let lighting = [
            vec4(source.light_direction, 0.),
            vec4(source.light_color, 0.),
            vec4(source.ambient, if probe.is_some() { 1. } else { 0. }),
        ];
        let keys = if portrait {
            source.portrait_camera.unwrap_or(source.camera)
        } else {
            source.camera
        };
        ensure!(keys.len() >= 2, "Missing geometry camera path");
        Ok(Self {
            keys,
            lighting,
            objects,
            probe,
        })
    }

    pub(super) fn draw(
        &self,
        gpu: &Gpu,
        encoder: &mut CommandEncoder,
        target: &Surface,
        depth: &TextureView,
        input: [&TextureView; 2],
        draw: &Draw,
    ) -> Result<()> {
        let resources = gpu.geometry()?;
        let layout_clock = draw.accent[0] == 2.;
        let camera_time = if layout_clock { draw.accent[3] } else { draw.accent[2] };
        let shot = self.shot(
            camera_time,
            draw.accent[2],
            target.width as f32 / target.height as f32,
            layout_clock,
        );
        let alignment = gpu.device.limits().min_uniform_buffer_offset_alignment as usize;
        let stride = (UNIFORM_BYTES as usize).div_ceil(alignment) * alignment;
        let mut uniforms = vec![0; stride * self.objects.len()];
        for (index, object) in self.objects.iter().enumerate() {
            let start = index * stride;
            uniforms[start..start + 128].copy_from_slice(bytemuck::cast_slice(&shot));
            uniforms[start + 128..start + UNIFORM_BYTES as usize]
                .copy_from_slice(bytemuck::cast_slice(&object.uniforms));
        }
        let uniform = gpu.device.create_buffer_init(&util::BufferInitDescriptor {
            label: Some("Producer shot and instances"),
            contents: &uniforms,
            usage: BufferUsages::UNIFORM,
        });
        let mut pass = begin_with_depth(encoder, target, Some(Color::TRANSPARENT), Some(depth));
        pass.set_pipeline(&resources.pipeline);
        pass.set_index_buffer(resources.indices.slice(..), IndexFormat::Uint16);
        let environment = self.probe.as_ref().unwrap_or(&gpu.empty.view);
        for (index, object) in self.objects.iter().enumerate() {
            let mesh = object
                .mesh
                .as_ref()
                .map_or(&resources.empty_mesh, |(b, _)| b);
            let group = gpu.device.create_bind_group(&BindGroupDescriptor {
                label: Some("Producer geometry object"),
                layout: &resources.bindings,
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: BindingResource::Buffer(BufferBinding {
                            buffer: &uniform,
                            offset: 0,
                            size: std::num::NonZeroU64::new(UNIFORM_BYTES),
                        }),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: mesh.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 2,
                        resource: BindingResource::TextureView(input[0]),
                    },
                    BindGroupEntry {
                        binding: 3,
                        resource: BindingResource::TextureView(input[1]),
                    },
                    BindGroupEntry {
                        binding: 4,
                        resource: BindingResource::TextureView(environment),
                    },
                    BindGroupEntry {
                        binding: 5,
                        resource: BindingResource::Sampler(&gpu.sampler),
                    },
                    BindGroupEntry {
                        binding: 6,
                        resource: BindingResource::Sampler(&resources.probe_sampler),
                    },
                ],
            });
            pass.set_bind_group(0, &group, &[(stride * index) as u32]);
            if let Some((_, count)) = object.mesh.as_ref() {
                pass.draw(0..*count, 0..1);
            } else {
                let range = if object.kind < 2 {
                    0..GRID_INDICES
                } else {
                    GRID_INDICES..GRID_INDICES + 6
                };
                pass.draw_indexed(range, 0, 0..1);
            }
        }
        Ok(())
    }

    fn shot(&self, seconds: f32, mesh_time: f32, aspect: f32, layout_clock: bool) -> [[f32; 4]; 8] {
        let last = self.keys.len() - 1;
        let end = self.keys[last].seconds;
        // A layout transition holds the final camera pose at full progress.
        let t = if layout_clock {
            seconds.clamp(0., end)
        } else {
            seconds.max(0.) % end
        };
        let i = self
            .keys
            .partition_point(|key| key.seconds < t)
            .clamp(1, last);
        let (a, b) = (&self.keys[i - 1], &self.keys[i]);
        let (previous, next) = (
            &self.keys[i.saturating_sub(2)],
            &self.keys[(i + 1).min(last)],
        );
        let dt = b.seconds - a.seconds;
        let u = (t - a.seconds) / dt;
        let h1 = u * (1. - u) * (1. - u) * dt / (b.seconds - previous.seconds);
        let h2 = u * u * (u - 1.) * dt / (next.seconds - a.seconds);
        let f = u * u * (3. - 2. * u);
        let curve = |a: [f32; 3], b: [f32; 3], previous: [f32; 3], next: [f32; 3]| {
            std::array::from_fn(|i| {
                a[i] + (b[i] - a[i]) * f + h1 * (b[i] - previous[i]) + h2 * (next[i] - a[i])
            })
        };
        let eye = curve(a.eye, b.eye, previous.eye, next.eye);
        let look = curve(a.target, b.target, previous.target, next.target);
        let forward = normalize(std::array::from_fn(|i| look[i] - eye[i]), [0., 0., -1.]);
        let up = if forward[1].abs() > 0.999 {
            [0., 0., 1.]
        } else {
            [0., 1., 0.]
        };
        let right = normalize(cross(forward, up), [1., 0., 0.]);
        let focal = 1. / ((a.fov + (b.fov - a.fov) * f).to_radians() * 0.5).tan();
        [
            vec4(eye, mesh_time),
            vec4(right, 0.),
            vec4(cross(right, forward), 0.),
            vec4(forward, 0.),
            [focal / aspect, focal, 0.04, 2000.],
            self.lighting[0],
            self.lighting[1],
            self.lighting[2],
        ]
    }
}

fn vec4([x, y, z]: [f32; 3], w: f32) -> [f32; 4] {
    [x, y, z, w]
}

fn cross([x, y, z]: [f32; 3], [a, b, c]: [f32; 3]) -> [f32; 3] {
    [y * c - z * b, z * a - x * c, x * b - y * a]
}

fn normalize(value: [f32; 3], fallback: [f32; 3]) -> [f32; 3] {
    let squared = value.iter().map(|v| v * v).sum::<f32>();
    if squared > 1e-8 {
        value.map(|v| v / squared.sqrt())
    } else {
        fallback
    }
}

fn prepare_probe(gpu: &Gpu, source: ProbeSource) -> Result<TextureView> {
    let bytes = STANDARD.decode(source.pixels)?;
    let pixels = image::RgbaImage::from_raw(source.width, source.height, bytes)
        .context("Invalid environment pixels")?;
    let levels = source.width.max(source.height).ilog2() + 1;
    let texture = gpu.device.create_texture(&TextureDescriptor {
        label: Some("Producer equirectangular environment"),
        size: extent(source.width, source.height),
        mip_level_count: levels,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba8UnormSrgb,
        usage: TextureUsages::COPY_DST | TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    for level in 0..levels {
        let width = (source.width >> level).max(1);
        let height = (source.height >> level).max(1);
        let reduced;
        let bytes = if level == 0 {
            pixels.as_raw()
        } else {
            reduced = image::imageops::resize(
                &pixels,
                width,
                height,
                image::imageops::FilterType::Triangle,
            );
            reduced.as_raw()
        };
        gpu.queue.write_texture(
            TexelCopyTextureInfo {
                texture: &texture,
                mip_level: level,
                origin: Origin3d::ZERO,
                aspect: TextureAspect::All,
            },
            bytes,
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: None,
            },
            extent(width, height),
        );
    }
    Ok(texture.create_view(&TextureViewDescriptor::default()))
}
