//! KTX2 textures (OD-10 (a)): GPU-ready blocks, each level zstd-supercompressed (`cargo assets` writes them,
//! `crates/tools/src/assets/texture.rs` `gpu_ready`), read here and uploaded as they are. No transcoder: a file
//! of Basis Universal ETC1S (scheme 1) is refused.

/// A texture's levels, the largest first, each as the GPU takes it.
#[derive(Debug)]
pub struct Ktx2 {
    pub format: wgpu::TextureFormat,
    pub width: u32,
    pub height: u32,
    pub levels: Vec<Vec<u8>>,
}

const IDENTIFIER: [u8; 12] = [
    0xAB, 0x4B, 0x54, 0x58, 0x20, 0x32, 0x30, 0xBB, 0x0D, 0x0A, 0x1A, 0x0A,
];

/// The block formats read, by `vkFormat`: always the unorm format (colour maps are decoded with `pow 2.2`,
/// RUST-PLAN.md 2.2 "Materials"), an sRGB-tagged file too.
fn format(vk: u32) -> Option<wgpu::TextureFormat> {
    use wgpu::TextureFormat as F;
    Some(match vk {
        131..=134 => F::Bc1RgbaUnorm,
        137 | 138 => F::Bc3RgbaUnorm,
        139 => F::Bc4RUnorm,
        141 => F::Bc5RgUnorm,
        145 | 146 => F::Bc7RgbaUnorm,
        37 => F::Rgba8Unorm,
        _ => return None,
    })
}

/// Reads a KTX2 file: a 2D texture (no layers, faces or depth) of a format above, supercompressed by zstd (2) or
/// not at all (0). Each level's length is checked against its size.
pub fn read(bytes: &[u8]) -> Result<Ktx2, String> {
    if bytes.get(..12) != Some(&IDENTIFIER[..]) {
        return Err("not a KTX2 file".into());
    }
    let word = |at: usize| -> Result<u32, String> {
        bytes
            .get(at..at + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .ok_or_else(|| "the file ends inside its header".into())
    };
    let long = |at: usize| -> Result<usize, String> {
        let lo = word(at)? as u64;
        let hi = word(at + 4)? as u64;
        usize::try_from(lo | hi << 32).map_err(|_| "an offset past memory".into())
    };
    let vk = word(12)?;
    let format = format(vk).ok_or_else(|| format!("vkFormat {vk} is not read here"))?;
    let (width, height, depth, layers, faces) =
        (word(20)?, word(24)?, word(28)?, word(32)?, word(36)?);
    if depth > 1 || layers > 1 || faces != 1 {
        return Err("only plain 2D textures are read".into());
    }
    let count = word(40)?.max(1) as usize;
    if width == 0 || height == 0 || count > 16 {
        return Err(format!("{width}x{height} with {count} levels"));
    }
    let scheme = word(44)?;
    if scheme != 0 && scheme != 2 {
        return Err(format!(
            "supercompression {scheme} is not read here (no transcoder: OD-10)"
        ));
    }
    let (bw, bh) = format.block_dimensions();
    let block = format
        .block_copy_size(None)
        .ok_or("a format without a block size")? as usize;
    let mut levels = Vec::with_capacity(count);
    for level in 0..count {
        let at = 80 + 24 * level;
        let (offset, length) = (long(at)?, long(at + 8)?);
        let source = bytes
            .get(offset..offset.checked_add(length).ok_or("a level past the end")?)
            .ok_or_else(|| format!("level {level} runs past the file's end"))?;
        let w = (width >> level).max(1).div_ceil(bw) as usize;
        let h = (height >> level).max(1).div_ceil(bh) as usize;
        let size = w * h * block;
        let data = if scheme == 2 {
            // (Room for exactly the level's size: a frame longer than that is an error, not an allocation.)
            let mut out = Vec::with_capacity(size);
            ruzstd::FrameDecoder::new()
                .decode_all_to_vec(source, &mut out)
                .map_err(|e| format!("level {level}: zstd: {e}"))?;
            out
        } else {
            source.to_vec()
        };
        if data.len() != size {
            return Err(format!(
                "level {level} is {} bytes, {}x{} takes {size}",
                data.len(),
                width >> level,
                height >> level
            ));
        }
        levels.push(data);
    }
    Ok(Ktx2 {
        format,
        width,
        height,
        levels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A KTX2 of `levels` BC7 levels of an 8x8 texture, not supercompressed, each level's blocks filled with its number.
    fn file(levels: usize, short: bool) -> Vec<u8> {
        let mut out = IDENTIFIER.to_vec();
        for w in [145u32, 1, 8, 8, 0, 0, 1, levels as u32, 0, 0, 0, 0, 0] {
            out.extend(w.to_le_bytes());
        }
        out.extend([0u8; 16]);
        let sizes = [64usize, 16, 16, 16];
        let mut at = 80 + 24 * levels;
        for size in &sizes[..levels] {
            let size = size - usize::from(short);
            for w in [at as u64, size as u64, size as u64] {
                out.extend(w.to_le_bytes());
            }
            at += size;
        }
        for (l, size) in sizes[..levels].iter().enumerate() {
            out.extend(std::iter::repeat_n(l as u8, size - usize::from(short)));
        }
        out
    }

    #[test]
    fn a_files_levels_are_read_the_largest_first_with_their_sizes_checked() {
        let k = read(&file(4, false)).unwrap();
        assert_eq!(
            (k.format, k.width, k.height),
            (wgpu::TextureFormat::Bc7RgbaUnorm, 8, 8)
        );
        // 8x8 is 2x2 blocks; 4x4, 2x2 and 1x1 one block each.
        assert_eq!(
            k.levels.iter().map(Vec::len).collect::<Vec<_>>(),
            [64, 16, 16, 16]
        );
        assert_eq!(k.levels[2][0], 2);
        assert!(read(&file(4, true)).is_err());
        assert!(read(b"\xABKTX 11\xBB\r\n\x1A\n").is_err());
        // Basis Universal (scheme 1) needs a transcoder: refused.
        let mut basis = file(1, false);
        basis[44] = 1;
        assert!(read(&basis).unwrap_err().contains("supercompression 1"));
    }
}
