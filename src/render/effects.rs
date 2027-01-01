//! The passes that turn flat text into the picture of a tube.

use std::ops::Range;

use bytemuck::{Pod, Zeroable};

use super::damage::{Fading, union};
use super::scene::Scene;
use super::text::linear;
use super::{Gpu, Moment, PICTURE, picture};
use crate::config::Effects;
use crate::frame::{Afterglow, fade_time, glow_time};
use crate::geometry::Curvature;
use crate::tube::Beam;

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
    loss: f32,
    mask: f32,
    beam: [f32; 2],
    brightness: f32,
    unused: f32,
    line: [f32; 4],
}

pub(super) struct EffectPasses {
    effects: Effects,
    settings: wgpu::Buffer,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    fade: wgpu::RenderPipeline,
    light: wgpu::RenderPipeline,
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
    afterglow: Option<wgpu::TextureView>,
    fading: Fading,
    /// The last finished picture, unless every picture is new everywhere anyway.
    finished: Option<wgpu::TextureView>,
    /// Glow pictures; the blurred result is in the first one.
    glow: [wgpu::TextureView; 2],
    /// Reads the text.
    light: wgpu::BindGroup,
    shrink: wgpu::BindGroup,
    blur_x: wgpu::BindGroup,
    blur_y: wgpu::BindGroup,
    glass: wgpu::BindGroup,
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
        let pipeline = |entry_point, target: wgpu::ColorTargetState| {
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
                    targets: &[Some(target)],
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
        let combined = |color, alpha| wgpu::ColorTargetState {
            blend: Some(wgpu::BlendState { color, alpha }),
            ..AFTERGLOW.into()
        };
        let subtract = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::Constant,
            operation: wgpu::BlendOperation::ReverseSubtract,
        };
        let brighter = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Max,
        };
        Self {
            fade: pipeline("fade", combined(subtract, subtract)),
            light: pipeline("light", combined(brighter, wgpu::BlendComponent::REPLACE)),
            shrink: pipeline("shrink", PICTURE.into()),
            blur_x: pipeline("blur_x", PICTURE.into()),
            blur_y: pipeline("blur_y", PICTURE.into()),
            glass: pipeline("glass", format.into()),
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

    /// Draws the finished picture of `scene`, whose text was drawn already. The text is
    /// different in the rows `changed` since the last time.
    pub fn draw(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        moment: &Moment,
        scene: &Scene<'_>,
        changed: Range<u32>,
        target: &wgpu::TextureView,
    ) {
        let effects = &self.effects;
        let (decay, loss) = match moment.afterglow {
            Afterglow::Clear => (0.0, 0.0),
            Afterglow::Fade(elapsed) => {
                let time = fade_time(effects.persistence).as_secs_f32().max(1e-3);
                let steps = elapsed.as_secs_f32() / time;
                // The loss ends the fade, which would only slow down otherwise.
                (f64::from(-steps).exp(), 0.004 * steps)
            }
        };
        let (width, height) = self.targets.size;
        let curvature = Curvature::new(effects.curvature);
        let period = scene.scanline.max(2) as f32;
        let line = |channel: usize| linear(scene.light[channel]) as f32;
        let settings = Settings {
            size: [width as f32, height as f32],
            seconds: moment.seconds,
            period,
            bulge: curvature.bulge(),
            scanlines: effects.scanlines.get(),
            glow: effects.glow.get(),
            vignette: effects.vignette.get(),
            noise: effects.noise.get(),
            flicker: effects.flicker.get(),
            loss,
            mask: effects.mask.get(),
            beam: [moment.beam.width, moment.beam.height],
            brightness: moment.beam.brightness,
            unused: 0.0,
            line: [line(0), line(1), line(2), 1.0],
        };
        gpu.queue
            .write_buffer(&self.settings, 0, bytemuck::bytes_of(&settings));

        let targets = &mut self.targets;
        let mut rows = changed;
        if let Some(afterglow) = &targets.afterglow {
            rows = match moment.afterglow {
                Afterglow::Clear => targets.fading.clear(rows),
                Afterglow::Fade(elapsed) => {
                    let lasting = glow_time(effects.persistence);
                    targets.fading.pass(elapsed, rows, lasting)
                }
            };
            if let Some(mut pass) = cover(encoder, afterglow, width, rows.clone()) {
                pass.set_blend_constant(wgpu::Color {
                    r: decay,
                    g: decay,
                    b: decay,
                    a: decay,
                });
                paint(&mut pass, &self.fade, &targets.light);
                paint(&mut pass, &self.light, &targets.light);
            }
        }
        let mut touched = rows.clone();
        if effects.glow.is_on() && !rows.is_empty() {
            let [first, second] = &targets.glow;
            let (width, small) = (first.texture().width(), first.texture().height());
            let around = |rows: Range<u32>, more: u32| {
                rows.start.saturating_sub(more)..(rows.end + more).min(small)
            };
            // Each pixel is made of some rows next to it as well.
            let lit = around(rows.start / GLOW_SCALE..rows.end.div_ceil(GLOW_SCALE), 2);
            let halo = around(lit.clone(), blur_reach(period));
            for (pipeline, bindings, target, rows) in [
                (&self.shrink, &targets.shrink, first, &lit),
                (&self.blur_x, &targets.blur_x, second, &lit),
                (&self.blur_y, &targets.blur_y, first, &halo),
            ] {
                if let Some(mut pass) = cover(encoder, target, width, rows.clone()) {
                    paint(&mut pass, pipeline, bindings);
                }
            }
            // Where the blurred picture is different, enlarged to the whole size.
            let full = |row: u32| u64::from(row) * u64::from(height);
            let small = u64::from(small);
            let first = full(halo.start.saturating_sub(1)) / small;
            let last = full(halo.end + 1).div_ceil(small).min(height.into());
            touched = union(touched, first as u32..last as u32);
        }
        // Most of a picture usually stays the same, and copying is faster than drawing it.
        let moving = moment.beam != Beam::FULL;
        let animated = moving || effects.noise.is_on() || effects.flicker.is_on();
        let can_copy = target
            .texture()
            .usage()
            .contains(wgpu::TextureUsages::COPY_DST);
        if animated || !can_copy {
            targets.finished = None;
            if let Some(mut pass) = cover(encoder, target, width, 0..height) {
                paint(&mut pass, &self.glass, &targets.glass);
            }
            return;
        }
        let rows = if targets.finished.is_some() {
            curvature.rows_in_window(&touched, height)
        } else {
            0..height
        };
        let finished = targets.finished.get_or_insert_with(|| {
            let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
            picture(gpu, target.texture().format(), (width, height), usage)
                .create_view(&wgpu::TextureViewDescriptor::default())
        });
        if let Some(mut pass) = cover(encoder, finished, width, rows) {
            paint(&mut pass, &self.glass, &targets.glass);
        }
        encoder.copy_texture_to_texture(
            finished.texture().as_image_copy(),
            target.texture().as_image_copy(),
            finished.texture().size(),
        );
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
        let afterglow = effects.persistence.is_on().then(|| view(AFTERGLOW, size));
        let small = if effects.glow.is_on() {
            (size.0.div_ceil(GLOW_SCALE), size.1.div_ceil(GLOW_SCALE))
        } else {
            (1, 1)
        };
        let glow = [view(PICTURE, small), view(PICTURE, small)];
        // Without afterglow the later passes read the text directly.
        let source = afterglow.as_ref().unwrap_or(&text);
        Self {
            size,
            light: bind(&text, &text),
            shrink: bind(source, &text),
            blur_x: bind(&glow[0], &text),
            blur_y: bind(&glow[1], &text),
            glass: bind(source, &glow[0]),
            text,
            afterglow,
            fading: Fading::default(),
            finished: None,
            glow,
        }
    }
}

/// Starts a pass that draws to some rows of `target` and keeps the others.
fn cover<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    target: &wgpu::TextureView,
    width: u32,
    rows: Range<u32>,
) -> Option<wgpu::RenderPass<'a>> {
    if rows.is_empty() {
        return None;
    }
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("effect"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    });
    pass.set_scissor_rect(0, rows.start, width, rows.end - rows.start);
    Some(pass)
}

/// Draws to everything a pass may draw to.
fn paint(
    pass: &mut wgpu::RenderPass<'_>,
    pipeline: &wgpu::RenderPipeline,
    bindings: &wgpu::BindGroup,
) {
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, bindings, &[]);
    pass.draw(0..3, 0..1);
}

/// How many rows on each side the blur mixes. Must match `blur` in `effects.wgsl`, where
/// rounding may be different.
fn blur_reach(period: f32) -> u32 {
    let sigma = (period * 0.75).clamp(1.5, 9.0);
    (sigma * 2.7).ceil() as u32 + 1
}
