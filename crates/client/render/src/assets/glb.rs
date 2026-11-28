//! A `.glb` file's container: its JSON (the subset of glTF the game reads) and its buffer views as bytes, the
//! views compressed with `EXT_meshopt_compression` decoded by the pure-Rust meshopt decoder (RUST-PLAN.md 5,
//! "Mesh and texture decoders"). Every view is decoded before the file is read (`pc/container.ts` had to wait
//! for the last one: Firefox drew boxes without that).

use client_scene::gltf_accessors::{AccessorFile, BufferView, GltfAccessor, GltfJson};
use serde::Deserialize;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Gltf {
    pub scene: Option<usize>,
    pub scenes: Vec<Scene>,
    pub nodes: Vec<Node>,
    pub meshes: Vec<Mesh>,
    pub accessors: Vec<GltfAccessor>,
    pub buffer_views: Vec<View>,
    pub buffers: Vec<Buffer>,
    pub materials: Vec<Material>,
    pub animations: Vec<Animation>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Scene {
    pub nodes: Vec<usize>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Node {
    pub name: Option<String>,
    pub children: Vec<usize>,
    pub mesh: Option<usize>,
    pub matrix: Option<[f64; 16]>,
    pub translation: Option<[f64; 3]>,
    pub rotation: Option<[f64; 4]>,
    pub scale: Option<[f64; 3]>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Mesh {
    pub primitives: Vec<Primitive>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Primitive {
    pub attributes: std::collections::BTreeMap<String, usize>,
    pub indices: Option<usize>,
    pub material: Option<usize>,
    pub mode: Option<u32>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct View {
    pub buffer: usize,
    pub byte_offset: usize,
    pub byte_length: usize,
    pub byte_stride: Option<usize>,
    pub extensions: Option<ViewExtensions>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct ViewExtensions {
    #[serde(rename = "EXT_meshopt_compression")]
    pub meshopt: Option<Meshopt>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Meshopt {
    pub buffer: usize,
    pub byte_offset: usize,
    pub byte_length: usize,
    pub byte_stride: usize,
    pub count: usize,
    pub mode: String,
    pub filter: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Buffer {
    pub byte_length: usize,
    pub uri: Option<String>,
}

/// A file's material as glTF has it (the game restyles it by name: `FilePiece::material_name`).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Material {
    pub name: Option<String>,
    pub pbr_metallic_roughness: Option<Pbr>,
    pub emissive_factor: Option<[f64; 3]>,
    pub alpha_mode: Option<String>,
    pub alpha_cutoff: Option<f64>,
    pub double_sided: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Pbr {
    pub base_color_factor: Option<[f64; 4]>,
    pub metallic_factor: Option<f64>,
    pub roughness_factor: Option<f64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Animation {
    pub name: Option<String>,
    pub channels: Vec<Channel>,
    pub samplers: Vec<Sampler>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Channel {
    pub sampler: usize,
    pub target: Target,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Target {
    pub node: Option<usize>,
    pub path: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Sampler {
    pub input: usize,
    pub output: usize,
    pub interpolation: Option<String>,
}

/// A file's JSON and its views' bytes. `accessors` (moved out of the JSON) read them.
pub struct Glb {
    pub gltf: Gltf,
    pub accessors: AccessorFile,
}

fn word(bytes: &[u8], at: usize) -> Result<u32, String> {
    bytes
        .get(at..at + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or_else(|| "the file ends inside its header".into())
}

/// Reads a `.glb` file: its JSON chunk, its binary chunk (the file's one buffer), every view as bytes.
pub fn read(bytes: &[u8]) -> Result<Glb, String> {
    if word(bytes, 0)? != 0x4654_6C67 || word(bytes, 4)? != 2 {
        return Err("not a glTF 2 binary file".into());
    }
    let length = (word(bytes, 8)? as usize).min(bytes.len());
    let mut json = None;
    let mut bin: &[u8] = &[];
    let mut at = 12;
    while at + 8 <= length {
        let size = word(bytes, at)? as usize;
        let kind = word(bytes, at + 4)?;
        let chunk = bytes
            .get(at + 8..at + 8 + size)
            .ok_or("a chunk runs past the file's end")?;
        match kind {
            0x4E4F_534A => json = Some(chunk),
            0x004E_4942 if bin.is_empty() => bin = chunk,
            _ => {}
        }
        at += 8 + size;
    }
    let mut gltf: Gltf = serde_json::from_slice(json.ok_or("no JSON chunk")?)
        .map_err(|e| format!("its JSON: {e}"))?;
    let buffer = |index: usize| -> Result<&[u8], String> {
        match gltf.buffers.get(index) {
            Some(b) if index == 0 && b.uri.is_none() => Ok(bin),
            _ => Err(format!(
                "buffer {index} is not the file's own (no other is read)"
            )),
        }
    };
    let mut views = Vec::with_capacity(gltf.buffer_views.len());
    for (i, view) in gltf.buffer_views.iter().enumerate() {
        let bytes = match &view.extensions.as_ref().and_then(|e| e.meshopt.as_ref()) {
            Some(m) => {
                let source = buffer(m.buffer)?
                    .get(m.byte_offset..m.byte_offset + m.byte_length)
                    .ok_or_else(|| format!("view {i}: its compressed bytes run past the buffer"))?;
                decode_meshopt(m, source).map_err(|e| format!("view {i}: {e}"))?
            }
            None => buffer(view.buffer)?
                .get(view.byte_offset..view.byte_offset + view.byte_length)
                .ok_or_else(|| format!("view {i} runs past the buffer"))?
                .to_vec(),
        };
        views.push(Some(bytes));
    }
    let accessors = AccessorFile {
        gltf: GltfJson {
            accessors: Some(std::mem::take(&mut gltf.accessors)),
            buffer_views: Some(
                gltf.buffer_views
                    .iter()
                    .map(|v| BufferView {
                        byte_stride: v.byte_stride,
                    })
                    .collect(),
            ),
        },
        views,
    };
    Ok(Glb { gltf, accessors })
}

/// One view's bytes decoded (`MeshoptDecoder.decodeGltfBuffer`): vertices, triangles or a list of indices, and
/// the filter the encoder put on them.
fn decode_meshopt(m: &Meshopt, source: &[u8]) -> Result<Vec<u8>, String> {
    use meshoptimizer as mo;
    let fail = |e: mo::Error| format!("meshopt: {e:?}");
    let mut out = vec![0u8; m.count * m.byte_stride];
    match (m.mode.as_str(), m.byte_stride) {
        ("ATTRIBUTES", stride) => {
            mo::decode_vertex_buffer(&mut out, m.count, stride, source, source.len())
                .map_err(fail)?
        }
        (mode @ ("TRIANGLES" | "INDICES"), 2) => {
            let mut ix = vec![0u16; m.count];
            if mode == "TRIANGLES" {
                mo::decode_index_buffer(&mut ix, m.count, source, source.len()).map_err(fail)?;
            } else {
                mo::decode_index_sequence(&mut ix, m.count, source, source.len()).map_err(fail)?;
            }
            out = ix.iter().flat_map(|i| i.to_le_bytes()).collect();
        }
        (mode @ ("TRIANGLES" | "INDICES"), 4) => {
            let mut ix = vec![0u32; m.count];
            if mode == "TRIANGLES" {
                mo::decode_index_buffer(&mut ix, m.count, source, source.len()).map_err(fail)?;
            } else {
                mo::decode_index_sequence(&mut ix, m.count, source, source.len()).map_err(fail)?;
            }
            out = ix.iter().flat_map(|i| i.to_le_bytes()).collect();
        }
        (mode, stride) => return Err(format!("mode {mode} with a stride of {stride}")),
    }
    match m.filter.as_deref().unwrap_or("NONE") {
        "NONE" => {}
        "OCTAHEDRAL" => mo::decode_filter_oct(&mut out, m.count, m.byte_stride).map_err(fail)?,
        "QUATERNION" => mo::decode_filter_quat(&mut out, m.count, m.byte_stride).map_err(fail)?,
        "EXPONENTIAL" => mo::decode_filter_exp(&mut out, m.count, m.byte_stride).map_err(fail)?,
        "COLOR" => mo::decode_filter_color(&mut out, m.count, m.byte_stride).map_err(fail)?,
        other => return Err(format!("the meshopt filter {other}")),
    }
    Ok(out)
}
