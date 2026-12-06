//! Renderer data types: a port of web/src/render/types.ts:21-483,928 (W0-019).

use crate::js::Record;
use crate::protocol_build::PartColors;
use crate::resolution::Resolution;

/// How much higher each storey stands (the house's wall height, `walls.ts` `WALL_HEIGHT`).
pub const STOREY_HEIGHT: f64 = 2.8;

/// The uses, in their codes' order (homes is 1).
pub const USE_KINDS: [&str; 5] = ["homes", "rows", "shops", "green", "public"];

/// What a cell is for: houses (`homes`), terraces and flats (`rows`), shops and work (`shops`), parks and
/// green (`green`), or public places such as the hall, the church and the school (`public`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UseKind {
    Homes,
    Rows,
    Shops,
    Green,
    Public,
}

/// `up`: full walls and roofs. `cutaway`: walls between the camera and the rooms behind them
/// drop to stubs (done in the vertex shader, follows the camera). `down`: all walls are stubs.
/// Roofs are only drawn with walls up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WallMode {
    Up,
    Cutaway,
    Down,
}

/// Tile rectangle of the lot being shown.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewRect {
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
}

/// How busy the garden birds are at an hour (0..1, by day; they roost at night): most at dawn and in
/// the early evening, least round midday. What they do (render/shared/birds.ts) and how much they
/// sing (audio/world.ts) both follow it, so what's seen and heard peak together.
pub fn bird_activity(hour: f64) -> f64 {
    let dawn = libm::exp(-libm::pow((hour - 6.5) / 1.6, 2.0));
    let evening = libm::exp(-libm::pow((hour - 18.0) / 1.4, 2.0));
    let midday = libm::exp(-libm::pow((hour - 13.0) / 1.8, 2.0));
    (0.5 + 0.5 * dawn.max(0.85 * evening) - 0.2 * midday).min(1.0)
}

/// A garden bird as the renderer draws it (`Renderer.birds`).
#[derive(Clone, Debug, PartialEq)]
pub struct SeenBird {
    pub id: f64,
    /// Its song (`audio/kinds.ts` `SPECIES` name).
    pub song: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    /// Perched and awake, not busy: it may sing.
    pub perched: bool,
    /// Metres from the camera.
    pub distance: f64,
}

/// A door or a gate that opened or fell shut (`Renderer.doorSounds`): the doorway's middle in tiles (`row` in lot rows, the storey in it).
#[derive(Clone, Debug, PartialEq)]
pub struct DoorSound {
    pub x: f64,
    pub row: f64,
    pub shut: bool,
    pub gate: bool,
}

/// A resident's stride as the renderer draws it (`Renderer.simStride`).
#[derive(Clone, Debug, PartialEq)]
pub struct SimStride {
    /// How far through its cycle it is, 0..1: the left heel strikes at 0, the right at 0.5.
    pub phase: f64,
    /// How fast it goes: cycles a second (while the game runs; paused, it stands still mid-stride).
    pub rate: f64,
    /// 0 walking, 1 jogging, 2 running (render/shared/characters/actions.ts `GEARS`).
    pub gear: f64,
    /// No shoes on (asleep, off to the bath, in swimwear).
    pub bare: bool,
}

