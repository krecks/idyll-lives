//! The material table and the two map arrays: rows, mip levels and the maps put into their layers.

use super::*;

/// A material's row (`Material` in `lib/bind.wgsl`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct MaterialRow {
    pub layers: [u32; 4],
    pub uv: [f32; 4],
    pub rough_metal: [f32; 4],
    pub emissive: [f32; 4],
    pub colour: [f32; 4],
    pub sheen: [f32; 4],
    pub coat: [f32; 4],
}

impl MaterialRow {
    /// `s`'s row with its maps at layers `albedo`, `normal`, `arm` (0: none, the arrays' white layer).
    pub fn of(s: &Surface, albedo: u32, normal: u32, arm: u32) -> MaterialRow {
        let [r, g, b] = s.colour;
        MaterialRow {
            layers: [albedo, normal, arm, s.flags],
            uv: [s.uv_scale, s.uv_scale, 0.0, 0.0],
            rough_metal: [
                s.roughness,
                s.metal,
                if normal == 0 { 0.0 } else { s.normal_strength },
                s.cutout,
            ],
            emissive: [0.0; 4],
            colour: [r, g, b, 1.0],
            sheen: s.sheen,
            coat: [s.coat[0], s.coat[1], 0.0, 0.0],
        }
    }
}

/// A BC7 block of opaque white (mode 6, every endpoint 127 with its p-bit 1): layer 0 of each array.
const WHITE_BLOCK: [u8; 16] = [
    0xC0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x01, 0, 0, 0, 0, 0, 0, 0,
];

pub(super) fn levels(size: u32) -> u32 {
    32 - size.leading_zeros()
}

/// Blocks a side of level `level` of a `size`² map.
pub(super) fn blocks(size: u32, level: u32) -> u32 {
    (size >> level).max(1).div_ceil(4)
}

fn put_level(gpu: &Gpu, texture: &wgpu::Texture, level: u32, layer: u32, data: &[u8]) {
    let b = blocks(texture.width(), level);
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: level,
            origin: wgpu::Origin3d {
                x: 0,
                y: 0,
                z: layer,
            },
            aspect: wgpu::TextureAspect::All,
        },
        data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(b * 16),
            rows_per_image: Some(b),
        },
        wgpu::Extent3d {
            width: b * 4,
            height: b * 4,
            depth_or_array_layers: 1,
        },
    );
}

/// A `size`² BC7 array of `layers` layers and its view, layer 0 white.
pub(super) fn map_array(
    gpu: &Gpu,
    size: u32,
    layers: u32,
    label: &str,
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        texture_binding_view_dimension: None,
        label: Some(label),
        size: wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: layers,
        },
        mip_level_count: levels(size),
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Bc7RgbaUnorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    for level in 0..levels(size) {
        let data: Vec<u8> = (0..blocks(size, level).pow(2))
            .flat_map(|_| WHITE_BLOCK)
            .collect();
        put_level(gpu, &texture, level, 0, &data);
    }
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    (texture, view)
}

/// The map array a file goes into (its place in `MAP_SIZES`): the biggest it fills. None for what `put_map` cannot
/// take (not square, not a power of two, not BC7, no level chain down to a texel) or what is under the small array.
pub(super) fn size_class(file: &Ktx2) -> Option<usize> {
    let ok = file.format == wgpu::TextureFormat::Bc7RgbaUnorm
        && file.width == file.height
        && file.width.is_power_of_two()
        && file.levels.len() >= levels(file.width) as usize;
    MAP_SIZES.iter().position(|&s| ok && file.width >= s)
}

/// A square BC7 file into `layer` from its level that is the array's size; false where it has none.
pub(super) fn put_map(gpu: &Gpu, texture: &wgpu::Texture, layer: u32, file: &Ktx2) -> bool {
    let size = texture.width();
    if file.format != wgpu::TextureFormat::Bc7RgbaUnorm
        || file.width != file.height
        || file.width < size
        || !file.width.is_power_of_two()
    {
        return false;
    }
    let skip = (file.width / size).ilog2() as usize;
    if file.levels.len() < skip + levels(size) as usize {
        return false;
    }
    for level in 0..levels(size) {
        put_level(
            gpu,
            texture,
            level,
            layer,
            &file.levels[skip + level as usize],
        );
    }
    true
}
