//! The passes that turn flat text into the picture of a tube.

use bytemuck::{Pod, Zeroable};

use super::{Gpu, Moment, PICTURE, picture};
use crate::config::Effects;
use crate::frame::{Afterglow, fade_time};
use crate::geometry::Curvature;

/// The glow is computed at a fraction of the size, which is faster and looks softer.
const GLOW_SCALE: u32 = 4;

/// 8 bits are too coarse for the afterglow: what it loses between two frames at a high refresh
/// rate would be rounded away.
const AFTERGLOW: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// Must match `Settings` in `effects.wgsl`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct Settings {
    size: [f32; 2],
    seconds: f32,
    period: f32,
    bulge: f32,
    scanlines: f32,
    glow: f32,
    vignette: f32,
    noise: f32,
    flicker: f32,
    decay: f32,
    loss: f32,
}

pub(super) struct EffectPasses {
    effects: Effects,
    settings: wgpu::Buffer,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    fade: wgpu::RenderPipeline,
    shrink: wgpu::RenderPipeline,
    blur_x: wgpu::RenderPipeline,
    blur_y: wgpu::RenderPipeline,
    glass: wgpu::RenderPipeline,
    targets: Targets,
}

/// Textures and bindings for one surface size.
struct Targets {
    size: (u32, u32),
    text: wgpu::TextureView,
    fading: Option<Fading>,
    /// Glow pictures; the blurred result is in the first one.
    glow: [wgpu::TextureView; 2],
    shrink: [wgpu::BindGroup; 2],
    blur_x: wgpu::BindGroup,
    blur_y: wgpu::BindGroup,
    glass: [wgpu::BindGroup; 2],
}

/// Two pictures that take turns being the old and the new afterglow.
struct Fading {
    pictures: [wgpu::TextureView; 2],
    /// `bindings[i]` reads picture `i` and is used to draw the other one.
    bindings: [wgpu::BindGroup; 2],
    newest: usize,
}

impl EffectPasses {
    pub fn new(gpu: &Gpu, format: wgpu::TextureFormat, size: (u32, u32), effects: Effects) -> Self {
        let device = &gpu.device;
        let shader = device.create_shader_module(wgpu::include_wgsl!("effects.wgsl"));
        let texture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("effects"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture(1),
                texture(2),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("effects"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |entry_point, format: wgpu::TextureFormat| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry_point),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("cover"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry_point),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(format.into())],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let settings = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("effect settings"),
            size: size_of::<Settings>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            fade: pipeline("fade", AFTERGLOW),
            shrink: pipeline("shrink", PICTURE),
            blur_x: pipeline("blur_x", PICTURE),
            blur_y: pipeline("blur_y", PICTURE),
            glass: pipeline("glass", format),
            targets: Targets::new(gpu, &layout, &settings, &sampler, size, &effects),
            effects,
            settings,
            layout,
            sampler,
        }
    }

    pub fn resize(&mut self, gpu: &Gpu, size: (u32, u32)) {
        if size != self.targets.size {
            self.targets = Targets::new(
                gpu,
                &self.layout,
                &self.settings,
                &self.sampler,
                size,
                &self.effects,
            );
        }
    }

    /// Where the text pass has to draw.
    pub fn text_target(&self) -> &wgpu::TextureView {
        &self.targets.text
    }

    /// Draws the finished picture. `period` is the height of a scanline in pixels.
    pub fn draw(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        moment: &Moment,
        period: u32,
        target: &wgpu::TextureView,
    ) {
        let effects = &self.effects;
        let (decay, loss) = match moment.afterglow {
            Afterglow::Clear => (0.0, 0.0),
            Afterglow::Fade(elapsed) => {
                let time = fade_time(effects.persistence).as_secs_f32().max(1e-3);
                let steps = elapsed.as_secs_f32() / time;
                // The loss ends the fade, which would only slow down otherwise.
                ((-steps).exp(), 0.004 * steps)
            }
        };
        let (width, height) = self.targets.size;
        let settings = Settings {
            size: [width as f32, height as f32],
            seconds: moment.seconds,
            period: period.max(2) as f32,
            bulge: Curvature::new(effects.curvature).bulge(),
            scanlines: effects.scanlines.get(),
            glow: effects.glow.get(),
            vignette: effects.vignette.get(),
            noise: effects.noise.get(),
            flicker: effects.flicker.get(),
            decay,
            loss,
        };
        gpu.queue
            .write_buffer(&self.settings, 0, bytemuck::bytes_of(&settings));

        let targets = &mut self.targets;
        let mut source = 0;
        if let Some(fading) = &mut targets.fading {
            let old = fading.newest;
            fading.newest = 1 - old;
            source = fading.newest;
            let new = &fading.pictures[fading.newest];
            cover(encoder, &self.fade, &fading.bindings[old], new);
        }
        if effects.glow.is_on() {
            let [first, second] = &targets.glow;
            cover(encoder, &self.shrink, &targets.shrink[source], first);
            cover(encoder, &self.blur_x, &targets.blur_x, second);
            cover(encoder, &self.blur_y, &targets.blur_y, first);
        }
        cover(encoder, &self.glass, &targets.glass[source], target);
    }
}

impl Targets {
    fn new(
        gpu: &Gpu,
        layout: &wgpu::BindGroupLayout,
        settings: &wgpu::Buffer,
        sampler: &wgpu::Sampler,
        size: (u32, u32),
        effects: &Effects,
    ) -> Self {
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        let view = |format, size| {
            picture(gpu, format, size, usage).create_view(&wgpu::TextureViewDescriptor::default())
        };
        let bind = |picture: &wgpu::TextureView, other: &wgpu::TextureView| {
            gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("effects"),
                layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: settings.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(picture),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(other),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                ],
            })
        };
        let text = view(PICTURE, size);
        let fading = effects.persistence.is_on().then(|| {
            let pictures = [view(AFTERGLOW, size), view(AFTERGLOW, size)];
            Fading {
                bindings: [bind(&text, &pictures[0]), bind(&text, &pictures[1])],
                pictures,
                newest: 0,
            }
        });
        let small = if effects.glow.is_on() {
            (size.0.div_ceil(GLOW_SCALE), size.1.div_ceil(GLOW_SCALE))
        } else {
            (1, 1)
        };
        let glow = [view(PICTURE, small), view(PICTURE, small)];
        // Without afterglow the later passes read the text directly.
        let sources = match &fading {
            Some(fading) => [&fading.pictures[0], &fading.pictures[1]],
            None => [&text, &text],
        };
        Self {
            size,
            shrink: sources.map(|source| bind(source, &text)),
            blur_x: bind(&glow[0], &text),
            blur_y: bind(&glow[1], &text),
            glass: sources.map(|source| bind(source, &glow[0])),
            text,
            fading,
            glow,
        }
    }
}

/// Runs one pass over the whole `target`.
fn cover(
    encoder: &mut wgpu::CommandEncoder,
    pipeline: &wgpu::RenderPipeline,
    bindings: &wgpu::BindGroup,
    target: &wgpu::TextureView,
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("effect"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, bindings, &[]);
    pass.draw(0..3, 0..1);
}
