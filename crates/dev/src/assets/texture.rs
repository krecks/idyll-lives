//! Textures to KTX2 (Basis Universal, through `basisu_c_sys`: the encoder's own C API), and back to
//! pixels for the check.
//!
//! What a texture is decides how it is encoded (`Role`, from its file name): a colour map (`ETC1S`, sRGB),
//! a normal map (`UASTC 4x4`, linear) or packed data (`UASTC 4x4`, linear `arm` map: occlusion, roughness, metal).
//! Normal and ARM maps use UASTC so independent data channels never cross-bleed under shared endpoints; all
//! three include a wrap-filtered mip chain made by the encoder. The GPU keeps them block-compressed (BC7 via
//! `gpu_ready`, 4 times less memory than RGBA).

use basisu_c_sys::extra::types::Extent3d;
use basisu_c_sys::extra::{
    BasisuEncoder, BasisuEncoderParams, BasisuTranscoder, ChannelType, SourceImage,
    SourceImageFormat, SupportedTextureCompression, basisu_encoder_init, basisu_transcoder_init,
};
use basisu_c_sys::{BasisTextureFormat, TranscodeTargetFormat, common};

/// What a texture holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Color,
    Normal,
    Data,
}

impl Role {
    pub fn name(self) -> &'static str {
        match self {
            Role::Color => "color",
            Role::Normal => "normal",
            Role::Data => "data",
        }
    }

    /// By file name: `normal.jpg` and `*_normal.jpg` are normal maps, `arm.jpg` is data, the rest colour.
    pub fn of(rel: &str) -> Role {
        let file = rel.rsplit('/').next().unwrap_or(rel);
        let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
        if stem.eq_ignore_ascii_case("normal") || stem.to_ascii_lowercase().ends_with("_normal") {
            Role::Normal
        } else if stem.eq_ignore_ascii_case("arm") {
            Role::Data
        } else {
            Role::Color
        }
    }

    /// Encoder format for this role: compact ETC1S for albedo colour, high-precision UASTC 4x4 for
    /// linear normal and ARM data maps.
    fn format(self) -> BasisTextureFormat {
        match self {
            Role::Color => BasisTextureFormat::Etc1s,
            Role::Normal | Role::Data => BasisTextureFormat::UastcLdr4x4,
        }
    }

    /// Role-specific encoding quality (`ETC1S` raw 1..=255 for Colour; unified 1..=100 for UASTC).
    fn quality(self) -> u64 {
        match self {
            Role::Color => 160,
            Role::Normal => 95,
            Role::Data => 90,
        }
    }

    /// A colour map is encoded for the eye and carries the sRGB transfer function (the renderer loads it
    /// in a linear format as it does the JPEG it replaces, and decodes it itself); a normal map and data are linear.
    fn srgb(self) -> bool {
        self == Role::Color
    }
}

/// The settings a role is encoded with, as text: part of a cached copy's key, so a change here encodes
/// its textures again.
pub fn settings(role: Role) -> String {
    match role {
        Role::Color => format!(
            "etc1s q{} srgb={} mips=wrap ktx2 jpeg=turbo",
            role.quality(),
            role.srgb()
        ),
        Role::Normal | Role::Data => format!(
            "uastc4x4 q{} e2 zstd srgb={} mips=wrap ktx2 jpeg=turbo",
            role.quality(),
            role.srgb()
        ),
    }
}

/// An image file's pixels as RGBA: (width, height, pixels). A baseline JPEG is read as libjpeg-turbo reads it,
/// to the bit (`tex::jpeg`, as the texture tools do): the pixels the encoder gets are then the ones the
/// JavaScript tool's decoder gave it, and what it makes of them is the same too.
pub fn rgba(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    if bytes.starts_with(&[0xFF, 0xD8])
        && let Some((w, h, channels, px)) = crate::tex::jpeg::decode(bytes)
        && (channels == 1 || channels == 3)
    {
        let mut out = Vec::with_capacity(w * h * 4);
        for p in px.chunks_exact(channels) {
            out.extend([p[0], p[channels / 2], p[channels - 1], 255]);
        }
        return Ok((w as u32, h as u32, out));
    }
    let image = image::load_from_memory(bytes)
        .map_err(|e| format!("can't read the image: {e}"))?
        .to_rgba8();
    Ok((image.width(), image.height(), image.into_raw()))
}

