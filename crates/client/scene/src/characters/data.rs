//! A character set (`rig.json` version 5 plus binaries).
//!
//! One shared skeleton, per-body meshes and rest pose, the face morphs and the animation clips (made in code at
//! load, `clips/`, unless the set ships baked ones in `anims`). The fetching is the loader's: the
//! functions here take the bytes of the files (`CharacterSet::parse`, `add_stage`, `add_close_up`).
//!
//! Space: the game's left-handed world, y up, characters face +z, their left is -x. Quaternions are (x, y, z, w);
//! matrices are column-major.

use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer};
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::rc::Rc;

/// A map that keeps its keys in the order of the file: lookups are linear, the maps are small.
#[derive(Clone, Debug)]
pub struct OrdMap<T>(pub Vec<(String, T)>);

impl<T> Default for OrdMap<T> {
    fn default() -> Self {
        OrdMap(Vec::new())
    }
}

impl<T> OrdMap<T> {
    pub fn get(&self, key: &str) -> Option<&T> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
    pub fn get_mut(&mut self, key: &str) -> Option<&mut T> {
        self.0.iter_mut().find(|(k, _)| k == key).map(|(_, v)| v)
    }
    pub fn contains(&self, key: &str) -> bool {
        self.get(key).is_some()
    }
    /// Sets `key` (kept where it was if there, else last).
    pub fn insert(&mut self, key: String, value: T) {
        match self.get_mut(&key) {
            Some(v) => *v = value,
            None => self.0.push((key, value)),
        }
    }
    pub fn iter(&self) -> impl Iterator<Item = (&String, &T)> {
        self.0.iter().map(|(k, v)| (k, v))
    }
    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.0.iter().map(|(k, _)| k)
    }
    pub fn values(&self) -> impl Iterator<Item = &T> {
        self.0.iter().map(|(_, v)| v)
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for OrdMap<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V<T>(std::marker::PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for V<T> {
            type Value = OrdMap<T>;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a map")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<OrdMap<T>, A::Error> {
                let mut out = Vec::new();
                while let Some((k, v)) = a.next_entry::<String, T>()? {
                    out.push((k, v));
                }
                Ok(OrdMap(out))
            }
        }
        d.deserialize_map(V(std::marker::PhantomData))
    }
}

#[derive(Clone, Debug, Default)]
pub struct MeshPart {
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    pub indices: Vec<u16>,
    /// Bone indices / weights (4 per vertex) as floats.
    pub joints: Vec<f32>,
    pub weights: Vec<f32>,
    /// Per-vertex shader fields (4 per vertex).
    pub fields: Vec<f32>,
    /// Per-vertex tone (4 per vertex): lip / cheek blush, hand shade, hair clump bands, baked occlusion.
    pub tone: Vec<f32>,
    /// Face morphs (4 per vertex, None if no morph moves this part): the part's block in the morph texture
    /// (-1 for vertices no morph moves), the slot in the block, slots in the block.
    pub morph: Option<Vec<f32>>,
    pub min: [f64; 3],
    pub max: [f64; 3],
}

/// Face morphs of the whole set in one half-float RGBA texture (`width` texels per row).
#[derive(Clone, Debug)]
pub struct MorphSet {
    pub channels: Vec<String>,
    pub channel: HashMap<String, usize>,
    /// How many of the channels are the expression's (the first; the identity channels follow).
    pub expressions: usize,
    /// The eyeballs an identity channel moves, per base body: 4 numbers a channel (from `expressions` on).
    pub eyes: HashMap<String, Vec<f32>>,
    pub header_texels: usize,
    pub width: usize,
    pub height: usize,
    /// Half floats (RGBA).
    pub data: Vec<u16>,
}

