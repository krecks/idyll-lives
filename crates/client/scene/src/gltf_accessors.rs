//! Reading glTF accessors: a port of web/src/render/shared/gltfAccessors.ts (W0-052).

use client_base::js;
use serde::Deserialize;

/// A buffer view's entry in the glTF JSON (only its stride is read).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BufferView {
    pub byte_stride: Option<usize>,
}

/// The JSON part of a glTF file read here: its accessors and buffer views.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct GltfJson {
    pub accessors: Option<Vec<GltfAccessor>>,
    #[serde(rename = "bufferViews")]
    pub buffer_views: Option<Vec<BufferView>>,
}

/// The parts of a glTF file read here: its JSON's accessors and buffer views, and the views' bytes.
#[derive(Debug, Clone, Default)]
pub struct AccessorFile {
    pub gltf: GltfJson,
    pub views: Vec<Option<Vec<u8>>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GltfAccessor {
    pub buffer_view: Option<usize>,
    pub byte_offset: Option<usize>,
    pub component_type: u32,
    pub normalized: Option<bool>,
    pub count: usize,
    #[serde(rename = "type")]
    pub type_: String,
    pub sparse: Option<serde_json::Value>,
}

fn components_of(t: &str) -> Option<usize> {
    Some(match t {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" | "MAT2" => 4,
        "MAT3" => 9,
        "MAT4" => 16,
        _ => return None,
    })
}

fn size_of(component_type: u32) -> Option<usize> {
    match component_type {
        5120 | 5121 => Some(1),
        5122 | 5123 => Some(2),
        5125 | 5126 => Some(4),
        _ => None,
    }
}

/// One component at byte `at` (little-endian), as a number; `None` past the end (a DataView throws).
fn read_one(bytes: &[u8], at: usize, a: &GltfAccessor) -> Option<f64> {
    let norm = a.normalized.unwrap_or(false);
    let size = size_of(a.component_type)?;
    let b = bytes.get(at..at.checked_add(size)?)?;
    Some(match a.component_type {
        5120 => {
            let v = b[0] as i8 as f64;
            if norm { (v / 127.0).max(-1.0) } else { v }
        }
        5121 => {
            let v = b[0] as f64;
            if norm { v / 255.0 } else { v }
        }
        5122 => {
            let v = i16::from_le_bytes([b[0], b[1]]) as f64;
            if norm { (v / 32767.0).max(-1.0) } else { v }
        }
        5123 => {
            let v = u16::from_le_bytes([b[0], b[1]]) as f64;
            if norm { v / 65535.0 } else { v }
        }
        5125 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64,
        _ => f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64,
    })
}

/// An accessor's values as floats (normalised integers to 0..1 or -1..1), with their count per element.
/// Errors are the TS's thrown messages (a read past the view is a RangeError there).
pub fn read_accessor(file: &AccessorFile, index: usize) -> Result<(Vec<f32>, usize), String> {
    let a = &file.gltf.accessors.as_ref().ok_or("no accessors")?[index];
    let components = components_of(&a.type_);
    let size = size_of(a.component_type);
    let (Some(components), Some(size)) = (components, size) else {
        return Err(format!(
            "accessor {index}: unknown type {}/{}",
            a.type_, a.component_type
        ));
    };
    if a.sparse.is_some() {
        return Err(format!("accessor {index}: sparse accessors aren't read"));
    }
    let Some(view) = a.buffer_view else {
        return Ok((vec![0.0; a.count * components], components));
    };
    let Some(Some(bytes)) = file.views.get(view) else {
        return Err(format!(
            "accessor {index}: buffer view {view} wasn't loaded"
        ));
    };
    let stride = file
        .gltf
        .buffer_views
        .as_ref()
        .and_then(|v| v.get(view))
        .and_then(|v| v.byte_stride)
        .unwrap_or(components * size);
    let base = a.byte_offset.unwrap_or(0);
    let mut values = Vec::with_capacity(a.count * components);
    for k in 0..a.count {
        for c in 0..components {
            let v = read_one(bytes, base + k * stride + c * size, a)
                .ok_or("Offset is outside the bounds of the DataView")?;
            values.push(v as f32);
        }
    }
    Ok((values, components))
}

/// An accessor of whole numbers (a primitive's triangles) as they are, straight into 32 bits.
pub fn read_indices(file: &AccessorFile, index: usize) -> Result<Vec<u32>, String> {
    let a = &file.gltf.accessors.as_ref().ok_or("no accessors")?[index];
    if a.type_ == "SCALAR"
        && a.sparse.is_none()
        && a.buffer_view.is_some()
        && a.component_type != 5126
    {
        // (The TS's typed-array path: exact 32-bit integers, no float in between.)
        if let (Some(size), Some(Some(bytes))) = (
            size_of(a.component_type),
            file.views.get(a.buffer_view.unwrap()),
        ) {
            let stride = file
                .gltf
                .buffer_views
                .as_ref()
                .and_then(|v| v.get(a.buffer_view.unwrap()))
                .and_then(|v| v.byte_stride)
                .unwrap_or(size);
            let base = a.byte_offset.unwrap_or(0);
            let plain = GltfAccessor {
                normalized: None,
                ..a.clone()
            };
            let out: Option<Vec<u32>> = (0..a.count)
                .map(|k| read_one(bytes, base + k * stride, &plain).map(|v| v as u32))
                .collect();
            if let Some(out) = out {
                return Ok(out);
            }
        }
    }
    Ok(read_accessor(file, index)?
        .0
        .iter()
        .map(|&v| js::to_uint32(v as f64))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(t: u32) -> usize {
        size_of(t).unwrap()
    }

    /// Random values written little-endian, as the TS test's `file`.
    fn file(
        ct: u32,
        ty: &str,
        count: usize,
        stride: Option<usize>,
        offset: usize,
        lead: usize,
        normalized: bool,
        seed: u32,
    ) -> AccessorFile {
        let sz = size(ct);
        let comps = components_of(ty).unwrap();
        let step = stride.unwrap_or(sz * comps);
        let mut bytes = vec![0u8; lead + offset + step * count + 8];
        let mut s = seed;
        for k in 0..count {
            for c in 0..comps {
                let at = lead + offset + k * step + c * sz;
                s = s.wrapping_mul(1103515245).wrapping_add(12345);
                let r = s as f64 / 4294967296.0;
                let b: Vec<u8> = match ct {
                    5120 => vec![((r * 256.0).floor() as i32 - 128) as i8 as u8],
                    5121 => vec![(r * 256.0).floor() as u8],
                    5122 => (((r * 65536.0).floor() as i32 - 32768) as i16)
                        .to_le_bytes()
                        .to_vec(),
                    5123 => ((r * 65536.0).floor() as u16).to_le_bytes().to_vec(),
                    5125 => ((r * (1u32 << 24) as f64).floor() as u32)
                        .to_le_bytes()
                        .to_vec(),
                    _ => (((r - 0.5) * 1000.0) as f32).to_le_bytes().to_vec(),
                };
                bytes[at..at + sz].copy_from_slice(&b);
            }
        }
        let accessor = GltfAccessor {
            buffer_view: Some(0),
            byte_offset: Some(offset),
            component_type: ct,
            normalized: Some(normalized),
            count,
            type_: ty.into(),
            sparse: None,
        };
        AccessorFile {
            gltf: GltfJson {
                accessors: Some(vec![accessor]),
                buffer_views: Some(vec![BufferView {
                    byte_stride: stride.filter(|&s| s != 0),
                }]),
            },
            views: vec![Some(bytes[lead..].to_vec())],
        }
    }

    /// The accessor value by value, as the TS test's `reference`.
    fn reference(f: &AccessorFile) -> Vec<f32> {
        let a = &f.gltf.accessors.as_ref().unwrap()[0];
        let comps = components_of(&a.type_).unwrap();
        let sz = size(a.component_type);
        let bytes = f.views[0].as_ref().unwrap();
        let stride = f.gltf.buffer_views.as_ref().unwrap()[0]
            .byte_stride
            .unwrap_or(comps * sz);
        let base = a.byte_offset.unwrap_or(0);
        let mut out = vec![];
        for k in 0..a.count {
            for c in 0..comps {
                out.push(read_one(bytes, base + k * stride + c * sz, a).unwrap() as f32);
            }
        }
        out
    }

    #[test]
    fn accessors_read_as_the_dataview_reads_them() {
        let mut cases: Vec<(u32, &str, Option<usize>, bool)> = vec![];
        for t in [5120, 5121, 5122, 5123] {
            for ty in ["VEC2", "VEC3", "VEC4"] {
                for n in [false, true] {
                    for s in [None, Some(8), Some(12)] {
                        cases.push((t, ty, s, n));
                    }
                }
            }
        }
        for ty in ["SCALAR", "VEC2", "VEC3", "VEC4"] {
            for s in [None, Some(16), Some(20)] {
                cases.push((5126, ty, s, false));
            }
        }
        cases.push((5125, "SCALAR", None, false));
        for (ct, ty, stride, norm) in cases {
            if stride.is_some_and(|s| s < size(ct) * components_of(ty).unwrap()) {
                continue;
            }
            for offset in [0, 4] {
                let fast = file(ct, ty, 37, stride, offset, 8, norm, 7);
                let slow = file(ct, ty, 37, stride, offset, 9, norm, 7);
                let (a, ca) = read_accessor(&fast, 0).unwrap();
                let (b, _) = read_accessor(&slow, 0).unwrap();
                assert_eq!(ca, components_of(ty).unwrap());
                assert_eq!(a, reference(&fast));
                assert_eq!(b, reference(&slow));
                assert_eq!(a, b);
            }
        }
    }

    #[test]
    fn triangles_packed_and_strided() {
        for ct in [5121, 5123, 5125] {
            for stride in [None, Some(8)] {
                let fast = file(ct, "SCALAR", 61, stride, 4, 8, false, 3);
                let slow = file(ct, "SCALAR", 61, stride, 4, 9, false, 3);
                let a = read_indices(&fast, 0).unwrap();
                assert_eq!(a, read_indices(&slow, 0).unwrap());
                let r: Vec<u32> = reference(&slow).iter().map(|&v| v as u32).collect();
                assert_eq!(a, r);
            }
        }
    }
}
