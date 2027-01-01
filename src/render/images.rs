//! Images among the text.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;
use std::time::{Duration, Instant};

use bytemuck::{Pod, Zeroable};
use tracing::{debug, warn};

use super::Gpu;
use super::scene::{Layer, Outline, Scene, ScenePicture};
use super::text::linear;
use crate::graphics::{Pixels, Sampling};

/// How often all pixels of the window may be read from images for one frame. A photo that is
/// shrunk to an eighth needs 64 reads for each pixel it covers; without a limit, a thousand
/// pictures on top of each other would stop the computer.
const MAX_COVER: f64 = 96.0;
/// Memory of textures that are kept while their images are out of view.
const MAX_HIDDEN: usize = 64 << 20;
/// Time before the GPU is asked again for memory that it did not have.
const RETRY: Duration = Duration::from_secs(1);

/// Must match `Settings` in `image.wgsl`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct Settings {
    surface: [f32; 2],
    mono: f32,
    unused: f32,
    phosphor: [f32; 4],
}

/// Must match `Picture` in `image.wgsl`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct Instance {
    position: [f32; 2],
    size: [f32; 2],
    source: [f32; 2],
    source_size: [f32; 2],
    sampling: u32,
}

/// One picture that is ready to be drawn.
struct Draw {
    layer: Layer,
    image: u64,
    /// Left, top, width and height in pixels.
    clip: [u32; 4],
}

/// Pixels on the GPU.
struct Texture {
    /// Nothing if it refused them at this time.
    bindings: Result<wgpu::BindGroup, Instant>,
    bytes: usize,
}

pub(super) struct ImagePass {
    pipeline: wgpu::RenderPipeline,
    settings: wgpu::Buffer,
    common: wgpu::BindGroup,
    layout: wgpu::BindGroupLayout,
    instances: wgpu::Buffer,
    /// By the key of the pixels.
    textures: HashMap<u64, Texture>,
    draws: Vec<Draw>,
}

