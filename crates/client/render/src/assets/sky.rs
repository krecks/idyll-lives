//! The sky file (T-04, `cargo envconv`: `crates/tools/src/envconv/atlas.rs`): the sky's reflections pre-filtered
//! offline as PlayCanvas's environment atlas, in game space, and the sky's ambient harmonics.

/// The atlas' side (texels).
pub const SIDE: u32 = 512;

const MAGIC: &[u8; 8] = b"IDLLSKY1";

/// A sky file, read.
pub struct SkyFile {
    /// `SIDE`² RGBA texels, RGBP-encoded (`lit.wgsl` `reflected_sky` decodes), row 0 the top.
    pub atlas: Vec<u8>,
    /// The harmonics as the `.pcenv` has them (`FrameBlock::set_sky` takes them into game space).
    pub sh: [f32; 27],
}

impl SkyFile {
    /// The file's bytes, unzipped.
    pub fn parse(raw: &[u8]) -> Result<SkyFile, String> {
        if raw.len() < 12 || &raw[..8] != MAGIC {
            return Err("sky file: not one".into());
        }
        let len = u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]) as usize;
        let head = raw
            .get(12..12usize.saturating_add(len))
            .ok_or("sky file: header")?;
        let header: serde_json::Value =
            serde_json::from_slice(head).map_err(|e| format!("sky file: {e}"))?;
        if header["version"] != 1 || header["encoding"] != "rgbp" || header["size"] != SIDE {
            return Err(format!("sky file: unknown {header}"));
        }
        let mut sh = [0.0f32; 27];
        let values = header["sh"].as_array().ok_or("sky file: sh")?;
        if values.len() != 27 {
            return Err("sky file: sh".into());
        }
        for (out, v) in sh.iter_mut().zip(values) {
            *out = v.as_f64().ok_or("sky file: sh")? as f32;
        }
        let atlas = raw[12 + len..].to_vec();
        if atlas.len() != (SIDE * SIDE * 4) as usize {
            return Err("sky file: texels".into());
        }
        Ok(SkyFile { atlas, sh })
    }
}

/// The committed sky file's bytes, unzipped (for tests).
#[cfg(test)]
pub(crate) fn committed_raw() -> Vec<u8> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../web/public/assets/env/belfast_open_field.sky"
    );
    tests::inflate(&std::fs::read(path).expect("the sky file (cargo envconv --atlas)"))
}

/// The committed sky file (for tests).
#[cfg(test)]
pub(crate) fn committed() -> SkyFile {
    SkyFile::parse(&committed_raw()).expect("the committed sky file reads")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_committed_sky_file_reads() {
        let raw = committed_raw();
        let sky = SkyFile::parse(&raw).expect("reads");
        // The numbers the lot used before the file was read.
        assert_eq!(sky.sh, crate::lot::SKY_SH);
        assert!(SkyFile::parse(&raw[..raw.len() - 1]).is_err());
        assert!(SkyFile::parse(b"IDLLENV1").is_err());
    }

    /// gunzip with the test's tools: `ruzstd` has no deflate, so the system's `gzip`.
    pub(crate) fn inflate(gz: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let mut child = std::process::Command::new("gzip")
            .arg("-dc")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("gzip");
        let mut stdin = child.stdin.take().unwrap();
        let gz = gz.to_vec();
        // (Written from a thread: the output fills its pipe while the input is still going in.)
        let writer = std::thread::spawn(move || stdin.write_all(&gz).unwrap());
        let out = child.wait_with_output().unwrap().stdout;
        writer.join().unwrap();
        out
    }
}
