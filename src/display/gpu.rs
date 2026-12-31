//! Render on an existing wgpu 30 device. All textures, encoder and queue must
//! belong to that device. No readbacks, native handles, or extra GPU queues.
use super::{LEFT, OUTPUT, Optics, PORTRAIT, SHADER};
use std::io;
use wgpu::*;

/// Render target format for each eye. Supply SDR color values.
pub const EYE_FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;

/// A persistent stereo render target and fullscreen pass for one display.
pub struct StereoOutput {
    views: [TextureView; 2],
    config: Buffer,
    pipeline: RenderPipeline,
    inputs: BindGroup,
    /// The left picture in place of both.
    mono: BindGroup,
    format: TextureFormat,
}
impl StereoOutput {
    /// Allocate two 1080×2160 SDR render targets on the host's device.
    pub fn new(device: &Device, format: TextureFormat) -> io::Result<Self> {
        let eye = || {
            device.create_texture(&TextureDescriptor {
                label: Some("ELF-MN1 eye"),
                size: Extent3d {
                    width: PORTRAIT[0],
                    height: PORTRAIT[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: EYE_FORMAT,
                usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        Self::from_textures(device, format, [&eye(), &eye()])
    }
    /// Bind existing left/right single-sample SDR textures. Each full texture
    /// maps to the portrait aperture. Supply a projection with aspect 1:2.
    /// Rebuild only when swapping texture allocations or changing output format.
    pub fn from_textures(
        device: &Device,
        format: TextureFormat,
        eyes: [&Texture; 2],
    ) -> io::Result<Self> {
        if !matches!(
            format,
            TextureFormat::Bgra8Unorm | TextureFormat::Rgba8Unorm
        ) || eyes.iter().any(|t| {
            t.dimension() != TextureDimension::D2
                || t.sample_count() != 1
                || t.depth_or_array_layers() != 1
                || !matches!(
                    t.format(),
                    TextureFormat::Bgra8Unorm | TextureFormat::Rgba8Unorm
                )
                || !t.usage().contains(TextureUsages::TEXTURE_BINDING)
        }) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected sampleable 2D SDR eyes and RGBA8/BGRA8 unorm output",
            ));
        }
        let views = eyes.map(|t| t.create_view(&Default::default()));
        let config = device.create_buffer(&BufferDescriptor {
            label: Some("lens model"),
            size: 96,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("ELF-MN1 lens"),
            source: ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("ELF-MN1 stereo"),
            layout: None,
            vertex: VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                targets: &[Some(format.into())],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let clamp = device.create_sampler(&SamplerDescriptor {
            min_filter: FilterMode::Linear,
            mag_filter: FilterMode::Linear,
            ..Default::default()
        });
        let bind = |label, left, right| {
            device.create_bind_group(&BindGroupDescriptor {
                label: Some(label),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: config.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: BindingResource::TextureView(left),
                    },
                    BindGroupEntry {
                        binding: 2,
                        resource: BindingResource::TextureView(right),
                    },
                    BindGroupEntry {
                        binding: 3,
                        resource: BindingResource::Sampler(&clamp),
                    },
                ],
            })
        };
        let inputs = bind("stereo inputs", &views[0], &views[1]);
        let mono = bind("mono inputs", &views[0], &views[0]);
        Ok(Self {
            views,
            config,
            pipeline,
            inputs,
            mono,
            format,
        })
    }
    /// Left and right color attachments. Use the source textures' usage and format.
    pub fn eyes(&self) -> &[TextureView; 2] {
        &self.views
    }

    /// Append the optical pass after drawing both eyes. Submit before encoding
    /// another frame with this output. The caller owns submission and presentation.
    pub fn encode(
        &self,
        queue: &Queue,
        encoder: &mut CommandEncoder,
        target: &Texture,
        optics: Optics,
    ) -> io::Result<()> {
        self.compose(queue, encoder, target, optics, &self.inputs)
    }

    /// Like [Self::encode], but show the left attachment to both eyes. What is
    /// in the right one doesn't matter, so only the left needs drawing.
    pub fn encode_mono(
        &self,
        queue: &Queue,
        encoder: &mut CommandEncoder,
        target: &Texture,
        optics: Optics,
    ) -> io::Result<()> {
        self.compose(queue, encoder, target, optics, &self.mono)
    }

    fn compose(
        &self,
        queue: &Queue,
        encoder: &mut CommandEncoder,
        target: &Texture,
        optics: Optics,
        inputs: &BindGroup,
    ) -> io::Result<()> {
        if [target.width(), target.height()] != OUTPUT
            || target.format() != self.format
            || target.sample_count() != 1
            || target.depth_or_array_layers() != 1
            || target.mip_level_count() != 1
            || target.dimension() != TextureDimension::D2
            || !target.usage().contains(TextureUsages::RENDER_ATTACHMENT)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected a matching 3840×2160 single-sample render target",
            ));
        }
        let mut data = [0; 96];
        for (chunk, v) in data
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(optics.uniforms().into_iter().flatten())
        {
            chunk.copy_from_slice(&v.to_le_bytes());
        }
        queue.write_buffer(&self.config, 0, &data);
        let view = target.create_view(&Default::default());
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("ELF-MN1 aperture"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(Color::BLACK),
                    store: StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_scissor_rect(LEFT, 0, PORTRAIT[0], PORTRAIT[1]);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, inputs, &[]);
        pass.draw(0..3, 0..1);
        Ok(())
    }
}
