//! Manifest entry shapes and paint slots: a port of web/src/assets/types.ts, web/src/assets/paint.ts (W0-016).

use crate::js::Record;
use serde::{Deserialize, Serialize};

/// `[x, y, z]`.
pub type Vec3 = [f64; 3];

/// A part of a model the player may colour: a material of the file, and its name in the game.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaintSlot {
    pub material: String,
    pub label: String,
}

/// One item of `ModelEntry::paint`: a bare material name (its own label) or a full slot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PaintItem {
    Name(String),
    Slot(PaintSlot),
}

/// The shape of a primitive part.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PartShape {
    Box,
    Cylinder,
    Cone,
    Sphere,
    Capsule,
    /// A lumpy sphere for foliage and rocks.
    Blob,
}

/// Parts tinted per instance from a Sim's appearance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PartTint {
    Body,
    Skin,
    Hair,
}

/// The limb that moves a character part.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PartBone {
    #[serde(rename = "head")]
    Head,
    #[serde(rename = "armL")]
    ArmL,
    #[serde(rename = "armR")]
    ArmR,
    #[serde(rename = "legL")]
    LegL,
    #[serde(rename = "legR")]
    LegR,
    #[serde(rename = "shinL")]
    ShinL,
    #[serde(rename = "shinR")]
    ShinR,
}

/// Which face of a mirror part reflects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MirrorFace {
    Front,
    Back,
}

/// A primitive part drawn in code: a character's limbs, or the few parts a file can't carry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrimitivePart {
    pub shape: PartShape,
    pub size: Vec3,
    /// Centre of the part. Local space: footprint centred on origin, y up, front is +z.
    pub at: Vec3,
    pub color: String,
    /// Parts tinted per instance from a Sim's appearance (outfit, skin, hair).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<PartTint>,
    /// Surface finish: key of a `material` entry (e.g. `material.finish.fabric`). The part colour
    /// tints that material's texture. Defaults to a plain matte finish.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    /// Edge rounding radius in metres for boxes (default: a small bevel; 0 = sharp).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f64>,
    /// Cylinders/cones: top diameter as a fraction of the bottom (1 = straight).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taper: Option<f64>,
    /// Blobs: surface noise amplitude as a fraction of the size (default 0.18).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noise: Option<f64>,
    /// Rotation in degrees around x, y, z (applied before `at`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotate: Option<Vec3>,
    /// Tessellation override for round shapes (cylinder/cone sides, sphere segments, blob subdivisions: 1 = 20 triangles, 2 = 80, 3 = 180).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub segments: Option<f64>,
    /// Character parts only: the limb that moves this part (walk cycle, sitting, gestures).
    /// Pivots are fixed (hips at 0.9 m, knees at 0.48 m, shoulders at 1.36 m, neck at 1.46 m;
    /// x = ±0.09 for legs, ±0.21 for arms); shins follow their thigh. Parts without a bone move
    /// with the body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bone: Option<PartBone>,
    /// Mirror glass (a thin box, or a disc: a flat cylinder): the face towards the model's front
    /// (+z) or back reflects the room live.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mirror: Option<MirrorFace>,
}

/// A model entry (`type: 'model'`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelEntry {
    /// glTF/GLB file. A key without one, or a file that fails to load, draws a plain box (things placed,
    /// held, carried or pictured; `BuildOptions.standIn`) or nothing (the landscape, foliage, the
    /// selection marker). A file that fails is tried again in the background and drawn once it comes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Its far version (`<id>.far.glb`, about a quarter of the triangles, no moving parts), drawn
    /// where it is only seen from afar: the town overview, the far woods (`BuildOptions.far`, `lod` 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub far: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    /// Degrees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation_y: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<Vec3>,
    /// Natural variation for placed objects (plants): each one gets its own turn and a size up to
    /// ±`vary` (0.1 = 10%) larger or smaller, fixed by where it stands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vary: Option<f64>,
    /// The parts the player may colour: the file's materials by name, each with what the player
    /// calls it (the double vanity's `body` is its Cabinet, `stone` its Worktop). The first is the
    /// main part, the one the quick colour row paints. A bare name is its own label. Absent: it
    /// comes as made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paint: Option<Vec<PaintItem>>,
}

/// `projection` of a material.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Projection {
    Uv,
    /// Texture by world position (metres) instead of the mesh UVs, for flat ground meshes.
    Xz,
}