#[derive(Clone, Debug, Deserialize, Default)]
pub struct GarmentCut {
    pub sleeve: Option<f64>,
    pub hem: Option<f64>,
    pub crew: Option<f64>,
    pub scoop: Option<f64>,
    pub waist: Option<f64>,
    pub leg: Option<f64>,
    pub shoe: Option<f64>,
    pub skirt: Option<bool>,
    pub over: Option<bool>,
    pub colour: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct PartMorph {
    pub count: usize,
    pub ranges: Vec<usize>,
    #[serde(rename = "morphVerts")]
    pub morph_verts: usize,
    #[serde(rename = "morphSlots")]
    pub morph_slots: usize,
    #[serde(rename = "morphPositions")]
    pub morph_positions: usize,
    #[serde(rename = "morphNormals")]
    pub morph_normals: usize,
}

/// A mesh part in a binary (byte offsets).
#[derive(Clone, Debug, Deserialize)]
pub struct PartJson {
    pub vertices: usize,
    pub indices: usize,
    pub positions: usize,
    pub normals: usize,
    pub joints: usize,
    pub weights: usize,
    pub fields: Option<usize>,
    pub tone: Option<usize>,
    pub index: usize,
    pub morph: Option<PartMorph>,
    pub min: [f64; 3],
    pub max: [f64; 3],
}

#[derive(Clone, Debug, Deserialize)]
pub struct DeltaEntry {
    pub positions: usize,
    pub normals: usize,
}

#[derive(Clone, Debug, Deserialize)]
pub struct HdDeltas {
    pub mesh: String,
    pub parts: BTreeMap<String, DeltaEntry>,
}

/// A life stage's shape of a base body: per part position deltas and normals, and its skeleton.
#[derive(Clone, Debug, Deserialize)]
pub struct StageJson {
    pub mesh: String,
    pub height: f64,
    #[serde(rename = "restT")]
    pub rest_t: Vec<f64>,
    #[serde(rename = "restQ")]
    pub rest_q: Option<Vec<f64>>,
    #[serde(rename = "inverseBind")]
    pub inverse_bind: Vec<f64>,
    pub pre: Option<Vec<f64>>,
    pub post: Option<Vec<f64>>,
    #[serde(rename = "pelvisScale")]
    pub pelvis_scale: f64,
    #[serde(rename = "seatDrop")]
    pub seat_drop: Option<f64>,
    #[serde(rename = "eyeY")]
    pub eye_y: Option<f64>,
    #[serde(rename = "faceScale")]
    pub face_scale: Option<f64>,
    pub grip: Option<[f64; 3]>,
    pub parts: BTreeMap<String, DeltaEntry>,
    pub hd: Option<HdDeltas>,
    #[serde(rename = "skinRef")]
    pub skin_ref: Option<[f64; 3]>,
}

/// A base body's close-up body, in a file of its own.
#[derive(Clone, Debug, Deserialize)]
pub struct CloseUpJson {
    pub mesh: String,
    pub parts: BTreeMap<String, PartJson>,
}

#[derive(Clone, Debug)]
pub struct BodyData {
    /// `female`, `male`, or a life stage of one (`female.child`).
    pub name: String,
    /// The binary's file name (a stage's own is in its `StageJson`).
    pub mesh: String,
    /// The base body this one shares materials, skeleton and clothes cuts with.
    pub family: String,
    /// Life stage this body is shaped for (content `life.stages` id).
    pub stage: String,
    pub height: f64,
    /// Top of the head above the head joint (m, bind pose).
    pub head_above: f64,
    pub seat_drop: Option<f64>,
    pub eye_y: Option<f64>,
    pub face_scale: f64,
    /// Left palm centre relative to the wrist (m, bind pose; the right mirrors x).
    pub grip: Option<[f64; 3]>,
    pub rest_t: Vec<f32>,
    pub rest_q: Vec<f32>,
    pub inverse_bind: Vec<f32>,
    pub pre: Vec<f32>,
    pub post: Vec<f32>,
    pub pelvis_scale: f64,
    pub skin_ref: [f64; 3],
    pub parts: OrdMap<MeshPart>,
    /// In the file's order (the creator lists them so: `previews.wardrobe`).
    pub garments: OrdMap<GarmentCut>,
    pub stages: BTreeMap<String, StageJson>,
    pub close_up: Option<CloseUpJson>,
    /// The body's skin in chunks (part name -> the garments that hide it completely).
    pub body_chunks: OrdMap<Vec<String>>,
}

#[derive(Clone, Debug)]
pub struct Clip {
    pub name: String,
    pub frames: usize,
    pub looped: bool,
    /// frames * clipBones * 4, int16-normalised quaternions.
    pub q: Vec<i16>,
    /// frames * 3 pelvis translations (source skeleton).
    pub pelvis: Vec<f32>,
    /// Ground speed of the planted foot (m/s, source scale) for locomotion clips.
    pub speed: f64,
    pub duration: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Reference {
    pub thigh: f64,
    pub shin: f64,
}

#[derive(Clone, Debug)]
pub struct ReferenceJson {
    pub body: String,
    pub thigh: f64,
    pub shin: f64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MorphLayout {
    pub texels: usize,
    pub positions: f64,
    pub normals: f64,
}

#[derive(Clone, Debug)]
pub struct CharacterSet {
    pub url: String,
    pub bones: Vec<String>,
    /// Bones stored in clips (the rest, the face bones, stay at rest).
    pub clip_bones: usize,
    pub face_bones: Vec<String>,
    pub parents: Vec<i32>,
    pub bone: HashMap<String, usize>,
    pub head: usize,
    /// 1 for the head bone and every bone under it (the face), else 0.
    pub in_head: Vec<u8>,
    pub fps: f64,
    pub source_pelvis: [f64; 3],
    pub source_rest_q: Vec<f32>,
    pub reference: Option<ReferenceJson>,
    pub bodies: OrdMap<Rc<BodyData>>,
    pub clips: OrdMap<Rc<Clip>>,
    /// The baked clips' binary, if the set ships them.
    pub anims: Option<String>,
    /// Stage position deltas: int16 per metre.
    pub stage_scale: f64,
    pub field_scale: f64,
    pub tone_scale: f64,
    pub morphs: Option<Rc<MorphSet>>,
    /// The morphs with those of the close-up bodies loaded so far after them (`add_close_up`): `morphs` itself
    /// until one is, then a larger copy.
    pub close_up_morphs: Option<Rc<MorphSet>>,
    pub morph_layout: Option<MorphLayout>,
}

#[derive(Deserialize)]
struct IdentityJson {
    first: usize,
    eyes: Option<BTreeMap<String, BTreeMap<String, Vec<f64>>>>,
}

#[derive(Deserialize)]
struct MorphsJson {
    channels: Vec<String>,
    scale: f64,
    #[serde(rename = "normalScale")]
    normal_scale: f64,
    identity: Option<IdentityJson>,
}

#[derive(Deserialize)]
struct ClipJson {
    frames: usize,
    #[serde(rename = "loop")]
    looped: bool,
    offset: usize,
    #[serde(rename = "pelvisOffset")]
    pelvis_offset: usize,
    speed: Option<f64>,
}

#[derive(Deserialize)]
struct RefJson {
    body: String,
    thigh: f64,
    shin: f64,
}

#[derive(Deserialize)]
struct FaceJson {
    bones: Vec<String>,
}

#[derive(Deserialize)]
struct BodyJson {
    mesh: String,
    height: f64,
    #[serde(rename = "restT")]
    rest_t: Vec<f64>,
    #[serde(rename = "restQ")]
    rest_q: Option<Vec<f64>>,
    #[serde(rename = "inverseBind")]
    inverse_bind: Vec<f64>,
    pre: Option<Vec<f64>>,
    post: Option<Vec<f64>>,
    #[serde(rename = "pelvisScale")]
    pelvis_scale: f64,
    #[serde(rename = "seatDrop")]
    seat_drop: Option<f64>,
    #[serde(rename = "eyeY")]
    eye_y: Option<f64>,
    #[serde(rename = "faceScale")]
    face_scale: Option<f64>,
    grip: Option<[f64; 3]>,
    #[serde(rename = "skinRef")]
    skin_ref: Option<[f64; 3]>,
    garments: Option<OrdMap<GarmentCut>>,
    stage: Option<String>,
    stages: Option<BTreeMap<String, StageJson>>,
    #[serde(rename = "bodyChunks")]
    body_chunks: Option<OrdMap<Vec<String>>>,
    parts: OrdMap<PartJson>,
    hd: Option<CloseUpJson>,
}

#[derive(Deserialize)]
struct RigJson {
    bones: Vec<String>,
    #[serde(rename = "clipBones")]
    clip_bones: Option<usize>,
    #[serde(rename = "fieldScale")]
    field_scale: Option<f64>,
    face: Option<FaceJson>,
    parents: Vec<i32>,
    head: usize,
    fps: f64,
    #[serde(rename = "sourcePelvis")]
    source_pelvis: [f64; 3],
    #[serde(rename = "sourceRestQ")]
    source_rest_q: Vec<f64>,
    reference: Option<RefJson>,
    anims: Option<String>,
    #[serde(rename = "stageScale")]
    stage_scale: Option<f64>,
    #[serde(rename = "toneScale")]
    tone_scale: Option<f64>,
    morphs: Option<MorphsJson>,
    clips: Option<OrdMap<ClipJson>>,
    bodies: OrdMap<BodyJson>,
}

pub const MORPH_WIDTH: usize = 2048;

/// The close-up body: the whole body one subdivision finer than `body`, drawn in its place where one resident
/// fills the view (the creator's stage). In files of its own, which play never fetches.
pub const CLOSE_UP: &str = "hd.body";

/// A part's morphs laid out in the morph texture from texel `base`.
struct MorphBlock<'a> {
    buf: &'a [u8],
    m: &'a PartMorph,
    base: usize,
    local: Vec<i32>,
}

/// Bytes `n` reads of `used` bytes each, `stride` apart, take (the last read's end).
fn strided(n: usize, stride: usize, used: usize) -> usize {
    if n == 0 { 0 } else { (n - 1) * stride + used }
}

/// Whether every block (byte offset, length) lies within `buf`: a file that is not the one asked for (a server's page
/// answering for a missing file) is refused instead of read past its end.
fn within(buf: &[u8], blocks: &[(usize, usize)]) -> bool {
    blocks
        .iter()
        .all(|&(at, n)| at.checked_add(n).is_some_and(|end| end <= buf.len()))
}

/// The blocks `read_part` (and `morph_block`) read of a part.
fn part_blocks(p: &PartJson) -> Vec<(usize, usize)> {
    let n = p.vertices;
    let mut b = vec![
        (p.positions, n * 12),
        (p.normals, strided(n, 8, 6)),
        (p.joints, n * 4),
        (p.weights, n * 4),
        (p.index, p.indices * 2),
    ];
    b.extend(p.fields.map(|o| (o, n * 8)));
    b.extend(p.tone.map(|o| (o, n * 8)));
    if let Some(m) = &p.morph {
        let e = m.ranges.last().copied().unwrap_or(0);
        b.extend([
            (m.morph_verts, m.count * 2),
            (m.morph_slots, e * 2),
            (m.morph_positions, strided(e, 8, 6)),
            (m.morph_normals, strided(e, 4, 3)),
        ]);
    }
    b
}

/// The blocks `stage_part` reads for a part of `n` vertices.
fn delta_blocks(e: &DeltaEntry, n: usize) -> [(usize, usize); 2] {
    [
        (e.positions, strided(n, 8, 6)),
        (e.normals, strided(n, 4, 3)),
    ]
}

fn le_u16(buf: &[u8], off: usize, i: usize) -> u16 {
    u16::from_le_bytes([buf[off + i * 2], buf[off + i * 2 + 1]])
}
fn le_i16(buf: &[u8], off: usize, i: usize) -> i16 {
    le_u16(buf, off, i) as i16
}
fn le_f32(buf: &[u8], off: usize, i: usize) -> f32 {
    f32::from_le_bytes(buf[off + i * 4..off + i * 4 + 4].try_into().unwrap())
}

/// The block of a part of `n` vertices with morphs `m`, from texel `at`: the block, the part's morph attribute and
/// the texel after it.
fn morph_block<'a>(
    buf: &'a [u8],
    m: &'a PartMorph,
    n: usize,
    c_count: usize,
    header_texels: usize,
    at: usize,
) -> (MorphBlock<'a>, Vec<f32>, usize) {
    let mut local = vec![-1i32; c_count];
    let mut used = 0usize;
    for c in 0..c_count {
        if m.ranges[c + 1] > m.ranges[c] {
            local[c] = used as i32;
            used += 1;
        }
    }
    let mut attr = vec![0f32; n * 4];
    for v in 0..n {
        attr[v * 4] = -1.0;
    }
    for s in 0..m.count {
        let o = le_u16(buf, m.morph_verts, s) as usize * 4;
        attr[o] = at as f32;
        attr[o + 1] = s as f32;
        attr[o + 2] = m.count as f32;
    }
    (
        MorphBlock {
            buf,
            m,
            base: at,
            local,
        },
        attr,
        at + header_texels + used * m.count * 2,
    )
}

/// Writes `blocks` into the morph texture's `data` (`ps`, `ns`: what the binaries' positions and normals are times).
fn write_morph_blocks(
    data: &mut [u16],
    blocks: &[MorphBlock],
    c_count: usize,
    header_texels: usize,
    ps: f64,
    ns: f64,
) {
    for MorphBlock {
        buf,
        m,
        base,
        local,
    } in blocks
    {
        for c in 0..c_count {
            data[(base + (c >> 2)) * 4 + (c & 3)] = to_half(f64::from(local[c]));
        }
        for c in 0..c_count {
            if local[c] < 0 {
                continue;
            }
            let start = base + header_texels + local[c] as usize * m.count * 2;
            for e in m.ranges[c]..m.ranges[c + 1] {
                let t = (start + le_u16(buf, m.morph_slots, e) as usize * 2) * 4;
                for k in 0..3 {
                    data[t + k] =
                        to_half(f64::from(le_i16(buf, m.morph_positions, e * 4 + k)) * ps);
                    data[t + 4 + k] =
                        to_half(f64::from(buf[m.morph_normals + e * 4 + k] as i8) * ns);
                }
            }
        }
    }
}

/// Height of bone `b`'s joint in the bind pose, from its inverse bind matrix (column-major, rigid).
fn joint_y(inverse_bind: &[f32], b: usize) -> f64 {
    let m = b * 16;
    let i = |k: usize| f64::from(inverse_bind[m + k]);
    -(i(4) * i(12) + i(5) * i(13) + i(6) * i(14))
}

/// Rest rotations of `n` bones: the given ones, else identity.
fn rest_rotations(q: &Option<Vec<f64>>, n: usize) -> Vec<f32> {
    match q {
        Some(q) => q.iter().map(|v| *v as f32).collect(),
        None => {
            let mut out = vec![0f32; n * 4];
            for b in 0..n {
                out[b * 4 + 3] = 1.0;
            }
            out
        }
    }
}

fn floats(v: &[f64]) -> Vec<f32> {
    v.iter().map(|x| *x as f32).collect()
}

/// IEEE half float bits of `v` (round to nearest; no NaN / infinity inputs).
pub fn to_half(v: f64) -> u16 {
    let x = (v as f32).to_bits();
    let sign = ((x >> 16) & 0x8000) as i32;
    let e = ((x >> 23) & 0xff) as i32 - 127 + 15;
    let m = (x & 0x7fffff) as i32;
    if e <= 0 {
        if e < -10 {
            return sign as u16;
        }
        let mm = m | 0x800000;
        return (sign | ((mm >> (14 - e)) + ((mm >> (13 - e)) & 1))) as u16;
    }
    if e >= 31 {
        return (sign | 0x7bff) as u16;
    }
    ((sign | (e << 10) | (m >> 13)) + ((m >> 12) & 1)) as u16
}

/// A mesh part's geometry from a binary.
fn read_part(buf: &[u8], p: &PartJson, field_scale: f64, tone_scale: f64) -> MeshPart {
    let n = p.vertices;
    let mut normals = vec![0f32; n * 3];
    for v in 0..n {
        for k in 0..3 {
            normals[v * 3 + k] = (f64::from(le_i16(buf, p.normals, v * 4 + k)) / 32767.0) as f32;
        }
    }
    let mut joints = vec![0f32; n * 4];
    let mut weights = vec![0f32; n * 4];
    for k in 0..n * 4 {
        joints[k] = f32::from(buf[p.joints + k]);
        weights[k] = (f64::from(buf[p.weights + k]) / 255.0) as f32;
    }
    let mut fields = vec![0f32; n * 4];
    if let Some(off) = p.fields {
        for k in 0..n * 4 {
            fields[k] = (f64::from(le_i16(buf, off, k)) * field_scale) as f32;
        }
    }
    let mut tone = vec![0f32; n * 4];
    if let Some(off) = p.tone {
        for k in 0..n * 4 {
            tone[k] = (f64::from(le_i16(buf, off, k)) * tone_scale) as f32;
        }
    }
    MeshPart {
        positions: (0..n * 3).map(|i| le_f32(buf, p.positions, i)).collect(),
        normals,
        indices: (0..p.indices).map(|i| le_u16(buf, p.index, i)).collect(),
        joints,
        weights,
        fields,
        tone,
        morph: None,
        min: p.min,
        max: p.max,
    }
}

/// A base part reshaped for a life stage from the stage's binary (position deltas, normals).
fn stage_part(stage_scale: f64, part: &MeshPart, buf: &[u8], e: &DeltaEntry) -> MeshPart {
    let inv = 1.0 / stage_scale;
    let n = part.positions.len() / 3;
    let mut positions = vec![0f32; n * 3];
    let mut normals = vec![0f32; n * 3];
    for v in 0..n {
        for k in 0..3 {
            positions[v * 3 + k] = (f64::from(part.positions[v * 3 + k])
                + f64::from(le_i16(buf, e.positions, v * 4 + k)) * inv)
                as f32;
            normals[v * 3 + k] = (f64::from(buf[e.normals + v * 4 + k] as i8) / 127.0) as f32;
        }
    }
    MeshPart {
        positions,
        normals,
        ..part.clone()
    }
}

/// Marks the head bone and its descendants (parents come before children in the rig).
fn head_bones(parents: &[i32], head: usize) -> Vec<u8> {
    let mut out = vec![0u8; parents.len()];
    for b in 0..parents.len() {
        out[b] = u8::from(b == head || (parents[b] >= 0 && out[parents[b] as usize] == 1));
    }
    out
}

impl CharacterSet {
    /// The files `parse` wants besides the rig, from the rig's text: the body binaries in `rig.bodies` order, and the
    /// baked clips' binary if there is one.
    pub fn files(rig_json: &str) -> Result<(Vec<String>, Option<String>), String> {
        let rig: RigJson = serde_json::from_str(rig_json).map_err(|e| e.to_string())?;
        Ok((
            rig.bodies.values().map(|b| b.mesh.clone()).collect(),
            rig.anims,
        ))
    }