impl ImagePass {
    pub fn new(gpu: &Gpu, format: wgpu::TextureFormat) -> Self {
        let device = &gpu.device;
        let shader = device.create_shader_module(wgpu::include_wgsl!("image.wgsl"));
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("images"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Instance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x2, 1 => Float32x2, 2 => Float32x2, 3 => Float32x2, 4 => Uint32
                    ],
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let settings = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("image settings"),
            size: size_of::<Settings>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let common = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("images"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: settings.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        Self {
            layout: pipeline.get_bind_group_layout(1),
            pipeline,
            settings,
            common,
            instances: instance_buffer(gpu, 1),
            textures: HashMap::new(),
            draws: Vec::new(),
        }
    }

    /// When there may be memory for images that could not be drawn.
    pub fn retry_at(&self) -> Option<Instant> {
        let refused = self.textures.values();
        let refused = refused.filter_map(|texture| texture.bindings.as_ref().err());
        refused.min().map(|at| *at + RETRY)
    }

    /// Copies what is needed for `scene` to the GPU, and frees what is not needed any more.
    /// Returns whether an image can be drawn now that could not be drawn before.
    pub fn prepare(&mut self, gpu: &Gpu, scene: &Scene<'_>, size: (u32, u32)) -> bool {
        let mut recovered = false;
        self.draws.clear();
        let old = &mut self.textures;
        let mut textures: HashMap<u64, Texture> = HashMap::new();
        let mut instances = Vec::new();
        for (picture, clip) in affordable(&scene.pictures, size) {
            let key = picture.outline.image;
            let texture = textures.entry(key).or_insert_with(|| {
                let old = old.remove(&key);
                let refused = old.as_ref().and_then(|old| old.bindings.as_ref().err());
                let again = refused.is_some_and(|at| at.elapsed() >= RETRY);
                if let Some(old) = old
                    && !again
                {
                    return old;
                }
                let bindings = upload(gpu, &self.layout, picture.pixels);
                recovered |= again && bindings.is_ok();
                Texture {
                    bindings,
                    bytes: picture.pixels.rgba.len(),
                }
            });
            if texture.bindings.is_err() {
                continue;
            }
            instances.push(Instance {
                position: picture.outline.position,
                size: picture.outline.size,
                source: picture.outline.source.0,
                source_size: picture.outline.source.1,
                sampling: match picture.outline.sampling {
                    Sampling::Smooth => 0,
                    Sampling::Separate => 1,
                    Sampling::Nearest => 2,
                },
            });
            self.draws.push(Draw {
                layer: picture.outline.layer,
                image: picture.outline.image,
                clip,
            });
        }
        // Scrolling back to an image should not need copying it again.
        for key in worth_keeping(&scene.images, |key| {
            let texture = old.get(&key).filter(|texture| texture.bindings.is_ok());
            texture.map(|texture| texture.bytes)
        }) {
            textures.extend(old.remove_entry(&key));
        }
        self.textures = textures;
        if instances.is_empty() {
            return recovered;
        }
        let color = scene.only_color.unwrap_or_default();
        let [r, g, b] = color.map(|channel| linear(channel) as f32);
        let settings = Settings {
            surface: [size.0 as f32, size.1 as f32],
            mono: if scene.only_color.is_some() { 1.0 } else { 0.0 },
            unused: 0.0,
            phosphor: [r, g, b, 1.0],
        };
        gpu.queue
            .write_buffer(&self.settings, 0, bytemuck::bytes_of(&settings));
        let bytes: &[u8] = bytemuck::cast_slice(&instances);
        if bytes.len() as u64 > self.instances.size() {
            self.instances = instance_buffer(gpu, instances.len().next_power_of_two());
        }
        gpu.queue.write_buffer(&self.instances, 0, bytes);
        recovered
    }

    /// Draws the prepared pictures of one layer, as far as they are in some `rows` of pixels.
    /// The pass is limited to these rows afterwards.
    pub fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        layer: Layer,
        width: u32,
        rows: &Range<u32>,
    ) {
        let draws = (0u32..).zip(&self.draws);
        let mut draws = draws.filter(|(_, draw)| draw.layer == layer).peekable();
        if draws.peek().is_none() {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.common, &[]);
        pass.set_vertex_buffer(0, self.instances.slice(..));
        for (index, draw) in draws {
            let [x, y, width, height] = draw.clip;
            let (top, bottom) = (y.max(rows.start), (y + height).min(rows.end));
            if top >= bottom {
                continue;
            }
            let texture = self.textures.get(&draw.image);
            let Some(bindings) = texture.and_then(|texture| texture.bindings.as_ref().ok()) else {
                continue;
            };
            pass.set_bind_group(1, bindings, &[]);
            pass.set_scissor_rect(x, top, width, bottom - top);
            pass.draw(0..4, index..index + 1);
        }
        pass.set_scissor_rect(0, rows.start, width, rows.end - rows.start);
    }
}

/// Chooses images whose textures stay while they are out of view.
fn worth_keeping(images: &[u64], size: impl Fn(u64) -> Option<usize>) -> Vec<u64> {
    let mut room = MAX_HIDDEN;
    let fits = |key: &u64| {
        let Some(left) = size(*key).and_then(|size| room.checked_sub(size)) else {
            return false;
        };
        room = left;
        true
    };
    images.iter().copied().filter(fits).collect()
}

/// The pictures that are visible, lowest first, with where they may be drawn. If there are too
/// many, the lowest ones are missing.
fn affordable<'a, 'b>(
    pictures: &'b [ScenePicture<'a>],
    size: (u32, u32),
) -> Vec<(&'b ScenePicture<'a>, [u32; 4])> {
    let mut left = MAX_COVER * f64::from(size.0) * f64::from(size.1);
    let mut chosen = Vec::new();
    for picture in pictures.iter().rev() {
        let Some(clip) = clip(picture, size) else {
            continue;
        };
        left -= f64::from(clip[2]) * f64::from(clip[3]) * reads(picture);
        if left < 0.0 && !chosen.is_empty() {
            debug!("too many pictures on top of each other");
            break;
        }
        chosen.push((picture, clip));
    }
    chosen.reverse();
    chosen
}

