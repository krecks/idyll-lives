//! The device: one adapter and device for the game and the previews, the
//! adapter's buffer, binding and layer limits requested, the optional features probed and taken where granted, the
//! canvas configured in the browser's preferred format, and device loss reported (it is fatal: the crash screen).
//!
//! Without a canvas (natively: tests and offline bakes) frames go to a texture of the same size.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The wgpu the renderer is built on, for the canvas' target and the passes' descriptors in crates without their own.
pub use wgpu;

/// The optional features the renderer uses where the adapter has them (never a `chromium-experimental-*` one):
/// pass-level GPU timing, the first instance in indirect draws, block-compressed textures (BC, else ASTC, else
/// ETC2), the `rg11b10ufloat` scene target, and `subgroups` for the cull's compaction.
pub const OPTIONAL: wgpu::Features = wgpu::Features::TIMESTAMP_QUERY
    .union(wgpu::Features::INDIRECT_FIRST_INSTANCE)
    .union(wgpu::Features::TEXTURE_COMPRESSION_BC)
    .union(wgpu::Features::TEXTURE_COMPRESSION_ASTC)
    .union(wgpu::Features::TEXTURE_COMPRESSION_ETC2)
    .union(wgpu::Features::RG11B10UFLOAT_RENDERABLE)
    .union(wgpu::Features::SUBGROUP);

/// The features asked for: the optional ones the adapter has.
pub fn features(adapter: wgpu::Features) -> wgpu::Features {
    adapter & OPTIONAL
}

/// The limits asked for: WebGPU's defaults, but the adapter's buffer size, storage binding size and texture array
/// layers (the mega buffers and texture arrays need more than the defaults' 256 MiB, 128 MiB and 256).
pub fn limits(adapter: &wgpu::Limits) -> wgpu::Limits {
    let base = wgpu::Limits::default();
    wgpu::Limits {
        max_buffer_size: adapter.max_buffer_size.max(base.max_buffer_size),
        max_storage_buffer_binding_size: adapter
            .max_storage_buffer_binding_size
            .max(base.max_storage_buffer_binding_size),
        max_texture_array_layers: adapter
            .max_texture_array_layers
            .max(base.max_texture_array_layers),
        ..base
    }
}

/// What the device needs from its thread: plain functions, so the device's callbacks can hold them.
#[derive(Clone, Copy)]
pub struct Hooks {
    /// The device is lost (why): fatal. The client shows the crash screen and stops.
    pub lost: fn(&str),
    /// An error nothing caught (a validation error): logged.
    pub error: fn(&str),
    /// Milliseconds on the frame callback's clock (`performance.timeOrigin + now()` in the browser).
    pub now: fn() -> f64,
}

/// The adapter, the device, and the canvas it draws on.
pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub info: wgpu::AdapterInfo,
    /// Granted (a subset of `OPTIONAL`).
    pub features: wgpu::Features,
    pub limits: wgpu::Limits,
    /// The canvas' format (`getPreferredCanvasFormat()`), or the stand-in texture's.
    pub format: wgpu::TextureFormat,
    pub hooks: Hooks,
    /// The canvas' size in device pixels.
    width: u32,
    height: u32,
    surface: Option<wgpu::Surface<'static>>,
    /// The texture frames go to without a canvas.
    stand_in: Option<wgpu::Texture>,
    /// Set when the renderer itself lets the device go (dropped): that loss is not a failure.
    closing: Arc<AtomicBool>,
}

/// The texture a frame draws into: the canvas' current one (presented after the submit), or the stand-in.
pub struct Target {
    pub view: wgpu::TextureView,
    pub surface: Option<wgpu::SurfaceTexture>,
}