/// An image file's bytes (JPEG or PNG) as a KTX2 file.
pub fn encode(bytes: &[u8], role: Role) -> Result<Vec<u8>, String> {
    let (width, height, pixels) = rgba(bytes)?;
    basisu_encoder_init();
    let mut encoder = BasisuEncoder::new();
    encoder
        .set_image(SourceImage {
            data: &pixels,
            format: SourceImageFormat::Rgba8,
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        })
        .map_err(|e| format!("the encoder refused the image: {e}"))?;
    // (Not the encoder's own threads: the tool encodes as many files at once as it has cores.)
    let mut flags = common::BU_COMP_FLAGS_KTX2_OUTPUT | common::BU_COMP_FLAGS_GEN_MIPS_WRAP;
    let params = match role.format() {
        BasisTextureFormat::Etc1s => {
            flags |= role.quality();
            if role.srgb() {
                flags |= common::BU_COMP_FLAGS_SRGB;
            }
            BasisuEncoderParams {
                basis_tex_format: BasisTextureFormat::Etc1s,
                quality_level: -1,
                effort_level: -1,
                flags_and_quality: flags,
                low_level_uastc_rdo_or_dct_quality: 0.0,
            }
        }
        format => {
            flags |= common::BU_COMP_FLAGS_KTX2_UASTC_ZSTD;
            if role.srgb() {
                flags |= common::BU_COMP_FLAGS_SRGB;
            }
            BasisuEncoderParams {
                basis_tex_format: format,
                quality_level: role.quality() as i32,
                effort_level: 2,
                flags_and_quality: flags,
                low_level_uastc_rdo_or_dct_quality: 0.0,
            }
        }
    };
    encoder
        .compress(params)
        .map_err(|e| format!("the encoder failed: {e}"))
}

/// A KTX2 file's levels as RGBA pixels, the largest first: (width, height, pixels).
pub fn levels(ktx2: &[u8]) -> Result<Vec<(u32, u32, Vec<u8>)>, String> {
    basisu_transcoder_init();
    let transcoder = BasisuTranscoder::new(
        ktx2,
        SupportedTextureCompression::empty(),
        ChannelType::Auto,
    )
    .map_err(|e| format!("not a KTX2 file the transcoder reads: {e}"))?;
    let info = transcoder.get_info();
    let image = transcoder
        .transcode(None, None)
        .map_err(|e| format!("can't transcode: {e}"))?;
    let mut out = Vec::new();
    let mut at = 0usize;
    for level in 0..info.levels {
        let w = (info.width >> level).max(1);
        let h = (info.height >> level).max(1);
        let n = (w * h * 4) as usize;
        let pixels = image
            .data
            .get(at..at + n)
            .ok_or("the transcoded levels are shorter than the header says")?
            .to_vec();
        out.push((w, h, pixels));
        at += n;
    }
    Ok(out)
}

/// The GPU-ready copy of a KTX2 (ETC1S) texture for the client: its levels transcoded to BC7 here,
/// so the browser uploads blocks as they are (no transcoder in the client), in a KTX2 of its own whose levels are
/// each zstd-supercompressed. Always BC7, never BC5 (the normal maps are encoded RGB) and never an sRGB format
/// (the game decodes colour with `pow 2.2`).
pub fn gpu_ready(etc1s: &[u8]) -> Result<Vec<u8>, String> {
    basisu_transcoder_init();
    let transcoder =
        BasisuTranscoder::new(etc1s, SupportedTextureCompression::BC, ChannelType::Auto)
            .map_err(|e| format!("not a KTX2 file the transcoder reads: {e}"))?;
    let info = transcoder.get_info();
    let image = transcoder
        .transcode(Some(TranscodeTargetFormat::Bc7Rgba), Some(false))
        .map_err(|e| format!("can't transcode to BC7: {e}"))?;
    let mut levels = Vec::new();
    let mut at = 0usize;
    for level in 0..info.levels {
        let blocks = |n: u32| (n >> level).max(1).div_ceil(4) as usize;
        let n = blocks(info.width) * blocks(info.height) * 16;
        let raw = image
            .data
            .get(at..at + n)
            .ok_or("the transcoded levels are shorter than the header says")?;
        levels.push((
            zstd::bulk::compress(raw, 19).map_err(|e| format!("zstd: {e}"))?,
            n,
        ));
        at += n;
    }
    Ok(ktx2_bc7(info.width, info.height, &levels))
}

