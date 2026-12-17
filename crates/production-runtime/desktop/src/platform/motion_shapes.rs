//! Producer Motion shapes for Windows. Reuse buffers on each private
//! compositor thread. Never wait for a readback on Rune's display thread.
use super::*;
use crate::render_graph::composition::Frame as MotionFrame;

struct Scratchpad {
    bytes: u64,
    input: Buffer,
    output: Buffer,
    readback: Buffer,
    group: BindGroup,
}
impl Scratchpad {
    fn new(device: &Device, pipeline: &ComputePipeline, bytes: u64) -> Self {
        let make = |size, usage| {
            device.create_buffer(&BufferDescriptor {
                label: Some("Producer Motion shapes"),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let input = make(16 + 16 * 64, BufferUsages::UNIFORM | BufferUsages::COPY_DST);
        let output = make(bytes, BufferUsages::STORAGE | BufferUsages::COPY_SRC);
        let readback = make(bytes, BufferUsages::MAP_READ | BufferUsages::COPY_DST);
        let group = device.create_bind_group(&BindGroupDescriptor {
            label: Some("Motion layers"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: input.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: output.as_entire_binding(),
                },
            ],
        });
        Self {
            bytes,
            input,
            output,
            readback,
            group,
        }
    }
    fn paint(
        &self,
        g: &Gpu,
        pipeline: &ComputePipeline,
        frame: &MotionFrame,
        w: u32,
        h: u32,
    ) -> Result<image::RgbaImage> {
        let mut layers = frame.layers;
        for l in &mut layers[..frame.count as usize] {
            l[7] *= frame.seconds;
        }
        g.queue.write_buffer(
            &self.input,
            0,
            bytemuck::cast_slice(&[w, h, frame.count, frame.seed]),
        );
        g.queue
            .write_buffer(&self.input, 16, bytemuck::cast_slice(&layers));
        let mut cmd = g.device.create_command_encoder(&Default::default());
        {
            let mut pass = cmd.begin_compute_pass(&Default::default());
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &self.group, &[]);
            pass.dispatch_workgroups(w.div_ceil(16), h.div_ceil(16), 1);
        }
        cmd.copy_buffer_to_buffer(&self.output, 0, &self.readback, 0, self.bytes);
        let (tx, rx) = mpsc::channel();
        cmd.map_buffer_on_submit(&self.readback, MapMode::Read, .., move |r| {
            let _ = tx.send(r);
        });
        let submission = g.queue.submit([cmd.finish()]);
        let timeout = Duration::from_millis(350);
        g.device.poll(PollType::Wait {
            submission_index: Some(submission),
            timeout: Some(timeout),
        })?;
        rx.recv_timeout(timeout)??;
        let data = self.readback.slice(..).get_mapped_range()?.to_vec();
        self.readback.unmap();
        image::RgbaImage::from_raw(w, h, data).context("Motion readback size")
    }
}

// Drop these before worker exit. WGPU uses its own thread-local state
// during buffer destruction, so a TLS destructor cannot own the buffers.
#[derive(Default)]
pub(crate) struct MotionShapes(Option<Scratchpad>);
impl MotionShapes {
    pub(crate) fn paint(
        &mut self,
        frame: &MotionFrame,
        w: u32,
        h: u32,
    ) -> Result<image::RgbaImage> {
        ensure!(
            (1..=16).contains(&frame.count) && (1..=4096).contains(&w) && (1..=4096).contains(&h)
        );
        ensure!(frame.layers[..frame.count as usize]
            .iter()
            .all(|l| [0., 6., 7., 8.].contains(&l[0])
                && l.iter().all(|x| x.is_finite() && x.abs() <= 1e6)));
        let g = gpu()?;
        static PIPE: OnceLock<Result<ComputePipeline, String>> = OnceLock::new();
        let pipeline = PIPE
            .get_or_init(|| {
                let scope = g.device.push_error_scope(ErrorFilter::Validation);
                let module = g.device.create_shader_module(ShaderModuleDescriptor {
                    label: Some("Producer Motion"),
                    source: ShaderSource::Wgsl(Cow::Borrowed(include_str!("motion_shapes.wgsl"))),
                });
                let pipe = g
                    .device
                    .create_compute_pipeline(&ComputePipelineDescriptor {
                        label: Some("Producer Motion shapes"),
                        layout: None,
                        module: &module,
                        entry_point: Some("paint"),
                        compilation_options: Default::default(),
                        cache: None,
                    });
                match pollster::block_on(scope.pop()) {
                    Some(e) => Err(e.to_string()),
                    None => Ok(pipe),
                }
            })
            .as_ref()
            .map_err(|e| anyhow!("{e}"))?;
        let slot = &mut self.0;
        let bytes = 4 * u64::from(w) * u64::from(h);
        if slot.as_ref().is_none_or(|s| s.bytes != bytes) {
            *slot = Some(Scratchpad::new(&g.device, pipeline, bytes));
        }
        let result = slot.as_ref().unwrap().paint(g, pipeline, frame, w, h);
        if result.is_err() {
            *slot = None;
        }
        result
    }
}

#[cfg(test)]
#[test]
#[ignore = "Requires the Windows DX12 renderer"]
fn windows_motion_shape_equivalence() -> Result<()> {
    let mut frame = MotionFrame {
        seed: 321,
        seconds: 0.,
        count: 4,
        layers: [[0.; 16]; 16],
    };
    for (i, k) in [0., 6., 7., 8.].into_iter().enumerate() {
        frame.layers[i] = [
            k,
            0.2 + 0.15 * i as f32,
            0.45,
            0.3,
            17.,
            0.83,
            0.41,
            0.93,
            0.8,
            0.3,
            0.1,
            0.7,
            0.8,
            0.8,
            0.2,
            i as f32,
        ];
    }
    let mut renderer = MotionShapes::default();
    for (w, h) in [(481, 270), (270, 481), (1920, 1080), (1080, 1920)] {
        for t in [0., 0.71] {
            frame.seconds = t;
            let now = std::time::Instant::now();
            let actual = renderer.paint(&frame, w, h)?;
            let gpu_time = now.elapsed();
            let cpu = std::time::Instant::now();
            let reference = frame.pixels(w, h)?;
            let cpu_time = cpu.elapsed();
            let error = actual
                .iter()
                .zip(reference.iter())
                .map(|(a, b)| a.abs_diff(*b) as u64)
                .sum::<u64>() as f64
                / actual.len() as f64;
            eprintln!("Motion {w}x{h} DX12 {gpu_time:?} CPU {cpu_time:?} mean delta {error}");
            ensure!(error < 0.1);
        }
    }
    frame.layers[0][0] = 2.;
    ensure!(renderer.paint(&frame, 1080, 1920).is_err());
    Ok(())
}
