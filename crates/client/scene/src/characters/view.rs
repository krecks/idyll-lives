//! What the residents' engine-neutral code (`residents`: clips, walking, sitting, faces, props, quilts, the pose
//! texture's data) asks of the renderer that draws them: one `ResidentView` per renderer or preview, created before the
//! `Characters` it serves: a port of characters/view.ts (S-03; the renderer implements it, R-06).
//!
//! The residents' code owns every number that is drawn: the pose texture's data (one row per resident, `char_layout`),
//! each part mesh's rows, the props' and quilts' instance data and the selection ring's matrix. The renderer owns the
//! meshes, materials and textures, and is told when those numbers change. Matrices are 16 floats, translation at 12,
//! 13, 14, in game space. Nothing here is called per frame with new arrays: every array is given once and rewritten in
//! place.
//!
//! Calls come in the order a renderer builds its scene in (texture, quilts, ring at `init`; parts as residents first
//! wear them), so a renderer that draws in creation order draws them as the game did up to 0.3.2.
//!
//! Not here: `props: TemplateCache<..>` of the TS (the prop templates' set-aside and disposal hooks, S-12's cache), and
//! `onDispose` (the renderer's own lifetime).

use super::blanket::QuiltGeometry;
use super::data::{BodyData, CharacterSet, MorphSet};

/// A thing residents carry or hold (content `items`, a station's tool, an object's held part), as the renderer built it.
pub trait ResidentProp {
    /// One matrix per resident row (`MAX_CHARACTERS` of them), drawn as instances; a row all zeros draws nothing.
    fn matrices(&mut self) -> &mut [f32];
    /// Its top: the highest point of a part (its own frame, as built: a mop's handle, a guitar's head); [0, 0, 0] for a whole model.
    fn top(&self) -> [f64; 3];
    /// The files it was built without (a small block then).
    fn failed(&self) -> &[String];
    /// A named node drawn as it stands in its model (`<model key>#node:<name>`): where it is at rest (model space), to turn it about.
    fn pivot(&self) -> Option<&[f32]>;
}

/// How a part's rows changed (`ResidentView::part_rows`): the array last given rewritten in place (`Rows`: the parts
/// drawn by distance and detail, per frame), or rows that stay till they change again (`New`: the parts drawn whatever
/// the distance, and the shadow-only copies, when who is drawn changes or someone's clothes do).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowChange {
    Rows,
    New,
}

/// The renderer's side of the residents. `Mesh`: a part mesh (one per body and part, drawn instanced, one instance per
/// resident row wearing it); `Quilt`: a quilt mesh (one per body); `Prop`: a prop as built.
#[allow(async_fn_in_trait)]
pub trait ResidentView {
    type Mesh;
    type Quilt;
    type Prop: ResidentProp;

    /// Once, as the set has loaded: the pose texture, `width` x `rows` RGBA32F texels from `data` (nearest, no mips,
    /// rewritten in place and uploaded by `upload_poses` / `upload_pose_rows`); then, for a set with face morphs, the
    /// morph texture (half floats, as `morphs.data`).
    fn init(&mut self, set: &CharacterSet, data: &mut [f32], width: usize, rows: usize);
    /// The morph texture again, from `morphs`: a set's `close_up_morphs` once a close-up body has loaded (larger, and
    /// the same in every texel `set.morphs` uses, so what is drawn stays as it is).
    fn set_morphs(&mut self, morphs: &MorphSet);
    /// Uploads the whole pose texture (`build`).
    fn upload_poses(&mut self);
    /// Uploads rows `from` .. `from + count - 1` of the pose texture (per frame: each band of rows that changed, a few at most).
    fn upload_pose_rows(&mut self, from: usize, count: usize);