/// An orbit camera pose: angles in radians, distance and target in metres.
#[derive(Clone, Debug, PartialEq)]
pub struct CameraPose {
    pub alpha: f64,
    pub beta: f64,
    pub radius: f64,
    pub target: [f64; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct RenderStats {
    pub backend: String,
    /// The graphics preset it draws with (`render/quality.ts`).
    pub preset: String,
    pub fps: f64,
    pub frame_ms: f64,
    /// Main-thread time spent on a frame (game update and draw submission), smoothed, ms.
    pub cpu_ms: f64,
    pub draw_calls: f64,
    /// Whether the frame shown is one held still (`QualitySettings.holdStillFrames`), not drawn anew.
    pub hold_still_frames: bool,
    /// Pixels drawn per frame (the render resolution), and its share of the screen's along each side (the resolution scale).
    pub render_width: f64,
    pub render_height: f64,
    pub render_scale: f64,
    /// The display's refresh rate as measured (Hz), and every how many refreshes a frame is drawn (the frame rate cap; `shared/pacing.ts`).
    pub refresh_hz: f64,
    pub refresh_divisor: f64,
    /// GPU time per frame (ms) while it is measured (`measureGpu`); None: not measured, or the browser can't.
    pub gpu_ms: Option<f64>,
    /// Main-thread time posing the residents per frame, smoothed (ms).
    pub residents_ms: f64,
    /// GPU memory the device holds; None when it can't say (before the app exists).
    pub vram: Option<RenderVram>,
}

/// One kind of buffer in `MemoryCensus.storage`.
#[derive(Clone, Debug, PartialEq)]
pub struct StorageCensus {
    pub count: f64,
    pub bytes: f64,
    pub released: f64,
    pub gpu_bytes: f64,
}

/// The model files read and kept in `MemoryCensus.modelFiles`.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelFilesCensus {
    pub files: f64,
    pub piece_bytes: f64,
    pub clip_bytes: f64,
}

/// One owner in `MemoryCensus.owners`.
#[derive(Clone, Debug, PartialEq)]
pub struct OwnerCensus {
    pub meshes: f64,
    pub gpu_bytes: f64,
    pub cpu_bytes: f64,
}

/// Where the renderer's bytes are (`Renderer.memoryCensus`, the gameplay benchmark's): what PlayCanvas
/// keeps on the CPU of what is on the GPU, the model files' decoded pieces, and the scene's geometry by
/// owner. Bytes throughout.
#[derive(Clone, Debug, PartialEq)]
pub struct MemoryCensus {
    /// Every buffer the device holds, by kind: its CPU copy (`storage`), its GPU size, how many let their copy go.
    pub storage: Record<StorageCensus>,
    /// Textures' levels kept on the CPU as typed arrays, and how many textures keep any.
    pub texture_levels: f64,
    pub textures_with_levels: f64,
    /// The model files read and kept (`ModelFiles`): their pieces' vertices, and how many files.
    pub model_files: ModelFilesCensus,
    /// The scene's vertex and index buffers by who draws them (entity names three levels under the root), and those nothing draws.
    pub owners: Record<OwnerCensus>,
}

/// GPU memory the renderer holds, bytes (PlayCanvas's own counters, `app.stats.vram`).
#[derive(Clone, Debug, PartialEq)]
pub struct RenderVram {
    /// Textures: the assets' and the render targets' (shadow maps, the mirror, post).
    pub tex: f64,
    /// Vertex and index buffers.
    pub geom: f64,
    /// Everything the device holds: textures, geometry, uniform and storage buffers.
    pub total: f64,
}

/// The sun's map drawn so far (`FrameCounts.sunShadows`), counters in place.
#[derive(Clone, Debug, PartialEq)]
pub struct SunShadowCounts {
    pub whole: f64,
    pub moving: f64,
    pub why: Record<f64>,
}

/// What one frame drew. Reused; read it in `FrameProbe.after`.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameCounts {
    /// In all passes.
    pub draw_calls: f64,
    pub triangles: f64,
    /// In the sun's shadow map.
    pub shadow_draw_calls: f64,
    pub shadow_triangles: f64,
    /// In the mirrors' reflections.
    pub mirror_draw_calls: f64,
    pub mirror_triangles: f64,
    /// Lighting updates so far (`applyLighting`).
    pub lighting_updates: f64,
    /// Whole frames the GPU timer has measured so far, and the newest (ms; 0 if the browser can't time whole frames).
    pub gpu_frames: f64,
    pub gpu_ms: f64,
    /// Posing the residents (`RenderStats.residentsMs`).
    pub residents_ms: f64,
    /// The sun's map drawn so far (`SunShadows.draws`, read in place): with the still casters' picture drawn again
    /// (`whole`), over it with only what moves (`moving`), and why the picture was drawn again, by the check that failed.
    pub sun_shadows: SunShadowCounts,
}

/// A render pass of a frame (benchmark reports: pixels x samples x bytes is the memory traffic it causes).
#[derive(Clone, Debug, PartialEq)]
pub struct RenderPassInfo {
    pub name: String,
    pub width: f64,
    pub height: f64,
    pub samples: f64,
    /// Bytes per sample of its colour target and of its depth (0: none).
    pub color_bytes: f64,
    pub depth_bytes: f64,
}