/// How often the image is read for each pixel. Must match `average` in `image.wgsl`.
fn reads(picture: &ScenePicture<'_>) -> f64 {
    let Outline {
        size,
        source,
        sampling,
        ..
    } = &picture.outline;
    if *sampling == Sampling::Nearest {
        return 1.0;
    }
    let taps = |axis: usize| f64::from((source.1[axis] / size[axis]).ceil().clamp(1.0, 8.0));
    taps(0) * taps(1)
}

/// Where the picture may be drawn, unless that is nowhere.
fn clip(picture: &ScenePicture<'_>, size: (u32, u32)) -> Option<[u32; 4]> {
    let within = |range: &Range<u32>, limit: u32| {
        let (from, to) = (range.start.min(limit), range.end.min(limit));
        (from < to).then(|| (from, to - from))
    };
    let (x, width) = within(&picture.outline.clip.0, size.0)?;
    let (y, height) = within(&picture.outline.clip.1, size.1)?;
    Some([x, y, width, height])
}

/// Copies an image to the GPU. If that is not possible, the error is the time.
fn upload(
    gpu: &Gpu,
    layout: &wgpu::BindGroupLayout,
    pixels: &Pixels,
) -> Result<wgpu::BindGroup, Instant> {
    try_upload(gpu, layout, pixels).ok_or_else(Instant::now)
}

fn try_upload(
    gpu: &Gpu,
    layout: &wgpu::BindGroupLayout,
    pixels: &Pixels,
) -> Option<wgpu::BindGroup> {
    let size = wgpu::Extent3d {
        width: pixels.width,
        height: pixels.height,
        depth_or_array_layers: 1,
    };
    let limit = gpu.max_texture_size();
    let row = (4 * size.width).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let bytes = u64::from(row) * u64::from(size.height);
    let too_large = bytes > gpu.device.limits().max_buffer_size;
    if size.width > limit || size.height > limit || too_large {
        debug!(
            size.width,
            size.height, limit, "an image is too large for the GPU"
        );
        return None;
    }
    // Running out of memory must not end the terminal. Writing to the texture through the queue
    // would: its own buffers cannot be refused.
    let scope = gpu.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("image"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("image"),
        size: bytes,
        usage: wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: true,
    });
    if let Some(error) = pollster::block_on(scope.pop()) {
        warn!(%error, "an image is not shown");
        return None;
    }
    match buffer.get_mapped_range_mut(..) {
        Ok(mut view) => {
            let pixels = premultiplied(pixels);
            let rows = pixels.chunks_exact(4 * size.width as usize);
            for (start, pixels) in (0..).step_by(row as usize).zip(rows) {
                view.slice(start..start + pixels.len())
                    .copy_from_slice(pixels);
            }
        }
        Err(error) => {
            warn!(%error, "an image is not shown");
            return None;
        }
    }
    buffer.unmap();
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    encoder.copy_buffer_to_texture(
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        },
        texture.as_image_copy(),
        size,
    );
    // At once, so that the buffers of several images do not add up.
    gpu.queue.submit([encoder.finish()]);
    Some(gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("image"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(
                &texture.create_view(&wgpu::TextureViewDescriptor::default()),
            ),
        }],
    }))
}

