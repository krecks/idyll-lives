//! The game's textures on the GPU (RUST-PLAN.md 2.2 "Materials"): one `texture_2d_array` a size class, each
//! created at its final layer count (every shipped texture of that size has its layer from the start, so an
//! array is never made again and no bind group changes when one arrives), BC7 blocks uploaded as the files
//! have them (OD-10 (a)). A material row names a texture by (array, layer).
//!
//! Which textures there are, and their sizes, comes from the build's index (`optimized.json`'s `gpu`, written
//! by `cargo assets`): source path -> [copy, width, height].

use super::ktx2::Ktx2;
use crate::device::Gpu;

/// A texture's GPU-ready copy, from the index.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// The source's path among the assets (`textures/brick/albedo.jpg`): what materials name.
    pub source: String,
    /// The copy's path beside the index (`opt/textures/brick/albedo.bc7.ktx2`).
    pub copy: String,
    pub width: u32,
    pub height: u32,
}

/// The index's GPU-ready copies, in path order.
pub fn entries(index_json: &str) -> Result<Vec<Entry>, String> {
    let index: serde_json::Value =
        serde_json::from_str(index_json).map_err(|e| format!("optimized.json: {e}"))?;
    let Some(gpu) = index.get("gpu").and_then(|g| g.as_object()) else {
        return Err("optimized.json has no GPU-ready textures (cargo assets writes them)".into());
    };
    let mut out = Vec::with_capacity(gpu.len());
    for (source, v) in gpu {
        let (Some(copy), Some(width), Some(height)) = (
            v.get(0).and_then(|c| c.as_str()),
            v.get(1).and_then(|w| w.as_u64()),
            v.get(2).and_then(|h| h.as_u64()),
        ) else {
            return Err(format!(
                "optimized.json: {source}'s entry is not [copy, width, height]"
            ));
        };
        out.push(Entry {
            source: source.clone(),
            copy: copy.to_string(),
            width: width as u32,
            height: height as u32,
        });
    }
    Ok(out)
}

/// The levels a full chain of a `width` x `height` texture has.
fn chain(width: u32, height: u32) -> u32 {
    32 - width.max(height).leading_zeros()
}

pub struct Array {
    pub width: u32,
    pub height: u32,
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    /// The sources of its layers, in order, and whether each has arrived.
    pub layers: Vec<String>,
    pub filled: Vec<bool>,
}

pub struct TextureArrays {
    pub arrays: Vec<Array>,
}

/// The format every array has (OD-10 (a)).
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bc7RgbaUnorm;

impl TextureArrays {
    /// The arrays for `entries`: one a size class (in the order sizes first appear), its layers in the entries'
    /// order. Needs `texture-compression-bc`; a class past the device's layer limit is refused.
    pub fn new(gpu: &Gpu, entries: &[Entry]) -> Result<TextureArrays, String> {
        if !gpu
            .features
            .contains(wgpu::Features::TEXTURE_COMPRESSION_BC)
        {
            // shortcut: BC only (OD-10 (a)); a device without it needs ETC2/ASTC copies or a CPU decode (open point).
            return Err(
                "this GPU has no texture-compression-bc: the textures can't be uploaded".into(),
            );
        }
        let mut classes: Vec<(u32, u32, Vec<String>)> = Vec::new();
        for e in entries {
            match classes
                .iter_mut()
                .find(|c| (c.0, c.1) == (e.width, e.height))
            {
                Some(c) => c.2.push(e.source.clone()),
                None => classes.push((e.width, e.height, vec![e.source.clone()])),
            }
        }
        let mut arrays = Vec::with_capacity(classes.len());
        for (width, height, layers) in classes {
            if layers.len() as u32 > gpu.limits.max_texture_array_layers {
                return Err(format!(
                    "{} textures of {width}x{height}: past the device's layer limit",
                    layers.len()
                ));
            }
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("textures"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: layers.len() as u32,
                },
                mip_level_count: chain(width, height),
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                // (COPY_SRC: a layer can be read back, by the tests and the dev tools.)
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_DST
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            });
            arrays.push(Array {
                width,
                height,
                texture,
                view,
                filled: vec![false; layers.len()],
                layers,
            });
        }
        Ok(TextureArrays { arrays })
    }

    /// Where the texture of `source` is: (array, layer).
    pub fn layer(&self, source: &str) -> Option<(u16, u16)> {
        self.arrays.iter().enumerate().find_map(|(a, array)| {
            let l = array.layers.iter().position(|s| s == source)?;
            Some((a as u16, l as u16))
        })
    }

    /// Uploads `ktx2`'s levels into the layer of `source` (one `write_texture` a level).
    pub fn upload(&mut self, gpu: &Gpu, source: &str, ktx2: &Ktx2) -> Result<(), String> {
        let (a, l) = self
            .layer(source)
            .ok_or_else(|| format!("{source} has no layer (not in the index)"))?;
        let array = &mut self.arrays[a as usize];
        let levels = chain(array.width, array.height) as usize;
        if ktx2.format != FORMAT
            || (ktx2.width, ktx2.height) != (array.width, array.height)
            || ktx2.levels.len() != levels
        {
            return Err(format!(
                "{source}: {:?} {}x{} with {} levels, its layer takes {FORMAT:?} {}x{} with {levels}",
                ktx2.format,
                ktx2.width,
                ktx2.height,
                ktx2.levels.len(),
                array.width,
                array.height
            ));
        }
        for (level, data) in ktx2.levels.iter().enumerate() {
            // (A level below a block is copied as a whole block: the texture's physical size.)
            let bw = (array.width >> level).max(1).div_ceil(4);
            let bh = (array.height >> level).max(1).div_ceil(4);
            gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &array.texture,
                    mip_level: level as u32,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: l as u32,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bw * 16),
                    rows_per_image: Some(bh),
                },
                wgpu::Extent3d {
                    width: bw * 4,
                    height: bh * 4,
                    depth_or_array_layers: 1,
                },
            );
        }
        array.filled[l as usize] = true;
        Ok(())
    }

    /// GPU bytes the arrays hold (every layer, every level).
    pub fn bytes(&self) -> u64 {
        self.arrays
            .iter()
            .map(|a| {
                let per_layer: u64 = (0..chain(a.width, a.height))
                    .map(|l| {
                        let b = |n: u32| (n >> l).max(1).div_ceil(4) as u64;
                        b(a.width) * b(a.height) * 16
                    })
                    .sum();
                per_layer * a.layers.len() as u64
            })
            .sum()
    }
}

/// The sampler the textures are read with: repeating (they tile), trilinear, `anisotropy` 4 / 8 / 8 by preset
/// (RUST-PLAN.md 3.1).
pub fn sampler(device: &wgpu::Device, anisotropy: u16) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("textures"),
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        address_mode_w: wgpu::AddressMode::Repeat,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        anisotropy_clamp: anisotropy.max(1),
        ..Default::default()
    })
}