    /// A set from its `rig.json` text, the bytes of the body binaries (`rig.bodies` order) and of the baked clips
    /// (`rig.anims`, if it names any). `url` is where the rig came from (`file` resolves names against it). Without
    /// baked clips the clips are made in code (`clips::build_clips`).
    pub fn parse(
        url: &str,
        rig_json: &str,
        mesh_bufs: &[Vec<u8>],
        anim_buf: Option<&[u8]>,
    ) -> Result<CharacterSet, String> {
        let rig: RigJson = serde_json::from_str(rig_json).map_err(|e| format!("{url}: {e}"))?;
        let nb = rig.bones.len();
        let cb = rig.clip_bones.unwrap_or(nb);
        let field_scale = 1.0 / rig.field_scale.unwrap_or(4000.0);
        let tone_scale = 1.0 / rig.tone_scale.unwrap_or(4000.0);
        if mesh_bufs.len() != rig.bodies.len() {
            return Err(format!(
                "{url}: {} binaries for {} bodies",
                mesh_bufs.len(),
                rig.bodies.len()
            ));
        }
        let mut clips = OrdMap::default();
        if let Some(buf) = anim_buf {
            for (name, c) in rig.clips.iter().flat_map(|m| m.iter()) {
                if !within(
                    buf,
                    &[
                        (c.offset, c.frames * cb * 8),
                        (c.pelvis_offset, c.frames * 12),
                    ],
                ) {
                    return Err(format!(
                        "{url}: clip {name} past the clips' file's end ({} bytes)",
                        buf.len()
                    ));
                }
                clips.insert(
                    name.clone(),
                    Rc::new(Clip {
                        name: name.clone(),
                        frames: c.frames,
                        looped: c.looped,
                        q: (0..c.frames * cb * 4)
                            .map(|i| le_i16(buf, c.offset, i))
                            .collect(),
                        pelvis: (0..c.frames * 3)
                            .map(|i| le_f32(buf, c.pelvis_offset, i))
                            .collect(),
                        speed: c.speed.unwrap_or(0.0),
                        duration: (if c.looped { c.frames } else { c.frames - 1 }) as f64 / rig.fps,
                    }),
                );
            }
        }
        // Face morphs: lay out every part's block first, then fill the texture.
        let channels: Vec<String> = rig
            .morphs
            .as_ref()
            .map(|m| m.channels.clone())
            .unwrap_or_default();
        let c_count = channels.len();
        let header_texels = c_count.div_ceil(4);
        let mut blocks: Vec<MorphBlock> = Vec::new();
        let mut texels = 0usize;
        let mut bodies = OrdMap::default();
        for (i, (name, b)) in rig.bodies.iter().enumerate() {
            let buf = &mesh_bufs[i];
            let mut parts = OrdMap::default();
            for (part_name, p) in b.parts.iter() {
                if !within(buf, &part_blocks(p)) {
                    return Err(format!(
                        "{url}: {} is not {name}'s body ({} bytes)",
                        b.mesh,
                        buf.len()
                    ));
                }
                let mut part = read_part(buf, p, field_scale, tone_scale);
                if let Some(m) = &p.morph
                    && c_count > 0
                {
                    let (block, attr, next) =
                        morph_block(buf, m, p.vertices, c_count, header_texels, texels);
                    texels = next;
                    part.morph = Some(attr);
                    blocks.push(block);
                }
                parts.insert(part_name.clone(), part);
            }
            let inverse_bind = floats(&b.inverse_bind);
            bodies.insert(
                name.clone(),
                Rc::new(BodyData {
                    name: name.clone(),
                    mesh: b.mesh.clone(),
                    family: name.clone(),
                    stage: b.stage.clone().unwrap_or_default(),
                    height: b.height,
                    head_above: b.height - joint_y(&inverse_bind, rig.head),
                    seat_drop: b.seat_drop,
                    eye_y: b.eye_y,
                    face_scale: b.face_scale.unwrap_or(1.0),
                    grip: b.grip,
                    rest_t: floats(&b.rest_t),
                    rest_q: rest_rotations(&b.rest_q, nb),
                    inverse_bind,
                    pre: rest_rotations(&b.pre, nb),
                    post: rest_rotations(&b.post, nb),
                    pelvis_scale: b.pelvis_scale,
                    skin_ref: b.skin_ref.unwrap_or([1.0, 1.0, 1.0]),
                    parts,
                    garments: b.garments.clone().unwrap_or_default(),
                    stages: b.stages.clone().unwrap_or_default(),
                    close_up: b.hd.clone(),
                    body_chunks: b
                        .body_chunks
                        .clone()
                        .unwrap_or_else(|| OrdMap(vec![("body".into(), vec![])])),
                }),
            );
        }
        let mut morphs: Option<Rc<MorphSet>> = None;
        let mut morph_layout = None;
        if !blocks.is_empty() {
            let mj = rig.morphs.as_ref().unwrap();
            let height = texels.div_ceil(MORPH_WIDTH);
            let mut data = vec![0u16; MORPH_WIDTH * height * 4];
            write_morph_blocks(
                &mut data,
                &blocks,
                c_count,
                header_texels,
                1.0 / mj.scale,
                1.0 / mj.normal_scale,
            );
            let channel: HashMap<String, usize> = channels
                .iter()
                .enumerate()
                .map(|(i, c)| (c.clone(), i))
                .collect();
            let expressions = mj.identity.as_ref().map_or(c_count, |i| i.first);
            let mut eyes = HashMap::new();
            if let Some(identity) = &mj.identity {
                for (body, moved) in identity.eyes.iter().flatten() {
                    let mut e = vec![0f32; (c_count - expressions) * 4];
                    for (name, v) in moved {
                        if let Some(&ch) = channel.get(name)
                            && ch >= expressions
                        {
                            for (k, x) in v.iter().enumerate() {
                                e[(ch - expressions) * 4 + k] = *x as f32;
                            }
                        }
                    }
                    eyes.insert(body.clone(), e);
                }
            }
            morphs = Some(Rc::new(MorphSet {
                channels: channels.clone(),
                channel,
                expressions,
                eyes,
                header_texels,
                width: MORPH_WIDTH,
                height,
                data,
            }));
            morph_layout = Some(MorphLayout {
                texels,
                positions: 1.0 / mj.scale,
                normals: 1.0 / mj.normal_scale,
            });
        }
        let bone: HashMap<String, usize> = rig
            .bones
            .iter()
            .enumerate()
            .map(|(i, n)| (n.clone(), i))
            .collect();
        let mut set = CharacterSet {
            url: url.to_string(),
            clip_bones: cb,
            face_bones: rig.face.map(|f| f.bones).unwrap_or_default(),
            in_head: head_bones(&rig.parents, rig.head),
            parents: rig.parents,
            bone,
            head: rig.head,
            fps: rig.fps,
            source_pelvis: rig.source_pelvis,
            source_rest_q: rest_rotations(&Some(rig.source_rest_q), nb),
            reference: rig.reference.map(|r| ReferenceJson {
                body: r.body,
                thigh: r.thigh,
                shin: r.shin,
            }),
            bodies,
            clips,
            anims: rig.anims,
            stage_scale: rig.stage_scale.unwrap_or(5000.0),
            field_scale: rig.field_scale.unwrap_or(4000.0),
            tone_scale: rig.tone_scale.unwrap_or(4000.0),
            close_up_morphs: morphs.clone(),
            morphs,
            morph_layout,
            bones: rig.bones,
        };
        // Without baked clips, the clips are made in code (clips/).
        if anim_buf.is_none() {
            for (name, clip) in super::clips::build_clips(&set) {
                set.clips.insert(name, Rc::new(clip));
            }
        }
        Ok(set)
    }