/// Multiplies colours with alpha, in linear light. Otherwise the colour of transparent pixels
/// would show at the edges of scaled images.
fn premultiplied(pixels: &Pixels) -> Cow<'_, [u8]> {
    if pixels.opaque {
        return Cow::Borrowed(&pixels.rgba);
    }
    let rgba = &pixels.rgba;
    let (pixels, _) = rgba.as_chunks::<4>();
    let light: Vec<f64> = (0..=255).map(linear).collect();
    // Images use few different values of alpha and colour compared to their number of pixels.
    let mut table: Vec<Option<[u8; 256]>> = vec![None; 256];
    let mut out = Vec::with_capacity(rgba.len());
    for [r, g, b, a] in pixels {
        let row = table[usize::from(*a)].get_or_insert_with(|| {
            let alpha = f64::from(*a) / 255.0;
            std::array::from_fn(|channel| to_srgb(light[channel] * alpha))
        });
        out.extend([r, g, b].map(|channel| row[usize::from(*channel)]));
        out.push(*a);
    }
    Cow::Owned(out)
}

fn to_srgb(light: f64) -> u8 {
    let value = if light <= 0.003_130_8 {
        light * 12.92
    } else {
        1.055 * light.powf(1.0 / 2.4) - 0.055
    };
    (value * 255.0).round() as u8
}

fn instance_buffer(gpu: &Gpu, count: usize) -> wgpu::Buffer {
    gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("pictures"),
        size: (count * size_of::<Instance>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pictures(count: usize, source: f32, pixels: &Pixels) -> Vec<ScenePicture<'_>> {
        let outline = Outline {
            layer: Layer::Text,
            image: 1,
            position: [0.0; 2],
            size: [100.0; 2],
            clip: (0..100, 0..100),
            source: ([0.0; 2], [source; 2]),
            sampling: Sampling::Smooth,
        };
        (0..count)
            .map(|index| {
                let image = index as u64;
                let outline = Outline {
                    image,
                    ..outline.clone()
                };
                ScenePicture { outline, pixels }
            })
            .collect()
    }

    #[test]
    fn hidden_images_stay_while_there_is_room() {
        let size = |key: u64| [Some(60 << 20), None, Some(10 << 20), Some(4 << 20)][key as usize];
        assert_eq!(worth_keeping(&[0, 1, 2, 3], size), [0, 3]);
        assert_eq!(worth_keeping(&[2, 1, 0], size), [2]);
        assert!(worth_keeping(&[], size).is_empty());
    }

    #[test]
    fn the_highest_pictures_are_drawn_if_there_are_too_many() {
        let pixels = Pixels::new(1, 1, vec![0; 4]);
        let drawn = |count, source, size| -> Vec<u64> {
            let pictures = pictures(count, source, &pixels);
            let drawn = affordable(&pictures, (size, size));
            drawn
                .iter()
                .map(|(picture, _)| picture.outline.image)
                .collect()
        };
        assert_eq!(drawn(3, 1.0, 100), [0, 1, 2]);
        assert_eq!(drawn(1000, 1.0, 100), (904..1000).collect::<Vec<_>>());
        // Each of these costs as much as 64, and as 16 in a larger window.
        assert_eq!(drawn(9, 800.0, 100), [8]);
        assert_eq!(drawn(9, 800.0, 200), [3, 4, 5, 6, 7, 8]);
    }

    #[test]
    fn opaque_pixels_are_not_copied() {
        let pixels = Pixels::new(1, 1, vec![1, 2, 3, 255]);
        assert!(matches!(premultiplied(&pixels), Cow::Borrowed(_)));
    }

    #[test]
    fn transparency_dims_in_linear_light() {
        let rgba = vec![255, 128, 0, 128, 255, 255, 255, 0, 200, 100, 50, 255];
        let pixels = Pixels::new(3, 1, rgba);
        let out = premultiplied(&pixels);
        // Half the light of white is 188 in sRGB.
        assert_eq!(out[..4], [188, 93, 0, 128]);
        assert_eq!(out[4..8], [0, 0, 0, 0]);
        assert_eq!(out[8..], [200, 100, 50, 255]);
    }

    #[test]
    fn srgb_round_trip() {
        for channel in 0..=255 {
            assert_eq!(to_srgb(linear(channel)), channel);
        }
    }
}