/// A material entry (`type: 'material'`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialEntry {
    pub color: String,
    /// Used for the sides of slab-like meshes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture: Option<String>,
    /// Texture repeats per metre.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uv_scale: Option<f64>,
    /// Tangent-space normal map (OpenGL convention), resolved relative to `texture`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal: Option<String>,
    /// Packed ambient occlusion (R), roughness (G), metalness (B), resolved relative to `texture`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arm: Option<String>,
    /// 0 (mirror) to 1 (matte); multiplies the `arm` roughness when present. Default 0.8.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roughness: Option<f64>,
    /// 0 (dielectric) to 1 (metal). Default 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metallic: Option<f64>,
    /// Normal map strength (default 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal_strength: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projection: Option<Projection>,
    /// Opacity below 1 makes the surface see-through (glass). Default 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alpha: Option<f64>,
    /// A clear coat over the surface (glTF `KHR_materials_clearcoat`): 0 or 1, and the coat's own
    /// roughness (default 0, a mirror). Lacquered wood. A layer: drawn where the graphics preset has
    /// the finishes' layers (`QualitySettings.finishLayers`), left out on Low.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clearcoat: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clearcoat_roughness: Option<f64>,
    /// Cloth's sheen (glTF `KHR_materials_sheen`): its colour (sRGB, as `color`) and its roughness
    /// (1 a wide haze, 0.3 a rim at the silhouette), both or neither. A layer, as the clear coat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheen_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheen_roughness: Option<f64>,
    /// The texture's alpha cuts the surface out where it is under this (a tree's leaf cards): an alpha
    /// test, never blended, softened by alpha to coverage where the picture is multisampled; drawn from
    /// both sides and lit by the mesh's normals on either (a card's are its crown's). The texture is an
    /// atlas on the mesh's own UVs (`uvScale` 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cutout: Option<f64>,
}

/// How an icon is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IconMode {
    /// Recolours a monochrome icon with CSS (the default).
    Mask,
    /// Shows it as-is.
    Image,
}

/// An icon entry (`type: 'icon'`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IconEntry {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<IconMode>,
}

/// An image entry (`type: 'image'`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImageEntry {
    pub url: String,
}

/// A sprite entry (`type: 'sprite'`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpriteEntry {
    pub url: String,
    pub frame_width: f64,
    pub frame_height: f64,
    pub frames: f64,
    pub fps: f64,
}

/// Colour choices offered in character creation (`palette.skin`, `palette.hair`, `palette.outfit`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaletteEntry {
    pub colors: Vec<String>,
}

/// Rigged characters (`model.sim`, `model.hair.*`): `url` is a character set (`rig.json`: skeleton,
/// bodies, hairstyles and animation clips, see `render/shared/characters`). `part` picks a mesh
/// part of each body (e.g. `hair.long`); without it the entry is the set itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CharacterEntry {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
}

/// Any manifest entry, told apart by its `type`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum AssetEntry {
    Model(ModelEntry),
    Material(MaterialEntry),
    Icon(IconEntry),
    Image(ImageEntry),
    Sprite(SpriteEntry),
    Palette(PaletteEntry),
    Character(CharacterEntry),
}

/// `AssetEntry['type']`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetType {
    Model,
    Material,
    Icon,
    Image,
    Sprite,
    Palette,
    Character,
}

impl AssetEntry {
    /// The entry's `type`.
    pub fn asset_type(&self) -> AssetType {
        match self {
            AssetEntry::Model(_) => AssetType::Model,
            AssetEntry::Material(_) => AssetType::Material,
            AssetEntry::Icon(_) => AssetType::Icon,
            AssetEntry::Image(_) => AssetType::Image,
            AssetEntry::Sprite(_) => AssetType::Sprite,
            AssetEntry::Palette(_) => AssetType::Palette,
            AssetEntry::Character(_) => AssetType::Character,
        }
    }
}

/// An asset manifest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub version: f64,
    /// Further manifests (relative URLs) whose entries override this one's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub packs: Option<Vec<String>>,
    pub entries: Record<AssetEntry>,
}

/// The parts of a model the player may colour (its `paint`), in order: the main part first.
pub fn paint_slots(entry: Option<&ModelEntry>) -> Vec<PaintSlot> {
    entry
        .and_then(|e| e.paint.as_ref())
        .map(|paint| {
            paint
                .iter()
                .map(|p| match p {
                    PaintItem::Name(name) => {
                        let mut chars = name.chars();
                        let label = match chars.next() {
                            Some(c) => c.to_uppercase().chain(chars).collect(),
                            None => String::new(),
                        };
                        PaintSlot {
                            material: name.clone(),
                            label,
                        }
                    }
                    PaintItem::Slot(slot) => slot.clone(),
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    // not ported: no test file covers paint.ts or types.ts.

    #[test]
    fn paint_slots_names_and_slots() {
        let entry: ModelEntry =
            serde_json::from_str(r#"{"paint":["body",{"material":"stone","label":"Worktop"}]}"#)
                .unwrap();
        let slots = paint_slots(Some(&entry));
        assert_eq!(
            slots[0],
            PaintSlot {
                material: "body".into(),
                label: "Body".into()
            }
        );
        assert_eq!(slots[1].label, "Worktop");
        assert!(paint_slots(None).is_empty());
        assert!(paint_slots(Some(&ModelEntry::default())).is_empty());
    }

    #[test]
    fn entries_tell_apart_by_type() {
        let m: Manifest = serde_json::from_str(
            r#"{"version":1,"entries":{"b":{"type":"icon","url":"x.svg","mode":"image"},"a":{"type":"model","url":"a.glb","rotationY":90}}}"#,
        )
        .unwrap();
        let types: Vec<_> = m
            .entries
            .entries()
            .map(|(k, v)| (k.to_string(), v.asset_type()))
            .collect();
        assert_eq!(
            types,
            vec![
                ("b".to_string(), AssetType::Icon),
                ("a".to_string(), AssetType::Model)
            ]
        );
    }
}