    /// The mesh of `body`'s part `part` (`BodyData.parts`; its vertex fields, morph slots and tone, skinned on the GPU
    /// from the pose texture by the row of each instance), enabled, its rows given by `set_part_rows` before the next
    /// frame. `shadow`: its shadow-only copy, drawn into the sun's shadow map only (never by a camera), receiving no shadows.
    fn create_part(&mut self, body: &BodyData, part: &str, shadow: bool) -> Self::Mesh;
    /// Enables or disables a part mesh (a disabled one draws nothing and casts nothing).
    fn part_enabled(&mut self, mesh: &mut Self::Mesh, on: bool);
    /// The rows `mesh` draws from now on, all of them: `rows`, 4 numbers per instance (its resident's row twice, then
    /// two zeros; the renderer reads the first). `per_frame`: `part_rows(mesh, n, Rows)` rewrites the array and its
    /// count per frame; otherwise it stays as it is (until `set_part_rows` or `part_rows(.., New)`).
    fn set_part_rows(&mut self, mesh: &mut Self::Mesh, rows: &[f32], per_frame: bool);
    /// `mesh` draws the first `count` instances of its rows (none: not drawn at all), changed as `change` says; `rows`
    /// is the array it draws from now.
    fn part_rows(&mut self, mesh: &mut Self::Mesh, rows: &[f32], count: usize, change: RowChange);

    /// Once, before the first quilt: the quilts' material, the cover stretched past the toes from local z `toe_z` to `foot_z`.
    fn quilt_material(&mut self, toe_z: f64, foot_z: f64);
    /// A body's quilt mesh (`geometry`, drawn instanced from `matrices`, 16 floats each, `ext`, 2 each: how far past the
    /// toes the quilt reaches and where it is folded down, and `tint`, 3 each: its linear colour over the cover's grey),
    /// disabled and drawing nothing.
    fn create_quilt(
        &mut self,
        name: &str,
        geometry: &QuiltGeometry,
        matrices: &[f32],
        ext: &[f32],
        tint: &[f32],
    ) -> Self::Quilt;
    /// The quilt draws its first `count` instances (none: not drawn at all); `upload`: their data was rewritten (per
    /// frame), else only the count changed (`build`).
    fn quilt_rows(&mut self, quilt: &mut Self::Quilt, count: usize, upload: bool);
    /// Enables or disables a quilt mesh.
    fn quilt_enabled(&mut self, quilt: &mut Self::Quilt, on: bool);

    /// Once, at `init`: the selection ring, a 1 m glowing ring on the floor drawn with one instance from `matrix` (all zeros: hidden).
    fn create_ring(&mut self, matrix: &[f32]);
    /// `matrix` was rewritten (per frame).
    fn ring_moved(&mut self);

    /// Builds prop `key`: a model (`<model key>`, an item's or a tool's: the whole model, its top [0, 0, 0]), or a
    /// moving part of an object's model on its own (`<model key>#<part>`, then `@<colorsKey>` for the colours the
    /// player gave it), in the part's own frame (its node's origin and axes at rest), with its top; None if the model
    /// has no such part. `<model key>#node:<name>[@<colorsKey>]`: a named node no clip moves (a bike's wheel), as it
    /// stands in the model, with its `pivot`. Without the model's file, a small block (`failed`). Its `matrices`
    /// (`MAX_CHARACTERS` x 16, all zeros) are its instances' from then on, nothing drawn until `show_prop`.
    async fn build_prop(&mut self, key: &str) -> Option<Self::Prop>;
    /// Per frame, for every built prop: draws it for those of its first `count` rows that hold it (a matrix set), or, 0, none.
    fn show_prop(&mut self, prop: &mut Self::Prop, count: usize);
    /// Calls `listener` with each model file that comes after failing; returns how to stop (an id for `stop_model_file`).
    fn on_model_file(&mut self, listener: Box<dyn FnMut(&str)>) -> usize;
    /// Stops the listener `on_model_file` gave.
    fn stop_model_file(&mut self, id: usize);
    /// The colour (sRGB hex) material `name` of the model `entry` has in its file (`fileColour`; None: none).
    async fn file_colour(&mut self, entry: Option<&str>, name: &str) -> Option<String>;

    /// The camera the residents are drawn by now, into `out`: its position (x, y, z, game space), the render height
    /// (px) and its vertical field of view (rad; NaN for an orthographic camera). False without one. For the faces'
    /// detail by their size on screen and for the eyes that glance at the camera.
    fn camera(&mut self, out: &mut [f32]) -> bool;
}