    /// A base body at another life stage (`female` as a `child`) from the stage's binary: the same parts reshaped, with
    /// the stage's own skeleton, kept in `bodies` as `female.child`. None when the set has no such stage or base.
    pub fn add_stage(&mut self, base: &str, stage: &str, buf: &[u8]) -> Option<&BodyData> {
        let name = format!("{base}.{stage}");
        if self.bodies.contains(&name) {
            return self.bodies.get(&name).map(|b| &**b);
        }
        let base_body = self.bodies.get(base)?;
        let info = base_body.stages.get(stage)?;
        let nb = self.bones.len();
        let mut parts = OrdMap::default();
        for (part_name, part) in base_body.parts.iter() {
            // (Not the close-up body: a stage's is in a file of its own.)
            if let Some(e) = info.parts.get(part_name) {
                if !within(buf, &delta_blocks(e, part.positions.len() / 3)) {
                    return None;
                }
                parts.insert(
                    part_name.clone(),
                    stage_part(self.stage_scale, part, buf, e),
                );
            }
        }
        let inverse_bind = floats(&info.inverse_bind);
        let body = BodyData {
            name: name.clone(),
            mesh: info.mesh.clone(),
            stage: stage.to_string(),
            height: info.height,
            head_above: info.height - joint_y(&inverse_bind, self.head),
            seat_drop: info.seat_drop,
            eye_y: info.eye_y,
            face_scale: info.face_scale.unwrap_or(1.0),
            grip: info.grip,
            rest_t: floats(&info.rest_t),
            rest_q: rest_rotations(&info.rest_q, nb),
            inverse_bind,
            pre: rest_rotations(&info.pre, nb),
            post: rest_rotations(&info.post, nb),
            pelvis_scale: info.pelvis_scale,
            skin_ref: info.skin_ref.unwrap_or(base_body.skin_ref),
            parts,
            stages: BTreeMap::new(),
            close_up: None,
            ..(**base_body).clone()
        };
        self.bodies.insert(name.clone(), Rc::new(body));
        self.bodies.get(&name).map(|b| &**b)
    }