/// A KTX2 file of BC7 levels (largest first: (zstd bytes, their length unpacked)), supercompression 2 (zstd),
/// with the basic data format descriptor BC7 has and no key/value data.
fn ktx2_bc7(width: u32, height: u32, levels: &[(Vec<u8>, usize)]) -> Vec<u8> {
    const VK_FORMAT_BC7_UNORM_BLOCK: u32 = 145;
    let mut dfd = Vec::new();
    for word in [
        44u32,                      // dfdTotalSize
        0,                          // vendor 0, descriptor type 0
        2 | (40 << 16),             // version 2, block size 24 + 16 (one sample)
        128 | (1 << 8) | (1 << 16), // model BC7, primaries BT.709, transfer linear, flags 0
        3 | (3 << 8),               // texel block 4x4x1x1 (each less one)
        0,                          // bytes per plane: 0 when supercompressed
        0,
        127 << 16, // sample: bit offset 0, 128 bits, channel 0
        0,         // sample position
        0,         // lower
        u32::MAX,  // upper
    ] {
        dfd.extend(word.to_le_bytes());
    }
    let header = 80 + 24 * levels.len();
    let mut out = vec![
        0xAB, 0x4B, 0x54, 0x58, 0x20, 0x32, 0x30, 0xBB, 0x0D, 0x0A, 0x1A, 0x0A,
    ];
    let count = levels.len() as u32;
    for word in [
        VK_FORMAT_BC7_UNORM_BLOCK,
        1,
        width,
        height,
        0,
        0,
        1,
        count,
        2,
    ] {
        out.extend(word.to_le_bytes());
    }
    for word in [header as u32, dfd.len() as u32, 0, 0] {
        out.extend(word.to_le_bytes());
    }
    out.extend([0u8; 16]); // no supercompression global data (zstd has none)
    // The levels are stored smallest first (the spec's order); the index lists them largest first.
    let mut offset = (header + dfd.len()) as u64;
    let mut index = vec![(0u64, 0u64, 0u64); levels.len()];
    for (i, (bytes, raw)) in levels.iter().enumerate().rev() {
        index[i] = (offset, bytes.len() as u64, *raw as u64);
        offset += bytes.len() as u64;
    }
    for (offset, length, raw) in index {
        for word in [offset, length, raw] {
            out.extend(word.to_le_bytes());
        }
    }
    out.extend(dfd);
    for (bytes, _) in levels.iter().rev() {
        out.extend(bytes);
    }
    out
}

/// The mean of each of red, green and blue over `pixels` (RGBA), 0 to 255.
pub fn mean(pixels: &[u8]) -> [f64; 3] {
    let mut sum = [0u64; 3];
    for p in pixels.as_chunks::<4>().0.iter() {
        for c in 0..3 {
            sum[c] += p[c] as u64;
        }
    }
    let n = (pixels.len() / 4).max(1) as f64;
    [sum[0] as f64 / n, sum[1] as f64 / n, sum[2] as f64 / n]
}

