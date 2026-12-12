use elf_mn1_sdk::display::{PORTRAIT, desktop::RenderFrame, gpu::EYE_FORMAT};
use wgpu::*;

pub struct Scene {
    pipeline: RenderPipeline,
    inputs: [(Buffer, BindGroup); 2],
}

impl Scene {
    pub fn new(device: &Device) -> Self {
        let shader = device.create_shader_module(include_wgsl!("scene.wgsl"));
        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("three cubes"),
            layout: None,
            vertex: VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(EYE_FORMAT.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let inputs = std::array::from_fn(|_| {
            let buffer = device.create_buffer(&BufferDescriptor {
                label: Some("camera"),
                size: 32,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let group = device.create_bind_group(&BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                }],
            });
            (buffer, group)
        });
        Self { pipeline, inputs }
    }
    pub fn draw(&self, queue: &Queue, frame: RenderFrame<'_>, time: f32) {
        for (i, c) in frame.view.cameras.iter().enumerate() {
            let (buffer, group) = &self.inputs[i];
            let [x, y, z] = c.eye_mm;
            let [w, h] = c.panel_mm;
            let raw =
                [x, y, z, time, w, h, PORTRAIT[0] as f32, PORTRAIT[1] as f32].map(f32::to_le_bytes);
            queue.write_buffer(buffer, 0, raw.as_flattened());
            let mut pass = frame.encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("cubes eye"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &frame.eyes[i],
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(Color::BLACK),
                        store: StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}