/// A point on the ground plane, world metres.
#[derive(Clone, Debug, PartialEq)]
pub struct GroundPoint {
    pub x: f64,
    pub z: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PickResult {
    /// Ground-plane hit (y = 0) in world metres.
    pub ground: Option<GroundPoint>,
    /// Object id under the cursor, if any.
    pub object_id: Option<f64>,
    /// Food or a dish (item id) under the cursor, if any (picked before what it stands on).
    pub item_id: Option<Option<f64>>,
}

/// How lit surfaces are drawn (`pc/shaders/softLook.ts`): `soft`, the game's painterly shading, or
/// `classic`, the PBR shading it replaced. The default is the setting's (classic since 0.8.0).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shading {
    Soft,
    #[default]
    Classic,
}

/// Settings that can change while a game is running.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveRenderOptions {
    /// Lines of pixels drawn: 720, 1080, 1440 or 2160, at most the screen's own (`shared/resolution.ts`).
    pub resolution: Resolution,
    pub camera_sensitivity: f64,
    /// Frames per second at most; 0: as many as the display shows.
    pub fps_cap: f64,
    /// Reduce motion (the setting or the system's): decorative movement in the scene stands still.
    pub reduced_motion: Option<bool>,
    /// How lit surfaces are drawn (`pc/shaders/softLook.ts`): `soft`, the game's painterly shading, or
    /// `classic`, the PBR shading it replaced. None: leave the scene's shading as it is.
    pub shading: Option<Shading>,
}

/// Build mode's Garage tool preview: a garage's walls' centre lines (ground rows) and the way its door
/// faces (`rot`, as a thing's: 0 towards +z, 1 +x, 2 -z, 3 -x); `valid` tints it; `sell`: the garage
/// standing there, to be taken down.
#[derive(Clone, Debug, PartialEq)]
pub struct GaragePreview {
    pub x0: f64,
    pub z0: f64,
    pub x1: f64,
    pub z1: f64,
    pub rot: f64,
    pub valid: bool,
    pub sell: Option<bool>,
}

/// A porch or a porch piece in preview (`setPorchPreview`): its boxes (`[x0, y0, z0, x1, y1, z1]`, ground rows), green where it fits, red where it doesn't or goes.
#[derive(Clone, Debug, PartialEq)]
pub struct PorchPreview {
    pub boxes: Vec<[f64; 6]>,
    pub valid: bool,
}

/// What a build effect is (`BuildEffect.kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildEffectKind {
    Place,
    Upgrade,
    Sell,
    Build,
    Remove,
}

/// Buy-mode feedback played in the world (see `render/shared/buildFx.ts`).
#[derive(Clone, Debug, PartialEq)]
pub struct BuildEffect {
    pub kind: BuildEffectKind,
    /// Tile rectangle it covers.
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
    /// A placed object to spring into place (new or moved furniture).
    pub object_id: Option<f64>,
    /// Height of the floor it's on (upper storeys); 0 when absent.
    pub y: Option<f64>,
}

/// An object the player resized (see `render/shared/modelParts.ts` `resizeMaps`): its kind's footprint (tiles) and its own size (m), across and deep before turning, and centimetres taller.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectResize {
    pub from: [f64; 2],
    pub size: [f64; 2],
    pub tall: f64,
    /// Hangs from the ceiling: grows downwards.
    pub ceiling: Option<bool>,
}

/// Key of a resize for caching models; empty when not resized.
pub fn resize_key(r: Option<&ObjectResize>) -> String {
    use crate::js::number_to_string as n;
    match r {
        Some(r)
            if r.size[0] != r.from[0]
                || r.size[1] != r.from[1]
                || (r.tall != 0.0 && !r.tall.is_nan()) =>
        {
            format!("|{}x{}|{}", n(r.size[0]), n(r.size[1]), n(r.tall))
        }
        _ => String::new(),
    }
}

/// A resize arrow: where it is (lot tiles `x`, `z` in the lot's rows, `y` metres above that
/// storey's floor), which way it points (`dir`, unit: along x or z, or up) and whether it stands
/// on a wall (in the wall's plane) rather than lying on the floor.
#[derive(Clone, Debug, PartialEq)]
pub struct ResizeHandle {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub dir: [f64; 3],
    pub wall: Option<bool>,
}