    /// The close-up body of base body `base`, from the family's file: its part kept as the base's, its morphs added
    /// to `close_up_morphs` (a larger copy, the texels in use before unchanged). False when the set has none.
    pub fn add_close_up(&mut self, base: &str, buf: &[u8]) -> bool {
        let Some(body) = self.bodies.get(base) else {
            return false;
        };
        let Some(entry) = body
            .close_up
            .as_ref()
            .and_then(|i| i.parts.get(CLOSE_UP))
            .cloned()
        else {
            return false;
        };
        if !within(buf, &part_blocks(&entry)) {
            return false;
        }
        let mut part = read_part(buf, &entry, 1.0 / self.field_scale, 1.0 / self.tone_scale);
        if let (Some(m), Some(morphs), Some(layout)) = (
            &entry.morph,
            self.close_up_morphs.clone(),
            self.morph_layout,
        ) {
            let c_count = morphs.channels.len();
            let (block, attr, next) = morph_block(
                buf,
                m,
                entry.vertices,
                c_count,
                morphs.header_texels,
                layout.texels,
            );
            let height = next.div_ceil(morphs.width);
            let mut data = vec![0u16; morphs.width * height * 4];
            data[..morphs.data.len()].copy_from_slice(&morphs.data);
            write_morph_blocks(
                &mut data,
                &[block],
                c_count,
                morphs.header_texels,
                layout.positions,
                layout.normals,
            );
            part.morph = Some(attr);
            self.morph_layout = Some(MorphLayout {
                texels: next,
                ..layout
            });
            self.close_up_morphs = Some(Rc::new(MorphSet {
                height,
                data,
                ..(*morphs).clone()
            }));
        }
        Rc::make_mut(self.bodies.get_mut(base).unwrap())
            .parts
            .insert(CLOSE_UP.into(), part);
        true
    }

