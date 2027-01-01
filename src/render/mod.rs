//! Drawing with the GPU.

mod atlas;
mod effects;
mod scene;
mod text;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tracing::{info, warn};

pub use atlas::Glyphs;
use effects::EffectPasses;
pub use scene::{Overlay, Scene};
use text::TextPass;

use crate::config::Effects;
use crate::frame::Afterglow;

/// Format of all intermediate pictures: blending and filtering happen in linear light.
const PICTURE: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("no usable Vulkan device")]
    Adapter(#[from] wgpu::RequestAdapterError),
    #[error("cannot open the GPU")]
    Device(#[from] wgpu::RequestDeviceError),
    #[error("cannot draw to the window")]
    Surface(#[from] wgpu::CreateSurfaceError),
    #[error("the window offers no sRGB colour format")]
    NoFormat,
    #[error("cannot read the picture back: {0}")]
    Readback(String),
}

/// A connection to the GPU.
#[derive(Debug, Clone)]
pub struct Gpu {
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// An error or loss was reported. Using a surface afterwards can end the program.
    failed: Arc<AtomicBool>,
}

impl Gpu {
    /// Opens the GPU, one that can draw to `surface` if given.
    pub fn open(
        instance: &wgpu::Instance,
        surface: Option<&wgpu::Surface<'_>>,
    ) -> Result<Self, RenderError> {
        pollster::block_on(async {
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    // A terminal does not need a power-hungry discrete GPU.
                    power_preference: wgpu::PowerPreference::LowPower,
                    compatible_surface: surface,
                    ..Default::default()
                })
                .await?;
            let info = adapter.get_info();
            info!(name = info.name, driver = info.driver, "GPU");
            let limits = wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits());
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    label: Some("krt"),
                    required_limits: limits,
                    memory_hints: wgpu::MemoryHints::MemoryUsage,
                    ..Default::default()
                })
                .await?;
            Ok(Self {
                adapter,
                device,
                queue,
                failed: Arc::default(),
            })
        })
    }

    /// Opens a GPU without any window.
    pub fn headless() -> Result<Self, RenderError> {
        let instance = wgpu::Instance::new(instance_descriptor());
        Self::open(&instance, None)
    }

    /// Calls `report` from any thread when the GPU stops working, e.g. after a reset, or
    /// reports an error. Without this, wgpu ends the program on errors.
    pub fn on_loss(&self, report: impl Fn() + Send + Sync + 'static) {
        let failed = Arc::clone(&self.failed);
        let report = Arc::new(move || {
            failed.store(true, Ordering::Release);
            report();
        });
        let report_error = Arc::clone(&report);
        self.device
            .on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
                warn!(%error, "the GPU reported an error");
                report_error();
            }));
        self.device
            .set_device_lost_callback(move |reason, message| {
                warn!(?reason, message, "the GPU connection is lost");
                report();
            });
    }

    /// Whether this connection has to be replaced before drawing again.
    pub fn has_failed(&self) -> bool {
        self.failed.load(Ordering::Acquire)
    }

    pub fn max_texture_size(&self) -> u32 {
        self.device.limits().max_texture_dimension_2d
    }
}

pub fn instance_descriptor() -> wgpu::InstanceDescriptor {
    wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    }
}

/// An RGBA picture in main memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Image {
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let start = 4 * (y * self.width + x) as usize;
        let mut pixel = [0; 4];
        pixel.copy_from_slice(&self.rgba[start..start + 4]);
        pixel
    }
}

/// What the effects need to know about the time of a frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Moment {
    /// Running time, for animated effects.
    pub seconds: f32,
    pub afterglow: Afterglow,
}

impl Default for Moment {
    fn default() -> Self {
        Self {
            seconds: 0.0,
            afterglow: Afterglow::Clear,
        }
    }
}

/// Draws scenes onto textures of one format and size.
pub struct Renderer {
    gpu: Gpu,
    size: (u32, u32),
    text: TextPass,
    /// Absent if every effect is off; text is then drawn directly.
    effects: Option<EffectPasses>,
}

impl Renderer {
    /// `format` is the format of the textures given to [`Renderer::draw`].
    pub fn new(gpu: Gpu, format: wgpu::TextureFormat, size: (u32, u32), effects: Effects) -> Self {
        let effects =
            (effects != Effects::NONE).then(|| EffectPasses::new(&gpu, format, size, effects));
        let text_format = if effects.is_some() { PICTURE } else { format };
        Self {
            text: TextPass::new(&gpu, text_format),
            size,
            effects,
            gpu,
        }
    }

    pub fn resize(&mut self, size: (u32, u32)) {
        self.size = size;
        if let Some(effects) = &mut self.effects {
            effects.resize(&self.gpu, size);
        }
    }

    pub fn draw(
        &mut self,
        scene: &Scene,
        glyphs: &mut Glyphs,
        moment: &Moment,
        target: &wgpu::TextureView,
    ) {
        let gpu = &self.gpu;
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let text_target = match &self.effects {
            Some(effects) => effects.text_target(),
            None => target,
        };
        self.text
            .draw(gpu, &mut encoder, scene, glyphs, self.size, text_target);
        if let Some(effects) = &mut self.effects {
            effects.draw(gpu, &mut encoder, moment, scene.scanline, target);
        }
        gpu.queue.submit([encoder.finish()]);
    }
}

/// Draws only the text, as a reference for comparisons.
pub fn draw_plain(
    gpu: &Gpu,
    scene: &Scene,
    glyphs: &mut Glyphs,
    size: (u32, u32),
    target: &wgpu::TextureView,
) {
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    TextPass::new(gpu, PICTURE).draw(gpu, &mut encoder, scene, glyphs, size, target);
    gpu.queue.submit([encoder.finish()]);
}

/// A texture that can be drawn to and read back.
pub struct Offscreen {
    texture: wgpu::Texture,
    pub view: wgpu::TextureView,
}

impl Offscreen {
    pub const FORMAT: wgpu::TextureFormat = PICTURE;

    pub fn new(gpu: &Gpu, size: (u32, u32)) -> Self {
        let texture = picture(
            gpu,
            PICTURE,
            size,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        );
        Self {
            view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
            texture,
        }
    }

    pub fn read(&self, gpu: &Gpu) -> Result<Image, RenderError> {
        let (width, height) = (self.texture.width(), self.texture.height());
        let stride = (4 * width).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: u64::from(stride) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            self.texture.size(),
        );
        gpu.queue.submit([encoder.finish()]);
        buffer.map_async(wgpu::MapMode::Read, .., |_| {});
        let readback = |error: &dyn std::fmt::Display| RenderError::Readback(error.to_string());
        gpu.device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(10)),
            })
            .map_err(|error| readback(&error))?;
        let mapped = buffer
            .get_mapped_range(..)
            .map_err(|error| readback(&error))?;
        let rgba = mapped
            .chunks_exact(stride as usize)
            .flat_map(|row| &row[..4 * width as usize])
            .copied()
            .collect();
        Ok(Image {
            width,
            height,
            rgba,
        })
    }
}

fn picture(
    gpu: &Gpu,
    format: wgpu::TextureFormat,
    (width, height): (u32, u32),
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("picture"),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}