/// The tile a Sim uses a ghost from, marked with an arrow pointing `out` of it.
#[derive(Clone, Debug, PartialEq)]
pub struct GhostFront {
    pub x: f64,
    pub z: f64,
    pub out: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlacementGhost {
    /// Asset key of the model.
    pub model: String,
    /// Its kind (content object id): what shapes the box drawn if its model has no file or it fails.
    pub def: Option<String>,
    /// Its parts' colours; absent: as made.
    pub colors: Option<PartColors>,
    /// Min corner (tiles) of the rotated footprint `w`x`d`.
    pub x: f64,
    pub z: f64,
    /// Quarter turns 0..3, same convention as placed objects.
    pub rot: f64,
    /// Degrees past `rot` (objects that turn freely).
    pub turn: Option<f64>,
    /// Centimetres (x, z) its middle stands off the middle of the footprint (objects that turn freely).
    pub offset: Option<[f64; 2]>,
    /// Things on the `surface` layer: the height (m) of the top it's held over.
    pub lift: Option<f64>,
    pub w: f64,
    pub d: f64,
    /// Resized: its kind's footprint (tiles) and its own size (m) across and deep before turning, and centimetres taller.
    pub resize: Option<ObjectResize>,
    /// The tile a Sim uses it from, marked with an arrow pointing `out` of it (quarter turns as `rot`; must stay clear).
    pub front: Option<GhostFront>,
    pub valid: bool,
    /// It hangs on a wall: while it's held, the things on walls show even with their walls down (what's in its way shows).
    pub wall: Option<bool>,
}

/// The axis of an edge or a wall face preview: `h`, `v`, `dp` or `dn`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeAxis {
    H,
    V,
    Dp,
    Dn,
}

/// What an `EdgePreview` shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgePreviewKind {
    Wall,
    Door,
    Window,
    Open,
    Fence,
    Gate,
}

/// Wall-tool preview segment. An `h` edge at (x, z) runs from (x, z) to (x + 1, z) in world
/// metres; a `v` edge from (x, z) to (x, z + 1); diagonals cross tile (x, z): `dp` from (x, z)
/// to (x + 1, z + 1), `dn` from (x, z + 1) to (x + 1, z). `open` marks an existing wall for removal.
#[derive(Clone, Debug, PartialEq)]
pub struct EdgePreview {
    pub axis: EdgeAxis,
    pub x: f64,
    pub z: f64,
    pub kind: EdgePreviewKind,
    /// Walls: 1 previews a half wall.
    pub form: Option<f64>,
    /// Doors and windows: style index; fences and gates: fence style index.
    pub style: Option<f64>,
    /// New walls: covering of both faces.
    pub cover: Option<f64>,
    /// Doors and windows resized: sill and top, centimetres above the floor.
    pub sill: Option<f64>,
    pub head: Option<f64>,
}

/// A wall face the Paint tool would cover (`side` 0 looks towards -z / -x / half 0).
#[derive(Clone, Debug, PartialEq)]
pub struct PaintPreviewFace {
    pub axis: EdgeAxis,
    pub x: f64,
    pub z: f64,
    /// 0 or 1.
    pub side: u8,
    pub half: bool,
}

/// A part of the menus' town built (`showTown`): the ground, the woods and lawns, the town's own (its street and lots), the grass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TownBuildStep {
    Hills,
    Woods,
    Town,
    Grass,
}

