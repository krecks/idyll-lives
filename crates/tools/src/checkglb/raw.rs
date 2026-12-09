//! A `.glb`'s accessors as the file has them (uncompressed, not sparse), read raw and as numbers, and a
//! primitive's indices.

use super::glb::{Glb, R, int, item, key};
use super::py::J;

/// An accessor's elements as the file has them.
pub struct Raw<'a> {
    bin: &'a [u8],
    at: usize,
    stride: usize,
    /// Bytes per element.
    pub size: usize,
    pub count: usize,
    /// glTF's component type (5126: float).
    pub component: i64,
    /// Components per element.
    pub width: usize,
    pub normalized: bool,
}

/// The accessor `index` of the file, uncompressed and not sparse (the source models are neither).
pub fn raw<'a>(g: &'a Glb, index: &J) -> R<Raw<'a>> {
    let acc = item(&g.gltf, "accessors", index)?;
    if !acc.has("bufferView") || acc.get("sparse").is_some_and(J::truthy) {
        return Err("an accessor without a buffer view, or a sparse one".into());
    }
    let view = item(&g.gltf, "bufferViews", key(acc, "bufferView")?)?;
    if view.get("extensions").is_some_and(J::truthy) {
        return Err("a compressed buffer view".into());
    }
    let kind = key(acc, "type")?;
    let width = match kind.str() {
        Some("SCALAR") => 1,
        Some("VEC2") => 2,
        Some("VEC3") => 3,
        Some("VEC4") | Some("MAT2") => 4,
        Some("MAT3") => 9,
        Some("MAT4") => 16,
        _ => return Err(format!("an accessor of type {}", super::py::repr(kind))),
    };
    let component = int(acc, "componentType", 0)?;
    let bytes = match component {
        5120 | 5121 => 1,
        5122 | 5123 => 2,
        5125 | 5126 => 4,
        other => return Err(format!("an accessor of component type {other}")),
    };
    let size = width * bytes;
    let count = int(acc, "count", 0)?.max(0) as usize;
    let at = int(view, "byteOffset", 0)? + int(acc, "byteOffset", 0)?;
    let stride = match view.get("byteStride").filter(|s| s.truthy()) {
        Some(_) => int(view, "byteStride", 0)?,
        None => size as i64,
    };
    if at < 0 || stride < size as i64 {
        return Err("an accessor outside the file's buffer".into());
    }
    let (at, stride) = (at as usize, stride as usize);
    if count > 0 && at + (count - 1) * stride + size > g.bin.len() {
        return Err(format!(
            "an accessor of {count} elements at {at} reaches past the buffer's {} bytes",
            g.bin.len()
        ));
    }
    Ok(Raw {
        bin: &g.bin,
        at,
        stride,
        size,
        count,
        component,
        width,
        normalized: acc.get("normalized").is_some_and(J::truthy),
    })
}

impl Raw<'_> {
    /// Element `i`'s bytes.
    pub fn element(&self, i: usize) -> &[u8] {
        let at = self.at + i * self.stride;
        &self.bin[at..at + self.size]
    }

    /// Every component as a number (integers as the spec reads them: normalised if flagged), element after element.
    pub fn floats(&self) -> Vec<f64> {
        let step = self.size / self.width;
        let mut out = Vec::with_capacity(self.count * self.width);
        for i in 0..self.count {
            for c in self.element(i).chunks(step) {
                let (v, top) = match self.component {
                    5126 => (f32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f64, None),
                    5120 => (c[0] as i8 as f64, Some(127.0)),
                    5121 => (c[0] as f64, Some(255.0)),
                    5122 => (i16::from_le_bytes([c[0], c[1]]) as f64, Some(32767.0)),
                    5123 => (u16::from_le_bytes([c[0], c[1]]) as f64, Some(65535.0)),
                    _ => (u32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f64, None),
                };
                out.push(match top {
                    Some(top) if self.normalized => (v / top).max(-1.0),
                    _ => v,
                });
            }
        }
        out
    }

    /// The elements as indices (a scalar accessor of unsigned integers).
    pub fn indices(&self) -> R<Vec<u32>> {
        if self.width != 1 || !matches!(self.component, 5121 | 5123 | 5125) {
            return Err("indices that are no unsigned integers".into());
        }
        Ok((0..self.count)
            .map(|i| {
                let c = self.element(i);
                match self.component {
                    5121 => c[0] as u32,
                    5123 => u16::from_le_bytes([c[0], c[1]]) as u32,
                    _ => u32::from_le_bytes([c[0], c[1], c[2], c[3]]),
                }
            })
            .collect())
    }
}

/// A primitive's indices: its `indices` accessor, or one after another for one without, each a vertex it has.
pub fn indices(g: &Glb, prim: &J, vertices: usize) -> R<Vec<u32>> {
    let idx = match prim.get("indices") {
        Some(i) => raw(g, i)?.indices()?,
        None => (0..vertices as u32).collect(),
    };
    match idx.iter().find(|i| **i as usize >= vertices) {
        Some(i) => Err(format!("index {i} of a primitive with {vertices} vertices")),
        None => Ok(idx),
    }
}

#[cfg(test)]
mod tests {
    use super::super::glb::parse_glb;
    use super::super::glb::tests::glb;
    use super::*;

    #[test]
    fn accessors_are_read_raw_and_as_numbers() {
        // Two shorts with a stride of 4, a normalised byte pair, and a float.
        let mut bin = vec![7, 0, 0xEE, 0xEE, 9, 0, 0xEE, 0xEE, 255, 0];
        bin.extend([0u8; 2]);
        bin.extend(1.5f32.to_le_bytes());
        let json = r#"{"bufferViews": [{"byteOffset": 0, "byteLength": 8, "byteStride": 4}, {"byteOffset": 8, "byteLength": 2},
            {"byteOffset": 12, "byteLength": 4}, {"byteOffset": 12, "byteLength": 400}],
            "accessors": [{"bufferView": 0, "componentType": 5123, "type": "SCALAR", "count": 2},
            {"bufferView": 1, "componentType": 5121, "normalized": true, "type": "VEC2", "count": 1},
            {"bufferView": 2, "componentType": 5126, "type": "SCALAR", "count": 1},
            {"bufferView": 3, "componentType": 5126, "type": "VEC3", "count": 30},
            {"componentType": 5126, "type": "VEC3", "count": 1}]}"#;
        let g = parse_glb(&glb(json, &bin)).unwrap();
        let read = |i: i64| raw(&g, &J::Int(i));
        let shorts = read(0).unwrap();
        assert_eq!(
            (shorts.element(1), shorts.indices().unwrap()),
            (&[9u8, 0][..], vec![7, 9])
        );
        assert_eq!(read(1).unwrap().floats(), [1.0, 0.0]);
        assert_eq!(read(2).unwrap().floats(), [1.5]);
        assert!(read(2).unwrap().indices().is_err(), "floats are no indices");
        assert!(read(3).err().unwrap().contains("reaches past the buffer"));
        assert!(read(4).is_err(), "no buffer view");
    }
}