/// The peak signal-to-noise ratio (dB) of `a` against `b` over red, green and blue (RGBA pixels of one
/// size); infinite when they are the same.
pub fn psnr(a: &[u8], b: &[u8]) -> f64 {
    let mut se = 0f64;
    let mut n = 0usize;
    for (p, q) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0.iter()) {
        for c in 0..3 {
            let d = p[c] as f64 - q[c] as f64;
            se += d * d;
        }
        n += 3;
    }
    if se == 0.0 || n == 0 {
        f64::INFINITY
    } else {
        10.0 * (255.0f64 * 255.0 / (se / n as f64)).log10()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_by_file_name() {
        assert_eq!(Role::of("textures/brick/normal.jpg"), Role::Normal);
        assert_eq!(Role::of("textures/brick/arm.jpg"), Role::Data);
        assert_eq!(Role::of("textures/brick/albedo.jpg"), Role::Color);
        assert_eq!(Role::of("models/x/leaf_normal.png"), Role::Normal);
        assert_eq!(Role::of("textures/abnormal.jpg"), Role::Color);
        assert_eq!(Role::of("textures/alarm.jpg"), Role::Color);
    }

    #[test]
    fn a_texture_comes_back_close_to_itself_with_every_level() {
        // A 64 px gradient with a little texture: smooth enough for ETC1S, not flat.
        let mut img = image::RgbaImage::new(64, 64);
        for (x, y, p) in img.enumerate_pixels_mut() {
            let v = (x * 3 + y) as u8;
            *p = image::Rgba([v, 255 - v, ((x ^ y) * 4) as u8, 255]);
        }
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(img.clone())
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let ktx2 = encode(&png, Role::Color).unwrap();
        assert_eq!(&ktx2[..12], b"\xABKTX 20\xBB\r\n\x1A\n");
        let levels = levels(&ktx2).unwrap();
        assert_eq!(levels.len(), 7);
        assert_eq!((levels[0].0, levels[0].1), (64, 64));
        assert_eq!((levels[6].0, levels[6].1), (1, 1));
        assert!(psnr(&levels[0].2, img.as_raw()) > 24.0);

        // Its GPU-ready copy: BC7, 7 levels, each a zstd frame as long as the index says.
        let gpu = gpu_ready(&ktx2).unwrap();
        assert_eq!(&gpu[..12], &ktx2[..12]);
        let word = |at: usize| u32::from_le_bytes(gpu[at..at + 4].try_into().unwrap());
        let long = |at: usize| u64::from_le_bytes(gpu[at..at + 8].try_into().unwrap()) as usize;
        assert_eq!(
            (word(12), word(20), word(24), word(40), word(44)),
            (145, 64, 64, 7, 2)
        );
        for level in 0..7 {
            let (offset, length, raw) = (
                long(80 + 24 * level),
                long(88 + 24 * level),
                long(96 + 24 * level),
            );
            let blocks = (64usize >> level).max(1).div_ceil(4);
            assert_eq!(raw, blocks * blocks * 16);
            assert_eq!(
                zstd::bulk::decompress(&gpu[offset..offset + length], raw)
                    .unwrap()
                    .len(),
                raw
            );
        }
    }

    #[test]
    fn normal_and_arm_use_uastc_and_transcode_to_bc7_without_bleed() {
        let mut img = image::RgbaImage::new(64, 64);
        for (x, y, p) in img.enumerate_pixels_mut() {
            // Uncorrelated channels: R = smooth AO ramp, G = checkerboard roughness, B = flat 0.
            let ao = (x * 4) as u8;
            let rough = if ((x / 4 + y / 4) & 1) == 0 { 60 } else { 210 };
            *p = image::Rgba([ao, rough, 0, 255]);
        }
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(img.clone())
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        for role in [Role::Normal, Role::Data] {
            assert!(settings(role).starts_with("uastc4x4 "));
            let ktx2 = encode(&png, role).unwrap();
            let levels = levels(&ktx2).unwrap();
            assert_eq!(levels.len(), 7);
            assert!(
                psnr(&levels[0].2, img.as_raw()) > 34.0,
                "{:?} PSNR {:.1} dB",
                role,
                psnr(&levels[0].2, img.as_raw())
            );
            let gpu = gpu_ready(&ktx2).unwrap();
            assert_eq!(&gpu[..12], b"\xABKTX 20\xBB\r\n\x1A\n");
            let word = |at: usize| u32::from_le_bytes(gpu[at..at + 4].try_into().unwrap());
            assert_eq!(
                (word(12), word(20), word(24), word(40), word(44)),
                (145, 64, 64, 7, 2)
            );
        }
    }
}