/// The screen area a town shot frames its focus into (canvas CSS pixels).
#[derive(Clone, Debug, PartialEq)]
pub struct ShotFrame {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

/// A camera shot of the town overview (menus).
#[derive(Clone, Debug, PartialEq)]
pub struct TownShot {
    /// World rectangle (metres) to keep in view.
    pub focus: ViewRect,
    /// Screen area (canvas CSS pixels) to frame the focus into; default: the whole canvas.
    pub frame: Option<ShotFrame>,
    /// Orbit angle around the focus (as the game camera's alpha); omitted keeps the current one.
    pub alpha: Option<f64>,
    /// Tilt from straight down (radians).
    pub beta: Option<f64>,
    /// Above 1 frames tighter than a fit (the focus may overflow the frame).
    pub zoom: Option<f64>,
    /// Slow orbit, radians per second.
    pub drift: Option<f64>,
    /// Gentle back-and-forth around `alpha` (radians either way, about a minute per swing).
    pub sway: Option<f64>,
    /// Glide time in seconds; 0 cuts. Default 1.2.
    pub duration: Option<f64>,
    /// Time of day for the light (minute of the day), eased in over the glide; omitted keeps it.
    pub minute: Option<f64>,
}

/// A point to look at (metres).
#[derive(Clone, Debug, PartialEq)]
pub struct GameShotTarget {
    pub x: f64,
    pub z: f64,
}

/// A shot of the game world for the watching director (`Renderer.setGameShot`).
#[derive(Clone, Debug, PartialEq)]
pub struct GameShot {
    /// Point to look at (metres).
    pub target: Option<GameShotTarget>,
    /// Residents (snapshot indices) to keep in the middle while they move; falls back to `target`.
    pub follow: Option<Vec<f64>>,
    /// Orbit angle (as the camera's alpha); omitted keeps the current one.
    pub alpha: Option<f64>,
    /// Tilt from straight down (radians).
    pub beta: Option<f64>,
    /// Distance from the target (metres).
    pub radius: Option<f64>,
    /// Slow orbit, radians per second.
    pub drift: Option<f64>,
    /// Glide time in seconds; 0 cuts.
    pub duration: Option<f64>,
}

/// Which lots of the overview glow (plot ids).
#[derive(Clone, Debug, PartialEq)]
pub struct LotHighlight {
    pub hover: Option<f64>,
    pub selected: Option<f64>,
    /// Lots drawn as available (e.g. for sale).
    pub marked: Vec<f64>,
    /// Of those, the ones the household can't afford, drawn as a faint stone ring (none: every marked lot alike).
    pub dear: Option<Vec<f64>>,
    /// Faint outlines around every lot.
    pub outlines: bool,
}

/// A street's ghost's tone: new, where it may not go, a bridge stretch, a new street drawn as the road it will be
/// (`laid`), the road picked (`pick`, outlined only), the road a street being drawn will join (`join`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GhostRoadTone {
    New,
    Bad,
    Bridge,
    Laid,
    Pick,
    Join,
}

/// A street shown over the town (`TownGhosts.roads`).
#[derive(Clone, Debug, PartialEq)]
pub struct GhostRoad {
    pub points: Vec<[f64; 2]>,
    pub width: f64,
    pub tone: GhostRoadTone,
}

/// The tone of a ghost lot: `new`, `bad` or `gone`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GhostLotTone {
    New,
    Bad,
    Gone,
}

/// A lot shown over the town (`TownGhosts.lots`), world metres.
#[derive(Clone, Debug, PartialEq)]
pub struct GhostLot {
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
    pub tone: GhostLotTone,
}

/// The tone of a ghost box: `new` or `bad`; `Outline` its edge alone, a thin white line (step 2's "Move the town",
/// `TownStage`'s `.ghost path`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GhostBoxTone {
    New,
    Bad,
    Outline,
}

/// A village's box shown over the town (`TownGhosts.boxes`), world metres.
#[derive(Clone, Debug, PartialEq)]
pub struct GhostBox {
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
    pub tone: GhostBoxTone,
}

/// Step 2's edits shown over the town before the town is built again with them: streets being
/// drawn or just drawn (`roads`: their middle lines and widths; `bad` where they may not go, a
/// `bridge` stretch over water), lots (`new` placed, `bad` where one may not go, `gone` to be
/// removed, the building on it dimmed) and villages' boxes, all in world metres.
#[derive(Clone, Debug, PartialEq)]
pub struct TownGhosts {
    pub roads: Vec<GhostRoad>,
    pub lots: Vec<GhostLot>,
    pub boxes: Vec<GhostBox>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RoomOverlayTile {
    pub x: f64,
    pub z: f64,
    pub rgb: [f64; 3],
}

/// Why drawing broke: frame after frame failed, or the GPU was reset (its device or context lost).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderFailure {
    Frames,
    Device,
}