    /// A life stage's close-up body from the stage's deltas file (`base`'s own must be there, and the stage loaded).
    pub fn add_close_up_stage(&mut self, base: &str, stage: &str, buf: &[u8]) -> bool {
        let Some(body) = self.bodies.get(base) else {
            return false;
        };
        let Some(entry) = body
            .stages
            .get(stage)
            .and_then(|s| s.hd.as_ref())
            .and_then(|h| h.parts.get(CLOSE_UP))
            .cloned()
        else {
            return false;
        };
        let Some(part) = body.parts.get(CLOSE_UP).cloned() else {
            return false;
        };
        if !within(buf, &delta_blocks(&entry, part.positions.len() / 3)) {
            return false;
        }
        let stage_part = stage_part(self.stage_scale, &part, buf, &entry);
        match self.bodies.get_mut(&format!("{base}.{stage}")) {
            Some(b) => {
                Rc::make_mut(b).parts.insert(CLOSE_UP.into(), stage_part);
                true
            }
            None => false,
        }
    }

    /// The bone's index, panicking on a bone the set doesn't have (the clips name only the rig's).
    pub fn bone_index(&self, name: &str) -> usize {
        self.bone[name]
    }
}

#[cfg(test)]
pub mod testing {
    use super::*;

    /// A file under `web/public`, as bytes.
    pub fn public_bytes(path: &str) -> Vec<u8> {
        let file = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../web/public")
            .join(path);
        std::fs::read(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()))
    }