impl Gpu {
    /// The device on `target` (none: natively, a stand-in texture), `width` × `height` device pixels. An error is
    /// for the "WebGPU required" screen: no adapter, or no device.
    pub async fn new(
        target: Option<wgpu::SurfaceTarget<'static>>,
        width: u32,
        height: u32,
        hooks: Hooks,
    ) -> Result<Gpu, String> {
        #[cfg(target_arch = "wasm32")]
        let backends = wgpu::Backends::BROWSER_WEBGPU;
        #[cfg(not(target_arch = "wasm32"))]
        let backends = wgpu::Backends::PRIMARY;
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let surface = match target {
            Some(target) => Some(
                instance
                    .create_surface(target)
                    .map_err(|e| format!("no WebGPU canvas: {e}"))?,
            ),
            None => None,
        };
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: false,
                compatible_surface: surface.as_ref(),
                ..Default::default()
            })
            .await
            .map_err(|e| format!("no WebGPU adapter: {e}"))?;
        let features = features(adapter.features());
        let limits = limits(&adapter.limits());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("game"),
                required_features: features,
                required_limits: limits.clone(),
                ..Default::default()
            })
            .await
            .map_err(|e| format!("no WebGPU device: {e}"))?;
        let closing = Arc::new(AtomicBool::new(false));
        let watched = closing.clone();
        device.set_device_lost_callback(move |reason, message| {
            if !watched.load(Ordering::Relaxed) {
                (hooks.lost)(&format!(
                    "the graphics device was lost ({reason:?}): {message}"
                ));
            }
        });
        device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
            (hooks.error)(&error.to_string());
        }));
        let format = match &surface {
            Some(surface) => surface
                .get_capabilities(&adapter)
                .formats
                .first()
                .copied()
                .unwrap_or(wgpu::TextureFormat::Bgra8Unorm),
            None => wgpu::TextureFormat::Rgba8Unorm,
        };
        let mut gpu = Gpu {
            info: adapter.get_info(),
            device,
            queue,
            features,
            limits,
            format,
            hooks,
            width: 0,
            height: 0,
            surface,
            stand_in: None,
            closing,
        };
        gpu.resize(width, height);
        Ok(gpu)
    }

    /// The canvas' size in device pixels.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// The canvas is `width` × `height` device pixels now (at least 1 × 1). Whether that is a change.
    pub fn resize(&mut self, width: u32, height: u32) -> bool {
        let (width, height) = (width.max(1), height.max(1));
        if (width, height) == (self.width, self.height) {
            return false;
        }
        (self.width, self.height) = (width, height);
        match &self.surface {
            Some(surface) => surface.configure(&self.device, &self.config()),
            None => {
                self.stand_in = Some(self.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("canvas stand-in"),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: self.format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                    view_formats: &[],
                }));
            }
        }
        true
    }

    fn config(&self) -> wgpu::SurfaceConfiguration {
        wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: self.format,
            width: self.width,
            height: self.height,
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: wgpu::CompositeAlphaMode::Opaque,
            view_formats: vec![],
            color_space: wgpu::SurfaceColorSpace::Srgb,
        }
    }

    /// The texture to draw this frame into (on the web: `getCurrentTexture`, so only on a frame that submits).
    /// None: the canvas could not give one this time (it is configured again; try the next frame).
    pub fn target(&mut self) -> Option<Target> {
        let Some(surface) = &self.surface else {
            let view = self.stand_in.as_ref()?.create_view(&Default::default());
            return Some(Target {
                view,
                surface: None,
            });
        };
        match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(texture)
            | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => Some(Target {
                view: texture.texture.create_view(&Default::default()),
                surface: Some(texture),
            }),
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                surface.configure(&self.device, &self.config());
                None
            }
            _ => None,
        }
    }

    /// The stand-in texture frames go to without a canvas.
    pub fn stand_in(&self) -> Option<&wgpu::Texture> {
        self.stand_in.as_ref()
    }

    /// Destroys the device, as a lost one (the bench's check that a lost device shows the crash screen).
    pub fn lose(&self) {
        self.device.destroy();
    }

    /// `bytes` bytes of `buffer` from `offset`, read back. Waits for the device: for native tests and tools only.
    pub fn read_buffer(&self, buffer: &wgpu::Buffer, offset: u64, bytes: u64) -> Vec<u8> {
        let staging = self.staging(bytes);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(buffer, offset, &staging, 0, bytes);
        self.queue.submit([encoder.finish()]);
        self.mapped(&staging)
    }

    /// The first level of `texture` (`bpp` bytes a texel), read back row after row. Waits for the device: for native
    /// tests and tools only.
    pub fn read_texture(&self, texture: &wgpu::Texture, bpp: u32) -> Vec<u8> {
        let (w, h) = (texture.width(), texture.height());
        let stride = (w * bpp).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let staging = self.staging(u64::from(stride * h));
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([encoder.finish()]);
        self.mapped(&staging)
            .chunks(stride as usize)
            .flat_map(|row| row[..(w * bpp) as usize].to_vec())
            .collect()
    }

    fn staging(&self, size: u64) -> wgpu::Buffer {
        self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn mapped(&self, staging: &wgpu::Buffer) -> Vec<u8> {
        staging
            .slice(..)
            .map_async(wgpu::MapMode::Read, |r| r.expect("mapped"));
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("the device answers");
        staging
            .slice(..)
            .get_mapped_range()
            .expect("mapped")
            .to_vec()
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        self.closing.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_only_for_optional_features_the_adapter_has() {
        let adapter = wgpu::Features::TIMESTAMP_QUERY
            | wgpu::Features::TEXTURE_COMPRESSION_BC
            | wgpu::Features::FLOAT32_FILTERABLE;
        assert_eq!(
            features(adapter),
            wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TEXTURE_COMPRESSION_BC
        );
        assert_eq!(features(wgpu::Features::empty()), wgpu::Features::empty());
    }

    #[test]
    fn asks_for_the_adapters_buffer_binding_and_layer_limits() {
        let adapter = wgpu::Limits {
            max_buffer_size: 4 << 30,
            max_storage_buffer_binding_size: 2 << 30,
            max_texture_array_layers: 2048,
            max_bind_groups: 8,
            ..wgpu::Limits::default()
        };
        let asked = limits(&adapter);
        assert_eq!(asked.max_buffer_size, 4 << 30);
        assert_eq!(asked.max_storage_buffer_binding_size, 2 << 30);
        assert_eq!(asked.max_texture_array_layers, 2048);
        // Everything else stays at WebGPU's defaults.
        assert_eq!(
            asked.max_bind_groups,
            wgpu::Limits::default().max_bind_groups
        );
    }
}