/// How a clip plays (`ObjectClipInfo.kind`): opened by a use, round while used, every so often, always, by growth
/// stage, by the clock, along a use, or round while a fire burns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectClipKind {
    Use,
    Loop,
    Repeat,
    Idle,
    Growth,
    Clock,
    Over,
    Burn,
}

/// A clip playing on a placed object's moving parts (`RendererDebugHooks.objectClips`).
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectClipInfo {
    /// How it plays: opened by a use, round while used, every so often, always, by growth stage, by the
    /// clock, along a use, or round while a fire burns.
    pub kind: ObjectClipKind,
    /// Seconds into it (0: at rest).
    pub time: f64,
    pub duration: f64,
}

/// The clips of a clock (`ObjectBackgroundClips.clock`).
#[derive(Clone, Debug, PartialEq)]
pub struct ClockClips {
    pub hour: Option<String>,
    pub minute: Option<String>,
}

/// A model's clips that play without a use, by name (`RendererDebugHooks.objectMotions`).
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectBackgroundClips {
    pub idle: Option<String>,
    pub growth: Option<String>,
    pub night: Option<String>,
    pub clock: Option<ClockClips>,
    /// Held open while the object is open.
    pub open: Option<String>,
    /// Round and round while the object runs on its own (content `runs`).
    pub running: Option<String>,
}

/// The game camera's lens and limits (`RendererDebugHooks.cameraInfo`).
#[derive(Clone, Debug, PartialEq)]
pub struct CameraInfo {
    pub fov: f64,
    pub radius: [f64; 2],
    pub beta: [f64; 2],
}

// not ported: `RendererDebugHooks` is an interface of methods (objectClips, objectMotions, objectPoints, cameraInfo,
// keepRoof): the renderer's own, with the Renderer interface (:485-925), which is not this unit's.

/// The land brush's cursor (`Renderer.setLandBrush`): two rings draped over the land round town point
/// (`x`, `z`), `radius` m and (where the brush is at full strength) `inner` m, tinted by what it does.
#[derive(Clone, Debug, PartialEq)]
pub struct LandCursor {
    pub x: f64,
    pub z: f64,
    pub radius: f64,
    pub inner: f64,
    /// What the brush does: step 1's land brushes (`up` to `cover`), step 2's zone brush (a use, `uses.ts`, or `erase`), or `bad` where it can't.
    pub tone: LandCursorTone,
}

/// What the land brush does (`LandCursor.tone`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LandCursorTone {
    Up,
    Down,
    Water,
    Cover,
    Bad,
    Use(UseKind),
    Erase,
}

/// What `Renderer.buildingAt` found: a lot's building (every building is a lot's).
#[derive(Clone, Debug, PartialEq)]
pub enum BuildingHit {
    Lot { plot: f64 },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-12, "{a} vs {b}");
    }

    // Goldens: `bun -e` over the TS birdActivity body, for hours 0, 3, 6.5, 10, 13, 16, 18, 21, 24.
    #[test]
    fn bird_activity_golden() {
        close(bird_activity(0.0), 0.5000000339949644);
        close(bird_activity(3.0), 0.5041764092590326);
        close(bird_activity(6.5), 0.9999995657134942);
        close(bird_activity(10.0), 0.4917411044546172);
        close(bird_activity(13.0), 0.30000122720890393);
        close(bird_activity(16.0), 0.542781803725227);
        close(bird_activity(18.0), 0.9249108764808817);
        close(bird_activity(21.0), 0.5043070461094479);
        close(bird_activity(24.0), 0.5000000044828221);
    }

    #[test]
    fn resize_key_cases() {
        assert_eq!(resize_key(None), "");
        let mut r = ObjectResize {
            from: [2.0, 1.0],
            size: [2.0, 1.0],
            tall: 0.0,
            ceiling: None,
        };
        assert_eq!(resize_key(Some(&r)), "");
        r.size = [1.5, 1.0];
        assert_eq!(resize_key(Some(&r)), "|1.5x1|0");
        r.size = [2.0, 1.0];
        r.tall = 10.0;
        assert_eq!(resize_key(Some(&r)), "|2x1|10");
        r.size = [0.1 + 0.2, 1.0];
        r.tall = 3.0;
        assert_eq!(resize_key(Some(&r)), "|0.30000000000000004x1|3");
    }
}