    /// The shipped character set (its clips made in code).
    pub fn set() -> CharacterSet {
        let rig = client_base::testing::public_file("assets/characters/rig.json");
        let (meshes, _) = CharacterSet::files(&rig).unwrap();
        let bufs: Vec<Vec<u8>> = meshes
            .iter()
            .map(|m| public_bytes(&format!("assets/characters/{m}")))
            .collect();
        CharacterSet::parse(
            "http://localhost/assets/characters/rig.json",
            &rig,
            &bufs,
            None,
        )
        .unwrap()
    }
}

#[cfg(test)]
pub mod golden {
    use super::testing::{public_bytes, set};
    use super::*;

    /// The shipped set with the male child's stage loaded (`misc.json` was recorded with it).
    pub fn set_with_child() -> CharacterSet {
        let mut s = set();
        let mesh = s.bodies.get("male").unwrap().stages["child"].mesh.clone();
        let buf = public_bytes(&format!("assets/characters/{mesh}"));
        s.add_stage("male", "child", &buf).expect("child stage");
        s
    }

    /// `tests/golden/misc.json`.
    pub fn misc() -> serde_json::Value {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/misc.json");
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    }

    /// Bytes as the recorded fixtures keep them (base64 with padding), for blessing them.
    pub fn to_base64(bytes: &[u8]) -> String {
        const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for c in bytes.chunks(3) {
            let n = c
                .iter()
                .enumerate()
                .fold(0u32, |n, (i, &b)| n | (b as u32) << (16 - 8 * i));
            for k in 0..4 {
                out.push(if k <= c.len() {
                    ABC[(n >> (18 - 6 * k)) as usize & 63] as char
                } else {
                    '='
                });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{public_bytes, set};
    use super::*;
    use std::rc::Rc;

    /// The close-up body's loading (the half that needs no `Characters`; the rest is `residents::tests::close_up`): its
    /// morphs come after the set's own, in a larger copy (the set's own untouched and shared with `closeUpMorphs`
    /// until then); the vertices a morph moves point past the set's own texels; a life stage's close-up body shares
    /// the base's morph slots and has its own shape; a family or stage the set doesn't have gives none.
    #[test]
    fn the_close_up_body_comes_after_the_sets_own_morphs() {
        let mut set = set();
        let own = set.morphs.clone().unwrap();
        assert!(Rc::ptr_eq(&own, set.close_up_morphs.as_ref().unwrap()));
        let used = set.morph_layout.unwrap().texels;
        let before = own.data.clone();
        assert!(!set.add_close_up("nobody", &[]));
        // The family's file, then the stage's: a child's stage and its deltas.
        let child_mesh = set.bodies.get("male").unwrap().stages["child"].mesh.clone();
        set.add_stage(
            "male",
            "child",
            &public_bytes(&format!("assets/characters/{child_mesh}")),
        )
        .unwrap();
        assert!(set.add_close_up("male", &public_bytes("assets/characters/male.hd.bin")));
        let hd = set.bodies.get("male").unwrap().stages["child"]
            .hd
            .as_ref()
            .unwrap()
            .mesh
            .clone();
        assert!(set.add_close_up_stage(
            "male",
            "child",
            &public_bytes(&format!("assets/characters/{hd}"))
        ));
        // The set's own is as it was; the union is a larger copy, the same in every texel the set's own uses.
        assert!(Rc::ptr_eq(set.morphs.as_ref().unwrap(), &own));
        assert_eq!(own.data, before);
        let union = set.close_up_morphs.clone().unwrap();
        assert!(!Rc::ptr_eq(&union, &own));
        assert!(union.height > own.height);
        assert_eq!(union.data[..used * 4], own.data[..used * 4]);
        assert!(set.morph_layout.unwrap().texels > used);
        // The close-up body's vertices that morphs move point past the set's own texels.
        let part = set
            .bodies
            .get("male.child")
            .unwrap()
            .parts
            .get(CLOSE_UP)
            .unwrap();
        let slots = part.morph.as_ref().unwrap();
        let mut moved = 0;
        for v in 0..slots.len() / 4 {
            if slots[v * 4] < 0.0 {
                continue;
            }
            moved += 1;
            assert_eq!(slots[v * 4] as usize, used);
        }
        assert!(moved > 1000);
        // A life stage's shares the base's morph slots and has its own shape.
        let base = set.bodies.get("male").unwrap().parts.get(CLOSE_UP).unwrap();
        assert_eq!(part.morph, base.morph);
        assert_ne!(part.positions, base.positions);
        assert_eq!(part.positions.len(), base.positions.len());
        // The other family has none until it is asked for; a file that doesn't come leaves the body drawn.
        assert!(
            set.bodies
                .get("female")
                .unwrap()
                .parts
                .get(CLOSE_UP)
                .is_none()
        );
        assert!(!set.add_close_up_stage("female", "child", &[]));
    }

    /// A server's page answering for a missing binary (a 200 with `index.html`) is refused with an error,
    /// not read past its end: the set, a life stage and the close-up bodies.
    #[test]
    fn a_page_in_place_of_a_binary_is_refused() {
        let page = b"<!doctype html><html><head><title>Idyll Lives</title></head></html>".to_vec();
        let rig = client_base::testing::public_file("assets/characters/rig.json");
        let (meshes, _) = CharacterSet::files(&rig).unwrap();
        let bufs = vec![page.clone(); meshes.len()];
        let err = CharacterSet::parse("http://localhost/rig.json", &rig, &bufs, None).err();
        assert!(err.is_some_and(|e| e.contains("is not")));
        let mut set = set();
        assert!(set.add_stage("male", "child", &page).is_none());
        assert!(!set.add_close_up("male", &page));
        assert!(
            set.bodies
                .get("male")
                .unwrap()
                .parts
                .get(CLOSE_UP)
                .is_none()
        );
    }

    /// Every body of
    /// the shipped rig reads, with the morph texture laid out in the rig's order.
    #[test]
    fn the_shipped_set_loads() {
        let set = set();
        assert_eq!(
            set.bodies.keys().cloned().collect::<Vec<_>>(),
            vec!["male".to_string(), "female".to_string()]
        );
        assert_eq!(set.bones.len(), 33);
        assert_eq!(set.clips.len(), 208);
        let morphs = set.morphs.as_ref().unwrap();
        assert_eq!(morphs.width, MORPH_WIDTH);
        assert_eq!(morphs.expressions + 16, morphs.channels.len());
        assert!(set.bodies.get("male").unwrap().parts.get("body").is_some());
    }
}
