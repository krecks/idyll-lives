//! Sims as skinned, animated characters, engine-neutral: what they do and how they are posed, frame by frame, and
//! the numbers the renderer draws them from (the pose texture's rows, each part's rows, the props', quilts' and the
//! selection ring's matrices). A port of web/src/render/shared/characters/residents.ts (S-04); the renderer draws
//! them through a `ResidentView` (`view`, R-06).
//!
//! The TS's performance model holds: one mesh per (body, part) drawn instanced, skinning on the GPU from the pose
//! texture, the CPU posing every visible resident once a frame (those far off every few frames, `FAR_EVERY`) and
//! uploading only the bands of rows that changed; no allocations per frame once warm (the props' keys are interned,
//! the action tables' answers kept per input).
//!
//! What differs from the TS, by design (Rust and sans-IO):
//! - Files come through `CharacterFiles` (the TS fetched them itself): `init`, `build` and `close_up` are async on it.
//! - Props are built by the owner between frames (`build_props`: the TS fired the view's promise and forgot it); a
//!   model file that came after failing is passed in (`model_file_arrived`) instead of a listener on the view.
//! - `performance.now()` (the voice lines' clock and `updateMs`) is `set_clock_ms`'s value, the owner's.
//! - The `?debug` window hooks are not here (the dev overlay reads the public fields).

mod choose;
mod faces;
mod frame;
mod held;
mod procedural;
mod rows;
#[cfg(test)]
mod tests;

pub use faces::FaceDebug;

use super::actions::{ActionAnim, JOINT_OPEN, action, finger_open};
use super::data::{BodyData, CLOSE_UP, CharacterSet, MorphSet};
use super::expressions::StageDirection;
use super::face::FaceMixer;
use super::measure::{PoseKit, lying_pose, measure_legs, measure_sit, outfit_fit};
use super::outfit::{OutfitParams, WEARS, Wear, outfit_for, write_outfit};
use super::parts::{FACE_PARTS, Range, YOUNG_STAGES, skin_chunks, wisps_of};
use super::pose::{Additive, PoseScratch, make_additive, reset_additive};
use super::rig::{MAX_CHARACTERS, SimRig, advance, clamp_build, clamp_height, player, split_key};
use super::seats::{LegFit, PlacedObject, SeatFit, SitClips, sit_clips};
use super::stride::{StrideCache, new_stride};
use super::view::{ResidentProp, ResidentView};
use crate::char_layout::{
    APPEARANCE_TEXELS, BONE_FLOATS, BONE_TEXELS, EXPRESSION_TEXELS, MORPH_TEXELS,
};
use crate::char_socials::Gesture;
use crate::char_sway::SWAY_FLOATS;
use crate::objects::TableRoom;
use crate::template_cache::{CachedTemplate, TemplateCache, TemplateHooks};
use client_base::assets_registry::AssetRegistry;
use client_base::assets_types::{AssetEntry, AssetType};
use client_base::content_index::Content;
use client_base::household_types::Appearance;
use client_base::noise::hash_int;
use client_base::protocol_build::{ObjectPlacement, SimInfo, SimLook};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// The key suffix of a body's quilt draped over it curled up (`blankets`).
const CURL: &str = ":curl";
/// A curled-up sleeper's quilt, a throw over them on a sofa: how far (m) it reaches past the feet, how far its sides
/// hang down, and how far past the neck its top edge is, towards the head.
struct CurlQuilt {
    past: f64,
    drop: f64,
    neck: f64,
}
const CURL_QUILT: CurlQuilt = CurlQuilt {
    past: 0.06,
    drop: 0.14,
    neck: -0.06,
};

/// How fast an upper-layer clip fades in over the one it replaces (per second).
const UPPER_FADE_RATE: f64 = 4.0;
/// How far ahead of the feet (m, body scale) the work clips' hands are at a counter.
const STATION_REACH: f64 = 0.5;
/// The most (m) a cook steps in to a station's tool.
const STATION_STEP_MAX: f64 = 0.45;
/// The most (m) a cook steps along a station to its tool: one only they use, one two share.
const STATION_ALONG_MAX: f64 = 1.2;
const STATION_ALONG_SHARED: f64 = 0.7;
/// How far (m) in from the ends of a station's top a tool placed in front of the cook stays (`tool_spot`).
const TOOL_END_MARGIN: f64 = 0.2;
/// Residents far off are posed in full every this many frames (every fourth with their faces at half the size), and
/// never more than `FAR_LAG` s apart.
const FAR_EVERY: [u32; 2] = [2, 4];
const FAR_LAG: f64 = 0.25;
/// How far round a seat's or a bed's bounds a Sim is on it (m: `object_at`), and the squares (m) they're kept by.
const REST_MARGIN: f64 = 0.05;
const REST_CELL: f64 = 4.0;
fn rest_cell(v: f64) -> f64 {
    (v / REST_CELL).floor()
}
/// A square's key (`cx * 0x10000 + cz`, as the TS has it).
fn rest_key(cx: f64, cz: f64) -> i64 {
    (cx * 65536.0 + cz) as i64
}
/// The most unchanged rows of the pose texture one upload spans between changed ones (`upload`).
const UPLOAD_GAP: usize = 8;
/// How long a resident the sim is catching up is hidden (real ms, `set_detail_area`).
pub const REVEAL_MS: f64 = 250.0;
/// A step in the land under a resident (m) past which it is eased, and the easing's time constant (s).
const GROUND_STEP: f64 = 0.05;
const GROUND_EASE: f64 = 0.04;
/// How fast a rise cut short finishes its step off the seat (per second).
const RISE_CATCH_UP: f64 = 4.0;
/// The bridge's longest extrapolation past the newest snapshot (client-game `bridge::MAX_EXTRAPOLATION_MS`).
const MAX_EXTRAPOLATION_MS: f64 = 15.0;
fn max_alpha(step_ms: f64) -> f64 {
    1.0 + MAX_EXTRAPOLATION_MS / step_ms
}

/// Where the files of the character set come from (the TS's `fetch`, through the build's gzipped copies): the bytes
/// of `url`, None when it doesn't come.
#[allow(async_fn_in_trait)]
pub trait CharacterFiles {
    async fn fetch(&mut self, url: &str) -> Option<Vec<u8>>;
}

/// `name` resolved against the set's `url` (the TS's `new URL(name, base)` for the set's plain file names).
fn file_of(url: &str, name: &str) -> String {
    match url.rfind('/') {
        Some(at) => format!("{}{name}", &url[..=at]),
        None => name.to_string(),
    }
}

thread_local! {
    /// The sets loaded, by URL: the residents, the faces and the previews each start one, and making its clips takes
    /// ~0.5 s of this thread (a long task at the game's start in WebKit, U-15), so it is made once.
    static SETS: RefCell<HashMap<String, CharacterSet>> = RefCell::default();
}

/// Loads the character set at `url` (its rig, then its bodies' binaries and its baked clips, if any), once a thread.
pub async fn load_set(files: &mut impl CharacterFiles, url: &str) -> Result<CharacterSet, String> {
    if let Some(set) = SETS.with(|s| s.borrow().get(url).cloned()) {
        return Ok(set);
    }
    let set = fetch_set(files, url).await?;
    SETS.with(|s| s.borrow_mut().insert(url.to_string(), set.clone()));
    Ok(set)
}

async fn fetch_set(files: &mut impl CharacterFiles, url: &str) -> Result<CharacterSet, String> {
    let rig = files
        .fetch(url)
        .await
        .ok_or_else(|| format!("{url}: missing"))?;
    let rig = String::from_utf8(rig).map_err(|e| e.to_string())?;
    let (meshes, anims) = CharacterSet::files(&rig)?;
    let mut bufs = Vec::with_capacity(meshes.len());
    for m in &meshes {
        let f = file_of(url, m);
        bufs.push(
            files
                .fetch(&f)
                .await
                .ok_or_else(|| format!("{f}: missing"))?,
        );
    }
    let anim = match &anims {
        Some(a) => {
            let f = file_of(url, a);
            Some(
                files
                    .fetch(&f)
                    .await
                    .ok_or_else(|| format!("{f}: missing"))?,
            )
        }
        None => None,
    };
    CharacterSet::parse(url, &rig, &bufs, anim.as_deref())
}

/// What `build` builds the residents from (the TS's `world` and the extra fields a preview gives its Sims).
#[derive(Default, Clone, Copy)]
pub struct World<'a> {
    pub sims: &'a [SimInfo],
    pub objects: &'a [ObjectPlacement],
    pub storeys: Option<f64>,
    pub storey_depth: Option<f64>,
    pub basement: Option<f64>,
    /// Residents drawn with the close-up body once it has loaded (`SimInfo & { closeUp }`), by id.
    pub close_up: &'a [f64],
    /// The id each resident's outfit is derived from where it isn't their row (`SimInfo & { outfitId }`).
    pub outfit_ids: &'a [(f64, f64)],
}

/// How `build` keeps what residents were doing (`keep`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    /// Every row starts afresh.
    None,
    /// Every row that stays keeps its state (previews restyling a Sim).
    Rows,
    /// Rows that hold the same resident in the same body keep theirs (the game).
    Residents,
}

/// Where a bike or an e-scooter left out by a place stands (its middle) and which way it faces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParkedAt {
    pub x: f64,
    pub z: f64,
    pub yaw: f64,
}

/// What a frame poses the residents by (the TS's `FrameState` with its layout).
pub struct ResidentFrame<'a> {
    pub prev: &'a [f32],
    pub curr: &'a [f32],
    pub alpha: f64,
    pub steps: f64,
    pub layout: &'a client_base::snapshot_layout::SnapshotLayout,
    /// The frame's time (ms).
    pub now: f64,
}

/// Where someone the newest snapshot has sat at (x, z), facing `yaw`, sits in a car that drives (`aboard`: rode in
/// last frame), as the car is drawn this frame: (x, z, yaw); None when they aren't in one.
pub type CarRide = Box<dyn FnMut(&ResidentFrame, f64, f64, f64, bool) -> Option<(f64, f64, f64)>>;

/// A test of a spot on the ground (x, z): in the shadow map, may cast, in the full-detail area.
pub type SpotTest = Box<dyn Fn(f64, f64) -> bool>;
/// The seat of the car at a spot.
pub type CarSeat = Box<dyn Fn(f64, f64) -> Option<super::seats::Seat>>;
/// Where an object's moving seat has its riders now (world space, from rest), by object id.
pub type RideOf = Box<dyn Fn(f64) -> Option<[f32; 16]>>;
/// Which way the sun's light goes (x, z), if there is a sun.
pub type SunOf = Box<dyn Fn() -> Option<(f64, f64)>>;
/// How far round an object's loop is (0..1), by object id.
pub type LoopOf = Box<dyn Fn(f64) -> Option<f64>>;
/// The height of the land at (x, z).
pub type Ground = Box<dyn Fn(f64, f64) -> f64>;
type Grips = HashMap<String, Option<Rc<Vec<(String, f64)>>>>;

/// A prop as built, in the cache: the prop (its matrices written per frame through the cache's shared refs) and the
/// files it was built without.
pub struct PropCell<P> {
    pub prop: RefCell<P>,
    failed: Vec<String>,
}
impl<P: ResidentProp> PropCell<P> {
    fn new(p: P) -> Self {
        let failed = p.failed().to_vec();
        PropCell {
            prop: RefCell::new(p),
            failed,
        }
    }
}
impl<P> CachedTemplate for PropCell<P> {
    fn failed(&self) -> &[String] {
        &self.failed
    }
}
/// The props' cache hooks: a prop set aside stops drawing (its matrices zeroed) and is dropped when disposed.
pub struct PropHooks;
impl<P: ResidentProp> TemplateHooks<PropCell<P>> for PropHooks {
    fn retell(&mut self, _url: &str) {}
    fn gone(&self) -> bool {
        false
    }
    fn hide(&mut self, template: &PropCell<P>) {
        template.prop.borrow_mut().matrices().fill(0.0);
    }
    fn dispose(&mut self, _template: PropCell<P>) {}
}

/// The bones the residents' code moves, by index.
#[derive(Clone, Copy, Default)]
pub(crate) struct Bones {
    pub pelvis: usize,
    pub spine_01: usize,
    pub spine_02: usize,
    pub spine_03: usize,
    pub neck_01: usize,
    pub head: usize,
    pub thigh_l: usize,
    pub thigh_r: usize,
    pub calf_l: usize,
    pub calf_r: usize,
    pub foot_l: usize,
    pub foot_r: usize,
    pub ball_l: usize,
    pub ball_r: usize,
    pub upperarm_l: usize,
    pub upperarm_r: usize,
    pub lowerarm_l: usize,
    pub lowerarm_r: usize,
    pub hand_l: usize,
    pub hand_r: usize,
    pub eye_l: Option<usize>,
    pub eye_r: Option<usize>,
}
impl Bones {
    fn of(set: &CharacterSet) -> Bones {
        let b = |n: &str| set.bone.get(n).copied().unwrap_or(0);
        Bones {
            pelvis: b("pelvis"),
            spine_01: b("spine_01"),
            spine_02: b("spine_02"),
            spine_03: b("spine_03"),
            neck_01: b("neck_01"),
            head: b("Head"),
            thigh_l: b("thigh_l"),
            thigh_r: b("thigh_r"),
            calf_l: b("calf_l"),
            calf_r: b("calf_r"),
            foot_l: b("foot_l"),
            foot_r: b("foot_r"),
            ball_l: b("ball_l"),
            ball_r: b("ball_r"),
            upperarm_l: b("upperarm_l"),
            upperarm_r: b("upperarm_r"),
            lowerarm_l: b("lowerarm_l"),
            lowerarm_r: b("lowerarm_r"),
            hand_l: b("hand_l"),
            hand_r: b("hand_r"),
            eye_l: set.bone.get("eye_l").copied(),
            eye_r: set.bone.get("eye_r").copied(),
        }
    }
}

/// A part mesh (`parts.ts` `PartMesh`): its mesh, whether drawn, the rows drawn now (`settings`, `count`), every
/// row wearing it (`all`), the face size it needs (`detail`), the range it's drawn at and its shell bit.
pub struct PartMesh<M> {
    pub mesh: M,
    pub enabled: bool,
    pub settings: Vec<f32>,
    pub count: usize,
    pub all: Vec<f32>,
    pub detail: f64,
    pub range: Range,
    pub shell: u32,
}

/// A body's quilt (`blankets`): the covered rows packed afresh each frame into `matrices` and `ext`, `drawn` of them.
pub(crate) struct Blanket<Q> {
    pub quilt: Q,
    pub foot_z: f64,
    pub top_z: f64,
    pub matrices: Vec<f32>,
    pub ext: Vec<f32>,
    pub tint: Vec<f32>,
    pub drawn: usize,
    pub shown: usize,
    pub base: bool,
    pub body: String,
}

/// A ghost of the `stress` test.
struct Ghost {
    x: f64,
    z: f64,
    clip: &'static str,
}

/// No prop in a slot (the TS's `null`): slots hold interned prop keys (`prop_keys`).
pub(crate) const NONE: u32 = u32::MAX;
/// A prop slot (the TS's `(string | null)[]` per row).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Slot {
    Held,
    Tool,
    Left,
    Right,
    Hand,
    Mount(usize),
}
const SLOTS: [Slot; 9] = [
    Slot::Held,
    Slot::Tool,
    Slot::Left,
    Slot::Right,
    Slot::Hand,
    Slot::Mount(0),
    Slot::Mount(1),
    Slot::Mount(2),
    Slot::Mount(3),
];
/// The slots a pose carried along takes with it (`carry_pose`).
const CARRIED_SLOTS: [Slot; 8] = [
    Slot::Held,
    Slot::Tool,
    Slot::Left,
    Slot::Right,
    Slot::Mount(0),
    Slot::Mount(1),
    Slot::Mount(2),
    Slot::Mount(3),
];

/// The actions' answers kept per input (`action` builds its sequences anew: asked once per input, not per frame).
#[derive(Default)]
pub(crate) struct ActionCache {
    by: HashMap<u64, Option<Rc<ActionAnim>>>,
}
impl ActionCache {
    pub(crate) fn get(
        &mut self,
        tag: &str,
        how: &str,
        height: f64,
        plate: &str,
        seated: bool,
        carried: bool,
    ) -> Option<Rc<ActionAnim>> {
        use std::hash::{BuildHasher, Hasher};
        if tag.is_empty() {
            return None;
        }
        let mut h =
            std::hash::BuildHasherDefault::<std::collections::hash_map::DefaultHasher>::default()
                .build_hasher();
        h.write(tag.as_bytes());
        h.write_u8(0xff);
        h.write(how.as_bytes());
        h.write_u8(0xff);
        h.write_u64(height.to_bits());
        h.write(plate.as_bytes());
        h.write_u8(u8::from(seated) | (u8::from(carried) << 1));
        self.by
            .entry(h.finish())
            .or_insert_with(|| action(tag, how, height, plate, seated, carried).map(Rc::new))
            .clone()
    }
}

pub struct Characters<V: ResidentView> {
    pub(crate) view: V,
    assets: Rc<AssetRegistry>,
    content: Option<Rc<Content>>,
    set: Option<CharacterSet>,
    b: Bones,
    /// The morphs the view's texture was last made from, when not the set's own (`close_up`).
    morphs_shown: Option<Rc<MorphSet>>,
    failed: bool,
    data: Vec<f32>,
    /// The pose texture as last uploaded, and which rows were drawn then (`upload`).
    uploaded: Vec<f32>,
    uploaded_visible: Vec<u8>,
    /// The last `update` changed how a drawn Sim looks: a mirror showing them draws again.
    pub posed: bool,
    /// The last `update` changed how a Sim looks where it casts into the sun's map: their shadows are drawn again.
    pub shadow_posed: bool,
    in_map: Option<SpotTest>,
    casts_at: Option<SpotTest>,
    casting: Vec<u8>,
    cast_gained: bool,
    posed_at: Vec<f32>,
    width: usize,
    mixer: Option<FaceMixer>,
    pub(crate) meshes: Vec<(String, PartMesh<V::Mesh>)>,
    pub(crate) shadow_meshes: Vec<(String, PartMesh<V::Mesh>)>,
    pub(crate) sims: Vec<Option<Box<SimRig>>>,
    restful: HashMap<i64, Vec<Rc<PlacedObject>>>,
    usable: Vec<Rc<PlacedObject>>,
    storey_depth: f64,
    pub(crate) object_by_id: HashMap<i64, Rc<PlacedObject>>,
    tables: HashMap<i64, TableRoom>,
    /// Seat ids by the placed object (the TS's `Map<PlacedObject, number>`, by address).
    seat_ids: HashMap<*const PlacedObject, i64>,
    footstools: Vec<Rc<PlacedObject>>,
    ride_of: Option<RideOf>,
    car_seat_at: Option<CarSeat>,
    car_ride: Option<CarRide>,
    ground: Option<Ground>,
    ride_m: [f32; 16],
    lanes_taken: Vec<f64>,
    action_tags: Rc<Vec<String>>,
    cuddle_action: i32,
    change_action: i32,
    scratch: PoseScratch,
    q_a: Vec<f32>,
    p_a: [f32; 3],
    q_b: Vec<f32>,
    p_b: [f32; 3],
    q_c: Vec<f32>,
    p_c: [f32; 3],
    add: Additive,
    upper_mask: Vec<f32>,
    finger_mask: Vec<f32>,
    head_tmp: [f32; 3],
    palm: [f32; 3],
    held_by: Vec<i16>,
    order: Vec<i16>,
    cradle: Vec<f32>,
    on_pad_of: Vec<Option<Rc<PlacedObject>>>,
    cradle_q: [f32; 12],
    cuddle_minutes: HashMap<String, f64>,
    gaze: [f32; 2],
    pub(crate) props: TemplateCache<PropCell<V::Prop>, PropHooks>,
    /// Interned prop keys: a key's id is its index.
    prop_keys: Vec<String>,
    prop_ids: HashMap<String, u32>,
    /// Keys asked for and not built yet (`build_props`).
    props_wanted: Vec<u32>,
    /// Each item's model key (`item.model ?? item.<id>`), by item id.
    item_keys: HashMap<String, u32>,
    held_prop: Vec<u32>,
    tool_prop: Vec<u32>,
    left_prop: Vec<u32>,
    right_prop: Vec<u32>,
    hand_prop: Vec<u32>,
    mount_props: [Vec<u32>; 4],
    prop_uses: Vec<u32>,
    frame3: [f32; 12],
    pub(crate) blankets: Vec<(String, Blanket<V::Quilt>)>,
    quilted: bool,
    bedding_colours: HashMap<String, Option<String>>,
    /// Bedding colours to ask the view for (`file_colour`): key, the model's entry, the part (`build_props`).
    bedding_wanted: Vec<(String, Option<String>, String)>,
    bare: Vec<u32>,
    /// Per Sim row: head top (x, y, z) for speech bubbles and the selection marker.
    pub heads: Vec<f32>,
    spots: Vec<f32>,
    storeys: Vec<f32>,
    groups: Vec<i16>,
    group_middle: Vec<f32>,
    face_px: Vec<f32>,
    far: Vec<u8>,
    pose_far: Vec<u8>,
    has_lod: bool,
    casts_shadows: bool,
    pub visible: Vec<u8>,
    in_car: Vec<u8>,
    glide_from: Vec<f64>,
    glide_to: Vec<f64>,
    glide_k: Vec<f64>,
    detail: Option<SpotTest>,
    in_area: Vec<u8>,
    reveal_at: Vec<f64>,
    mount_id: Vec<i32>,
    mount_on: Vec<f32>,
    wheel_turn: Vec<f32>,
    crank_turn: Vec<f32>,
    /// What the resident being posed rides now (`update`, for `choose`).
    mounting: Option<crate::char_vehicles::Mount>,
    /// The things ridden now or being got on or off (stable ids); changed only when they do (`ridden_changed`).
    pub ridden: HashSet<i64>,
    pub ridden_changed: bool,
    ridden_now: HashSet<i64>,
    /// The bikes and e-scooters left out by a place their riders are visiting, once they're off them.
    pub parked: HashMap<i64, ParkedAt>,
    pub parked_changed: bool,
    parked_now: HashMap<i64, ParkedAt>,
    park_at: Vec<Option<ParkedAt>>,
    mount_m: [[f32; 16]; 3],
    last_now: f64,
    clock: f64,
    frame_no: u32,
    /// Every resident posed in full every frame (to compare).
    pub every_frame: bool,
    still_key: f64,
    still_at: Vec<f64>,
    still_twice: Vec<u8>,
    still_flags: Vec<u8>,
    still_prev: Vec<f32>,
    still_curr: Vec<f32>,
    still_alpha: f64,
    still_steps: f64,
    sit_pelvis: HashMap<String, SeatFit>,
    floor_pelvis: HashMap<String, HashMap<&'static str, SeatFit>>,
    leg_fits: HashMap<String, HashMap<String, LegFit>>,
    sun_of: Option<SunOf>,
    loop_of: Option<LoopOf>,
    leg_add: [f32; 2],
    sling_at: [f32; 2],
    /// `?debug`: force a clip on every Sim, and keep the standing stance layers on it.
    pub force: Option<String>,
    pub force_stance: bool,
    /// `?debug`: an expression override.
    pub face_debug: Option<FaceDebug>,
    /// `?debug`: animation speed override.
    pub debug_rate: Option<f64>,
    /// CPU time of the last `update` (ms, smoothed; on `set_clock_ms`'s clock).
    pub update_ms: f64,
    emotion_ids: Vec<String>,
    /// Stage directions per Sim row (character creator / portraits only; empty in game).
    pub directions: Vec<Option<Rc<StageDirection>>>,
    selected: Option<usize>,
    /// Reduce motion: the selection ring keeps still.
    pub reduced_motion: bool,
    ring_matrix: Vec<f32>,
    cam: [f32; 5],
    has_cam: bool,
    feet_a: [f32; 6],
    feet_b: [f32; 6],
    fade_weights: Vec<f32>,
    q_goal: Vec<f32>,
    p_goal: [f32; 3],
    placed: [f32; 10],
    pin_add: Additive,
    stride_cache: StrideCache,
    ball_rim: [f32; 3],
    ball_feet: [f32; 2],
    head_q: [f32; 4],
    aim_at: [f32; 3],
    head_joints: Vec<f32>,
    /// How far each chair pulled up to a table is drawn pulled in now (m), by seat id (`TUCK`).
    pub pulled: HashMap<i64, f64>,
    /// The objects whose prop drawn at rest is in someone's hand now (`HandProp.rest`).
    pub rest_taken: HashSet<i64>,
    /// Where seed is being scattered now (x, z, the feeder's row), `seed_count` of them.
    pub seed: Vec<f32>,
    pub seed_count: usize,
    unseen_row: i32,
    /// Whether hair and hems lag behind the body.
    pub swaying: bool,
    sway: Vec<f32>,
    sway_at: [f32; 3],
    shadows_bare: bool,
    listed: Vec<u8>,
    lists_stale: bool,
    beds: HashMap<String, bool>,
    land_y: Vec<f64>,
    ghosts: Vec<Ghost>,
    /// The owner's clock (ms; the TS's `performance.now()`): voice lines play by it.
    clock_ms: f64,
    pub(crate) actions: ActionCache,
    gestures: HashMap<u32, HashMap<String, Gesture>>,
    sit_names: [(&'static str, SitClips); 3],
    rising: Vec<String>,
    on_floor: Vec<String>,
    /// The kept answers of the tables that build lists (`ride`, `gripped`), by object def.
    rides: HashMap<String, Option<Rc<super::actions::Ride>>>,
    key_buf: String,
    props_tokens: Vec<u64>,
    ball_t: f64,
    face_tmp: super::face::Face,
    blanket_beds: Vec<&'static str>,
    upper_buf: String,
    up_buf: String,
    grips: Grips,
    bunk_up: Vec<(String, f64)>,
    bunk_down: Vec<(String, f64)>,
    lane_seq: HashMap<String, Rc<Vec<String>>>,
    /// Builds again the props drawn without a model file that came (`model_file_arrived`).
    refresh_props: bool,
    /// Residents posed in full since this was last read (`choose`'s calls; the tests count them).
    pub chosen: u32,
}

impl<V: ResidentView> Characters<V> {
    /// `refresh_props`: builds again the props drawn without a model file that came (`model_file_arrived`; the
    /// game's). `casts_shadows`: Sims cast sun shadows (the shadow-only copies are built).
    pub fn new(
        view: V,
        assets: Rc<AssetRegistry>,
        content: Option<Rc<Content>>,
        refresh_props: bool,
        casts_shadows: bool,
    ) -> Self {
        let n = MAX_CHARACTERS;
        Characters {
            view,
            assets,
            content,
            set: None,
            b: Bones::default(),
            morphs_shown: None,
            failed: false,
            data: Vec::new(),
            uploaded: Vec::new(),
            uploaded_visible: vec![0; n],
            posed: false,
            shadow_posed: false,
            in_map: None,
            casts_at: None,
            casting: vec![0; n],
            cast_gained: false,
            posed_at: vec![0.0; n * 2],
            width: 0,
            mixer: None,
            meshes: Vec::new(),
            shadow_meshes: Vec::new(),
            sims: Vec::new(),
            restful: HashMap::new(),
            usable: Vec::new(),
            storey_depth: 0.0,
            object_by_id: HashMap::new(),
            tables: HashMap::new(),
            seat_ids: HashMap::new(),
            footstools: Vec::new(),
            ride_of: None,
            car_seat_at: None,
            car_ride: None,
            ground: None,
            ride_m: [0.0; 16],
            lanes_taken: Vec::new(),
            action_tags: Rc::new(Vec::new()),
            cuddle_action: -1,
            change_action: -1,
            scratch: PoseScratch::new(0),
            q_a: Vec::new(),
            p_a: [0.0; 3],
            q_b: Vec::new(),
            p_b: [0.0; 3],
            q_c: Vec::new(),
            p_c: [0.0; 3],
            add: make_additive(0),
            upper_mask: Vec::new(),
            finger_mask: Vec::new(),
            head_tmp: [0.0; 3],
            palm: [0.0; 3],
            held_by: vec![-1; n],
            order: vec![0; n],
            cradle: vec![0.0; n * 3],
            on_pad_of: vec![None; n],
            cradle_q: [0.0; 12],
            cuddle_minutes: HashMap::new(),
            gaze: [0.0; 2],
            props: TemplateCache::new(PropHooks),
            prop_keys: Vec::new(),
            prop_ids: HashMap::new(),
            props_wanted: Vec::new(),
            item_keys: HashMap::new(),
            held_prop: vec![NONE; n],
            tool_prop: vec![NONE; n],
            left_prop: vec![NONE; n],
            right_prop: vec![NONE; n],
            hand_prop: vec![NONE; n],
            mount_props: std::array::from_fn(|_| vec![NONE; n]),
            prop_uses: Vec::new(),
            frame3: [0.0; 12],
            blankets: Vec::new(),
            quilted: false,
            bedding_colours: HashMap::new(),
            bedding_wanted: Vec::new(),
            bare: vec![0; n],
            heads: vec![0.0; n * 3],
            spots: vec![f32::NAN; n * 2],
            storeys: vec![0.0; n],
            groups: vec![0; n * 3],
            group_middle: vec![0.0; n * 2],
            face_px: vec![1e6; n],
            far: vec![0; n],
            pose_far: vec![0; n],
            has_lod: false,
            casts_shadows,
            visible: vec![0; n],
            in_car: vec![0; n],
            glide_from: vec![0.0; n * 4],
            glide_to: vec![f64::NAN; n * 4],
            glide_k: vec![1.0; n],
            detail: None,
            in_area: vec![0; n],
            reveal_at: vec![f64::NAN; n],
            mount_id: vec![-1; n],
            mount_on: vec![0.0; n],
            wheel_turn: vec![0.0; n],
            crank_turn: vec![0.0; n],
            mounting: None,
            ridden: HashSet::new(),
            ridden_changed: false,
            ridden_now: HashSet::new(),
            parked: HashMap::new(),
            parked_changed: false,
            parked_now: HashMap::new(),
            park_at: vec![None; n],
            mount_m: [[0.0; 16]; 3],
            last_now: 0.0,
            clock: 0.0,
            frame_no: 0,
            every_frame: false,
            still_key: 0.0,
            still_at: vec![-1.0; n],
            still_twice: vec![0; n],
            still_flags: vec![0; n],
            still_prev: Vec::new(),
            still_curr: Vec::new(),
            still_alpha: f64::NAN,
            still_steps: f64::NAN,
            sit_pelvis: HashMap::new(),
            floor_pelvis: HashMap::new(),
            leg_fits: HashMap::new(),
            sun_of: None,
            loop_of: None,
            leg_add: [0.0; 2],
            sling_at: [0.0; 2],
            force: None,
            force_stance: false,
            face_debug: None,
            debug_rate: None,
            update_ms: 0.0,
            emotion_ids: Vec::new(),
            directions: Vec::new(),
            selected: None,
            reduced_motion: false,
            ring_matrix: vec![0.0; 16],
            cam: [0.0; 5],
            has_cam: false,
            feet_a: [0.0; 6],
            feet_b: [0.0; 6],
            fade_weights: Vec::new(),
            q_goal: Vec::new(),
            p_goal: [0.0; 3],
            placed: [0.0; 10],
            pin_add: make_additive(0),
            stride_cache: StrideCache::default(),
            ball_rim: [0.0; 3],
            ball_feet: [0.0; 2],
            head_q: [0.0; 4],
            aim_at: [0.0; 3],
            head_joints: vec![0.0; n * 3],
            pulled: HashMap::new(),
            rest_taken: HashSet::new(),
            seed: vec![0.0; n * 3],
            seed_count: 0,
            unseen_row: -1,
            swaying: true,
            sway: vec![0.0; n * 2 * SWAY_FLOATS],
            sway_at: [0.0; 3],
            shadows_bare: false,
            listed: vec![0; n],
            lists_stale: true,
            beds: HashMap::new(),
            land_y: vec![f64::NAN; n],
            ghosts: Vec::new(),
            clock_ms: 0.0,
            actions: ActionCache::default(),
            gestures: HashMap::new(),
            sit_names: [
                ("", sit_clips("")),
                ("Floor", sit_clips("Floor")),
                ("Ground", sit_clips("Ground")),
            ],
            rising: super::seats::rising(),
            on_floor: super::seats::on_floor(),
            rides: HashMap::new(),
            key_buf: String::new(),
            props_tokens: Vec::new(),
            ball_t: 0.0,
            face_tmp: super::face::neutral(),
            blanket_beds: super::seats::blanket_beds(),
            upper_buf: String::new(),
            up_buf: String::new(),
            grips: HashMap::new(),
            bunk_up: super::actions::bunk_up(),
            bunk_down: super::actions::bunk_down(),
            lane_seq: HashMap::new(),
            refresh_props,
            chosen: 0,
        }
    }

    /// The renderer (`ResidentView`) the residents are drawn through.
    pub fn view(&self) -> &V {
        &self.view
    }
    pub fn view_mut(&mut self) -> &mut V {
        &mut self.view
    }
    /// The character set, once loaded.
    pub fn set(&self) -> Option<&CharacterSet> {
        self.set.as_ref()
    }
    /// The pose texture's data (one row per resident) and its width (texels).
    pub fn data(&self) -> &[f32] {
        &self.data
    }
    pub fn data_mut(&mut self) -> &mut [f32] {
        &mut self.data
    }
    pub fn width(&self) -> usize {
        self.width
    }
    /// The owner's clock now (ms: the TS's `performance.now()`), for the voice lines.
    pub fn set_clock_ms(&mut self, ms: f64) {
        self.clock_ms = ms;
    }
    /// The resident rig of row `i` (tests and the dev overlay).
    pub fn rig(&self, i: usize) -> Option<&SimRig> {
        self.sims.get(i).and_then(|r| r.as_deref())
    }

    /// Fixed-step playback: the animation's clock and the frames posed back to 0.
    pub fn restart_clock(&mut self) {
        self.clock = 0.0;
        self.frame_no = 0;
        self.last_now = 0.0;
    }

    pub(crate) fn is_rising(&self, key: &str) -> bool {
        self.rising.iter().any(|r| r == key)
    }
    pub(crate) fn is_on_floor(&self, key: &str) -> bool {
        self.on_floor.iter().any(|r| r == key)
    }
    pub(crate) fn sit_clips(&self, floor: &str) -> &SitClips {
        &self
            .sit_names
            .iter()
            .find(|(n, _)| *n == floor)
            .unwrap_or(&self.sit_names[0])
            .1
    }

    /// Loads the character set and creates the pose texture; false if unavailable.
    pub async fn init(&mut self, files: &mut impl CharacterFiles) -> bool {
        if self.set.is_some() {
            return true;
        }
        if self.failed {
            return false;
        }
        let url = match self.assets.get("model.sim", AssetType::Character) {
            Some(AssetEntry::Character(c)) => c.url.clone(),
            _ => {
                self.failed = true;
                return false;
            }
        };
        match load_set(files, &url).await {
            Ok(set) => {
                self.start_set(set);
                true
            }
            Err(err) => {
                eprintln!("[render] characters unavailable {err}");
                self.failed = true;
                false
            }
        }
    }

    /// `init` with the set loaded (`load_set`): the pose texture, the masks, the bodies measured, the quilts, the ring.
    pub fn start_set(&mut self, set: CharacterSet) {
        let nb = set.bones.len();
        self.width = nb * BONE_TEXELS + APPEARANCE_TEXELS + MORPH_TEXELS;
        self.data = vec![0.0; self.width * MAX_CHARACTERS * 4];
        self.uploaded = vec![0.0; self.data.len()];
        self.view
            .init(&set, &mut self.data, self.width, MAX_CHARACTERS);
        if let Some(m) = &set.morphs {
            self.mixer = Some(FaceMixer::new(m));
        }
        self.b = Bones::of(&set);
        self.scratch = PoseScratch::new(nb);
        self.q_a = vec![0.0; nb * 4];
        self.q_goal = vec![0.0; nb * 4];
        self.pin_add = make_additive(nb);
        self.q_b = vec![0.0; nb * 4];
        self.q_c = vec![0.0; nb * 4];
        self.add = make_additive(nb);
        // Upper body: spine_02 and everything above it (arms, neck, head); spine_01 half.
        self.upper_mask = vec![0.0; nb];
        for b in 0..nb {
            let mut p = b as i32;
            let mut w = 0.0f32;
            while p >= 0 {
                let n = &set.bones[p as usize];
                if n == "spine_02" {
                    w = 1.0;
                    break;
                }
                if n == "spine_01" && p as usize == b {
                    w = 0.5;
                }
                p = set.parents[p as usize];
            }
            self.upper_mask[b] = w;
        }
        // How far each finger joint opens towards the rest pose (scaled by the hand pose): `^(finger)_0(\d)`.
        self.finger_mask = vec![0.0; nb];
        for (b, n) in set.bones.iter().enumerate() {
            for finger in ["index", "middle", "ring", "pinky", "thumb", "fingers"] {
                let Some(d) = n
                    .strip_prefix(finger)
                    .and_then(|r| r.strip_prefix("_0"))
                    .and_then(|r| r.chars().next())
                    .and_then(|c| c.to_digit(10))
                else {
                    continue;
                };
                let joint = (d as usize)
                    .checked_sub(1)
                    .and_then(|j| JOINT_OPEN.get(j))
                    .copied()
                    .unwrap_or(1.0);
                self.finger_mask[b] = (finger_open(finger).unwrap_or(f64::NAN) * joint) as f32;
                break;
            }
        }
        let bodies: Vec<Rc<BodyData>> = set.bodies.values().cloned().collect();
        for body in &bodies {
            self.measure_body(&set, body);
        }
        let mut kit = PoseKit::new(&set);
        let lying: Vec<_> = bodies
            .iter()
            .map(|b| (b.clone(), lying_pose(&mut kit, b, "lie")))
            .collect();
        // One stretch range for both quilts (their toes are within a centimetre).
        let toe_z = lying
            .iter()
            .map(|(_, l)| l.feet_z)
            .fold(f64::NEG_INFINITY, f64::max)
            + 0.03;
        self.view.quilt_material(toe_z, toe_z + 0.29);
        self.quilted = true;
        for (body, l) in &lying {
            self.add_quilt(body, l, "");
            let curl = lying_pose(&mut kit, body, "lieCurl");
            self.add_quilt(body, &curl, CURL);
        }
        drop(kit);
        self.view.create_ring(&self.ring_matrix);
        self.set = Some(set);
    }

    /// The mesh part of a hairstyle (manifest `model.hair.<style>` may name another part).
    fn hair_part(&self, style: &str) -> String {
        let key = format!("model.hair.{style}");
        if self.assets.has(&key, AssetType::Character)
            && let Some(AssetEntry::Character(c)) = self.assets.get(&key, AssetType::Character)
            && let Some(p) = &c.part
        {
            return p.clone();
        }
        format!("hair.{style}")
    }

    /// Loads a life stage's body (`female` as a `child`) once; None when the set has none or its file doesn't come.
    async fn load_stage(
        &mut self,
        files: &mut impl CharacterFiles,
        base: &str,
        stage: &str,
    ) -> Option<Rc<BodyData>> {
        let set = self.set.as_ref()?;
        let name = format!("{base}.{stage}");
        if let Some(b) = set.bodies.get(&name) {
            return Some(b.clone());
        }
        let mesh = set.bodies.get(base)?.stages.get(stage)?.mesh.clone();
        let url = file_of(&set.url, &mesh);
        let Some(buf) = files.fetch(&url).await else {
            eprintln!("[render] life stage unavailable {base} {stage}");
            return None;
        };
        let set = self.set.as_mut()?;
        set.add_stage(base, stage, &buf)?;
        set.bodies.get(&name).cloned()
    }

    /// Fetches the close-up body for residents of `gender` at life stage `stage` (the base body's without one), once,
    /// and gives the view the morphs with its own among them. Resolves to whether it is there.
    pub async fn close_up(
        &mut self,
        files: &mut impl CharacterFiles,
        gender: &str,
        stage: Option<&str>,
    ) -> bool {
        if !self.init(files).await {
            return false;
        }
        let base = self.base_body(gender);
        let stage = stage.unwrap_or(&base.stage).to_string();
        let base_name = base.name.clone();
        let Some(info) = base.close_up.clone() else {
            return false;
        };
        if !info.parts.contains_key(CLOSE_UP) {
            return false;
        }
        // The family's file, once.
        let have = self
            .set
            .as_ref()
            .and_then(|s| s.bodies.get(&base_name))
            .is_some_and(|b| b.parts.contains(CLOSE_UP));
        if !have {
            let url = file_of(&self.set.as_ref().unwrap().url, &info.mesh);
            let Some(buf) = files.fetch(&url).await else {
                eprintln!("[render] close-up body unavailable {base_name}");
                return false;
            };
            if !self.set.as_mut().unwrap().add_close_up(&base_name, &buf) {
                return false;
            }
        }
        let mut ok = true;
        if stage != base.stage {
            let name = format!("{base_name}.{stage}");
            let done = self
                .set
                .as_ref()
                .and_then(|s| s.bodies.get(&name))
                .is_some_and(|b| b.parts.contains(CLOSE_UP));
            if !done {
                let body = self.load_stage(files, &base_name, &stage).await;
                let base_now = self
                    .set
                    .as_ref()
                    .unwrap()
                    .bodies
                    .get(&base_name)
                    .cloned()
                    .unwrap();
                let deltas = base_now.stages.get(&stage).and_then(|s| s.hd.clone());
                ok = match (body, deltas) {
                    (Some(_), Some(d)) if d.parts.contains_key(CLOSE_UP) => {
                        let url = file_of(&self.set.as_ref().unwrap().url, &d.mesh);
                        match files.fetch(&url).await {
                            Some(buf) => self
                                .set
                                .as_mut()
                                .unwrap()
                                .add_close_up_stage(&base_name, &stage, &buf),
                            None => {
                                eprintln!("[render] close-up body unavailable {name}");
                                false
                            }
                        }
                    }
                    _ => false,
                };
            }
        }
        let set = self.set.as_ref().unwrap();
        if ok && let Some(m) = &set.close_up_morphs {
            let shown = self.morphs_shown.as_ref().or(set.morphs.as_ref());
            if shown.is_none_or(|s| !Rc::ptr_eq(m, s)) {
                self.morphs_shown = Some(m.clone());
                self.view.set_morphs(m);
            }
        }
        ok
    }

    /// Whether the close-up body for `gender` at `stage` has loaded (`close_up`).
    pub fn has_close_up(&self, gender: &str, stage: Option<&str>) -> bool {
        let Some(set) = &self.set else { return false };
        let base = self.base_body(gender);
        let body = match stage {
            Some(s) if s != base.stage => set.bodies.get(&format!("{}.{s}", base.name)).cloned(),
            _ => Some(base),
        };
        body.is_some_and(|b| b.parts.contains(CLOSE_UP))
    }

    /// The base body (young adult) for a gender.
    fn base_body(&self, gender: &str) -> Rc<BodyData> {
        base_body_of(self.set.as_ref().unwrap(), gender)
    }
}

/// The base body (young adult) of `set` for a gender.
fn base_body_of(set: &CharacterSet, gender: &str) -> Rc<BodyData> {
    {
        set.bodies
            .get(if gender == "female" { "female" } else { "male" })
            .or_else(|| set.bodies.values().next())
            .cloned()
            .unwrap()
    }
}

impl<V: ResidentView> Characters<V> {
    /// Emotion ids in snapshot order (`emotion` field = index + 1), for facial expressions.
    pub fn set_emotions(&mut self, ids: &[String]) {
        self.emotion_ids = ids.to_vec();
    }

    /// Shows the selection ring under Sim `id` (None hides it).
    pub fn select(&mut self, id: Option<usize>) {
        self.selected = id;
    }

    fn write_ring(&mut self, time: f64) {
        let m = &mut self.ring_matrix;
        m.fill(0.0);
        let rig = self
            .selected
            .and_then(|id| self.sims.get(id))
            .and_then(|r| r.as_deref());
        if let Some(rig) = rig
            && rig.visible
            && !super::actions::is_lying(&rig.cur.key)
        {
            let r = 0.95 * rig.scale * (1.0 + (time * 2.4).sin() * 0.03);
            let a = time * 0.5;
            m[0] = (a.cos() * r) as f32;
            m[2] = (-a.sin() * r) as f32;
            m[5] = 1.0;
            m[8] = (a.sin() * r) as f32;
            m[10] = (a.cos() * r) as f32;
            m[12] = rig.x as f32;
            m[13] = 0.03;
            m[14] = rig.z as f32;
            m[15] = 1.0;
        }
        self.view.ring_moved();
    }
    /// The quilts as last written (the renderer keeps no reference to their arrays, R-06): each one's mesh, its
    /// copies' matrices (16 floats each), `ext` (2 each) and `tint` (3 each), and how many it draws.
    pub fn quilts(&self) -> impl Iterator<Item = (&V::Quilt, &[f32], &[f32], &[f32], usize)> {
        self.blankets
            .iter()
            .map(|(_, b)| (&b.quilt, &b.matrices[..], &b.ext[..], &b.tint[..], b.drawn))
    }

    /// The selection ring's matrix (all zeros: hidden).
    pub fn ring(&self) -> &[f32] {
        &self.ring_matrix
    }

    /// Character meshes in use (shadow casters; small details excluded); none if Sims cast no shadows.
    pub fn casters(&self) -> Vec<&V::Mesh> {
        let mut out = Vec::new();
        if !self.casts_shadows {
            return out;
        }
        for (_, p) in &self.shadow_meshes {
            if p.enabled {
                out.push(&p.mesh);
            }
        }
        if !out.is_empty() {
            return out;
        }
        for (key, p) in &self.meshes {
            let small = [":eyes", ":brows", ":lashes", ":teeth", ":tongue", ":shoes."]
                .iter()
                .any(|s| key.contains(s))
                || key.ends_with(".wisps");
            if p.enabled && !small {
                out.push(&p.mesh);
            }
        }
        out
    }

    /// Builds instances for the world's Sims (meshes and materials are cached). `keep` keeps the animation state.
    pub async fn build(&mut self, files: &mut impl CharacterFiles, world: World<'_>, keep: Keep) {
        if !self.init(files).await {
            return;
        }
        let look = |s: &SimInfo| -> Option<Appearance> {
            match &s.appearance {
                SimLook::Look(a) => Some((**a).clone()),
                _ => None,
            }
        };
        // Life stages other than the base bodies' load on demand, the first time a Sim needs them.
        for s in world.sims {
            if s.gone.is_some() || s.id >= MAX_CHARACTERS as f64 {
                continue;
            }
            let base = self.base_body(&s.gender);
            let Some(stage) = look(s).and_then(|a| a.stage) else {
                continue;
            };
            if stage == base.stage {
                continue;
            }
            if let Some(b) = self.load_stage(files, &base.name, &stage).await {
                let set = self.set.take().unwrap();
                if !self.sit_pelvis.contains_key(&b.name) {
                    self.measure_body(&set, &b);
                }
                // Its own quilt, draped over its own lying pose.
                if !self.blankets.iter().any(|(k, _)| *k == b.name) && self.quilted {
                    let mut kit = PoseKit::new(&set);
                    let l = lying_pose(&mut kit, &b, "lie");
                    let c = lying_pose(&mut kit, &b, "lieCurl");
                    drop(kit);
                    self.add_quilt(&b, &l, "");
                    self.add_quilt(&b, &c, CURL);
                }
                self.set = Some(set);
            }
        }
        let set = self.set.take().unwrap();
        // Positions arrive in lot rows, which hold every storey.
        self.storey_depth = if world.storeys.unwrap_or(1.0) > 1.0 || world.basement.is_some() {
            world.storey_depth.unwrap_or(0.0)
        } else {
            0.0
        };
        let mut kept = if keep != Keep::None {
            std::mem::take(&mut self.sims)
        } else {
            Vec::new()
        };
        self.sims.clear();
        self.ghosts.clear();
        self.data.fill(0.0);
        self.visible.fill(0);
        self.bare.fill(0);
        let mut groups: Vec<(String, Vec<f64>)> = Vec::new();
        let push = |groups: &mut Vec<(String, Vec<f64>)>, key: String, id: f64| match groups
            .iter_mut()
            .find(|(k, _)| *k == key)
        {
            Some((_, l)) => l.push(id),
            None => groups.push((key, vec![id])),
        };
        for s in world.sims {
            if s.id >= MAX_CHARACTERS as f64 || s.gone.is_some() {
                continue;
            }
            let ap = look(s);
            let base = base_body_of(&set, &s.gender);
            let stage = ap.as_ref().and_then(|a| a.stage.clone());
            let body = match &stage {
                Some(st) if *st != base.stage => set
                    .bodies
                    .get(&format!("{}.{st}", base.name))
                    .cloned()
                    .unwrap_or_else(|| base.clone()),
                _ => base.clone(),
            };
            let shaped = stage.as_ref().is_some_and(|st| body.stage == *st);
            let hair_key = self.hair_part(&ap.as_ref().map_or("short".to_string(), |a| {
                serde_json::to_value(a.hair_style)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_string))
                    .unwrap_or_default()
            }));
            let outfit_id = world
                .outfit_ids
                .iter()
                .find(|(id, _)| *id == s.id)
                .map_or(s.id, |(_, o)| *o);
            let fine = world.close_up.contains(&s.id) && body.parts.contains(CLOSE_UP);
            let outfit = s.outfit.unwrap_or(0.0) as i32;
            let day = outfit_for(
                outfit_id,
                &s.gender,
                ap.as_ref(),
                &body,
                Wear::Day,
                None,
                outfit,
                fine,
            );
            // (Pyjamas are the same garments, so the same chunks show at night.)
            for chunk in skin_chunks(&body, &day.parts) {
                let part = if fine && chunk == "body" {
                    CLOSE_UP.to_string()
                } else {
                    chunk
                };
                if body.parts.contains(&part) {
                    push(&mut groups, format!("{}:{part}", body.name), s.id);
                }
            }
            for part in FACE_PARTS {
                if body.parts.contains(part) {
                    push(&mut groups, format!("{}:{part}", body.name), s.id);
                }
            }
            // The hair and the beard, each with its wisps.
            let mut hair = vec![hair_key];
            if ap.as_ref().and_then(|a| a.beard).unwrap_or(false)
                && !YOUNG_STAGES.contains(&body.stage.as_str())
            {
                hair.push("hair.beard".to_string());
            }
            for h in &hair {
                for part in [h.clone(), wisps_of(h)] {
                    if body.parts.contains(&part) {
                        push(&mut groups, format!("{}:{part}", body.name), s.id);
                    }
                }
            }
            for part in &day.parts {
                if body.parts.contains(part) {
                    push(&mut groups, format!("{}:{part}", body.name), s.id);
                }
            }
            // The low-detail body and clothes (drawn instead when the Sim is far from the camera).
            for part in std::iter::once("lod.body".to_string())
                .chain(day.parts.iter().map(|p| format!("lod.{p}")))
            {
                if body.parts.contains(&part) {
                    push(&mut groups, format!("{}:{part}", body.name), s.id);
                }
            }
            let height = clamp_height(ap.as_ref().map(|a| a.height));
            let stage_scale = if shaped {
                1.0
            } else {
                ap.as_ref().and_then(|a| a.stage_scale).unwrap_or(1.0)
            };
            let scale = (super::actions::base_height(&base.name).unwrap_or(1.72) / base.height)
                * height
                * stage_scale;
            let build = clamp_build(ap.as_ref().and_then(|a| a.build));
            let head = if shaped {
                1.0
            } else {
                ap.as_ref().and_then(|a| a.stage_head).unwrap_or(1.0)
            };
            let stoop = ap.as_ref().and_then(|a| a.stage_stoop).unwrap_or(0.0);
            let size = body.height / base.height;
            let who = format!(
                "{}|{}|{}|{}|{}|{}",
                s.name,
                client_base::js::number_to_string(s.generation.unwrap_or(0.0)),
                s.gender,
                stage.as_deref().unwrap_or(""),
                body.name,
                client_base::js::number_to_string(outfit_id)
            );
            let id = s.id as usize;
            let old = kept.get_mut(id).and_then(Option::take);
            let mut rig = match old {
                Some(mut old) if keep == Keep::Rows || old.who == who => {
                    old.who = who;
                    old.body = body.clone();
                    old.scale = scale;
                    old.size = size;
                    old.head = head;
                    old.stoop = stoop;
                    old.build = build;
                    old.worn = None;
                    old
                }
                _ => Box::new(SimRig::new(
                    id as i32,
                    who,
                    body.clone(),
                    scale,
                    head,
                    stoop,
                    build,
                    size,
                    set.morphs.as_ref().map_or(0, |m| m.expressions),
                )),
            };
            let fit = outfit_fit(&set, &base);
            let outfits: HashMap<_, _> = WEARS
                .iter()
                .map(|&w| {
                    (
                        w,
                        outfit_for(
                            outfit_id,
                            &s.gender,
                            ap.as_ref(),
                            &body,
                            w,
                            Some(fit),
                            outfit,
                            fine,
                        ),
                    )
                })
                .collect();
            let day_worn = outfits[&Wear::Day].clone();
            rig.outfits = Some(outfits);
            self.wear(&set, &mut rig, id, &day_worn);
            let face = super::identity::face_of(ap.as_ref(), outfit_id as i32);
            self.write_face(&set, &mut rig, id, &face);
            if self.sims.len() <= id {
                self.sims.resize_with(id + 1, || None);
            }
            self.sims[id] = Some(rig);
        }
        for (_, p) in self.meshes.iter_mut().chain(self.shadow_meshes.iter_mut()) {
            p.enabled = false;
            self.view.part_enabled(&mut p.mesh, false);
        }
        self.has_lod = set.bodies.values().any(|b| b.parts.contains("lod.body"));
        for (key, ids) in &groups {
            let (body_name, part) = split_key(key);
            let Some(body) = set.bodies.get(body_name).cloned() else {
                continue;
            };
            let Some(pm) = self.part_mesh(&body, part, false) else {
                continue;
            };
            self.set_instances(pm, false, ids);
            self.enable_part(pm, false, true);
            // Every Sim casts its sun shadow from the low-detail body and clothes (no hair, no face).
            if self.casts_shadows
                && part.starts_with("lod.")
                && let Some(sm) = self.part_mesh(&body, part, true)
            {
                self.set_instances(sm, true, ids);
                self.enable_part(sm, true, true);
            }
        }
        // Objects Sims sit, lie or stand at (for seat heights and object-use animations).
        self.object_by_id.clear();
        let objects: Vec<Rc<PlacedObject>> = world
            .objects
            .iter()
            .map(|o| Rc::new(self.placed_object(o)))
            .collect();
        self.still_key += 1.0;
        self.restful.clear();
        for o in &objects {
            if !o.restful {
                continue;
            }
            let mut cx = rest_cell(o.min_x - REST_MARGIN);
            while cx <= rest_cell(o.max_x + REST_MARGIN) {
                let mut cz = rest_cell(o.min_z - REST_MARGIN);
                while cz <= rest_cell(o.max_z + REST_MARGIN) {
                    self.restful
                        .entry(rest_key(cx, cz))
                        .or_default()
                        .push(o.clone());
                    cz += 1.0;
                }
                cx += 1.0;
            }
        }
        self.usable = objects
            .iter()
            .filter(|o| super::actions::use_seq(&o.def).is_some())
            .cloned()
            .collect();
        self.footstools = objects
            .iter()
            .filter(|o| o.footstool.is_some())
            .cloned()
            .collect();
        for (j, o) in world.objects.iter().enumerate() {
            self.object_by_id.insert(o.id as i64, objects[j].clone());
        }
        self.seat_ids.clear();
        for (j, o) in world.objects.iter().enumerate() {
            if self.tables.contains_key(&(o.id as i64)) {
                self.seat_ids.insert(Rc::as_ptr(&objects[j]), o.id as i64);
            }
        }
        let blanket_beds = super::seats::blanket_beds();
        let beds = world
            .objects
            .iter()
            .any(|o| blanket_beds.contains(&o.def.as_str()));
        let bodies: HashSet<String> = self
            .sims
            .iter()
            .flatten()
            .map(|r| r.body.name.clone())
            .collect();
        let rows = self.sims.len();
        for (_, b) in self.blankets.iter_mut() {
            // `update` compacts the covered rows; with none, not drawn at all.
            b.shown = 0;
            self.view.quilt_rows(&mut b.quilt, 0, false);
            self.view.quilt_enabled(
                &mut b.quilt,
                rows > 0 && beds && (b.base || bodies.contains(&b.body)),
            );
        }
        self.view.upload_poses();
        self.uploaded.copy_from_slice(&self.data);
        self.uploaded_visible.copy_from_slice(&self.visible);
        self.posed = true;
        self.set = Some(set);
    }

    /// A placed object as the residents use it (`build`'s map over the world's objects).
    fn placed_object(&mut self, o: &ObjectPlacement) -> PlacedObject {
        use super::seats as S;
        use client_base::content_types_a::{Layer, OneOrMany, Pose as P};
        let z = self.ground_row(o.z);
        // Its middle where it stands (things that stand anywhere on their tile); the bounds stay on tiles.
        let (cx, cz) = client_base::storeys::object_centre(o.x, o.z, o.w, o.d, o.offset);
        let content = self.content.clone();
        let def = content.as_deref().and_then(|c| c.object(&o.def));
        // (A thing on a top used sitting is used from the seat pulled up to the top, not sat on.)
        let restful = S::seats().contains_key(&o.def)
            || S::beds().contains_key(&o.def)
            || def.is_some_and(|d| {
                d.layer != Some(Layer::Surface)
                    && d.interactions
                        .iter()
                        .any(|i| matches!(i.pose, Some(P::Sit | P::Lie)))
            });
        let lift = o.tall.unwrap_or(0.0) / 100.0;
        let seat = S::seat_of(def, &o.def);
        let stand = def.and_then(|d| d.stand.as_ref()).map(|s| S::StandOn {
            h: s.height + lift,
            motion: s.motion,
        });
        let mount = if def.is_some_and(|d| d.vehicle.is_some()) {
            crate::char_vehicles::mount(&o.def)
        } else {
            None
        };
        let paint = if def.is_some_and(|d| d.held.is_some()) || mount.is_some() {
            let entry = match def.and_then(|d| self.assets.get(&d.model, AssetType::Model)) {
                Some(AssetEntry::Model(m)) => Some(m.clone()),
                _ => None,
            };
            client_base::protocol_build::colors_key(
                crate::model_entry::paint_colors(entry.as_ref(), o.colors.as_ref()).as_ref(),
            )
        } else {
            String::new()
        };
        let at = if paint.is_empty() {
            String::new()
        } else {
            format!("@{paint}")
        };
        let held = def
            .and_then(|d| d.held.as_ref().map(|h| (d, h)))
            .map(|(d, h)| {
                let parts: Vec<String> = match &h.part {
                    OneOrMany::One(p) => vec![p.clone()],
                    OneOrMany::Many(v) => v.clone(),
                };
                S::HeldProp {
                    keys: parts
                        .iter()
                        .map(|p| format!("{}#{p}{at}", d.model))
                        .collect(),
                    grip: h.grip,
                }
            });
        let yaw_of = |o: &ObjectPlacement| {
            ((o.rot * 90.0 + o.turn.unwrap_or(0.0)) * std::f64::consts::PI) / 180.0
        };
        // (Ridden, drawn under its rider: `write_mount`.)
        let ride = match (mount, def.and_then(|d| d.vehicle.as_ref().map(|v| (d, v)))) {
            (Some(m), Some((d, v))) => Some(S::Ride {
                mount: *m,
                keys: crate::char_vehicles::mount_nodes(m)
                    .iter()
                    .map(|n| format!("{}#node:{n}{at}", d.model))
                    .collect(),
                speed: v.speed,
                yaw: yaw_of(o),
            }),
            _ => None,
        };
        let made = def.and_then(|d| d.footprint).unwrap_or((1.0, 1.0));
        let footstool = S::footstools().get(&o.def).map(|st| S::Footstool {
            hw: (st[0] / 2.0) * o.size.map_or(1.0, |s| s[0] / (made.0 * 100.0)),
            hd: (st[1] / 2.0) * o.size.map_or(1.0, |s| s[1] / (made.1 * 100.0)),
            yaw: yaw_of(o),
        });
        let quilt = if S::blanket_beds().contains(&o.def.as_str()) {
            self.bedding_of(&o.def, def.map(|d| d.model.as_str()), o.colors.as_ref())
        } else {
            None
        };
        let built_in = def.is_some_and(|d| {
            d.surface.is_some() && d.interactions.iter().any(|i| i.pose == Some(P::Sit))
        });
        PlacedObject {
            def: o.def.clone(),
            how: def.and_then(|d| d.how.clone()).map(Rc::new),
            rot: o.rot as i32,
            yaw: (o.rot * std::f64::consts::PI) / 2.0
                + (o.turn.unwrap_or(0.0) * std::f64::consts::PI) / 180.0,
            seat: S::Seat {
                h: seat.h + lift,
                ..seat
            },
            stand,
            held,
            lift,
            restful,
            built_in,
            quilt,
            footstool,
            ride,
            cx,
            cz: z + cz - o.z,
            min_x: o.x,
            min_z: z,
            max_x: o.x + o.w,
            max_z: z + o.d,
        }
    }

    /// A lot row on the ground storey's rows (where it's drawn, lifted to its storey's height).
    pub(crate) fn ground_row(&self, z: f64) -> f64 {
        let d = self.storey_depth;
        if d > 0.0 { z - (z / d).floor() * d } else { z }
    }

    /// `stress` in a game: the extra Sims in the rows from `rows` on, the snapshot's own count (its residents and
    /// servers come before them, whether they were built or not).
    pub fn stress_after(&mut self, rows: usize, n: usize, x: f64, z: f64) {
        if self.sims.len() < rows {
            self.sims.resize_with(rows, || None);
        }
        self.stress(n, x, z);
    }

    /// `?debug` stress test: `n` extra animated Sims in a grid around (x, z), cloned from Sim 0.
    pub fn stress(&mut self, n: usize, x: f64, z: f64) {
        let Some(set) = self.set.take() else { return };
        let Some(base) = self.sims.iter().flatten().next().map(|b| (**b).clone()) else {
            self.set = Some(set);
            return;
        };
        self.still_key += 1.0;
        let count = self.sims.len();
        const CLIPS: [&str; 6] = ["idle", "walk", "talk", "foldArms", "idle", "walk"];
        // Young adults of both genders in a T-shirt, trousers and sneakers.
        let bodies = [base_body_of(&set, "male"), base_body_of(&set, "female")];
        let clothes: Vec<String> = ["top.tee", "bottom.trousers", "shoes.sneakers"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let mut parts: Vec<String> = FACE_PARTS.iter().map(|s| s.to_string()).collect();
        parts.push("hair.short".into());
        parts.extend(clothes.iter().cloned());
        let mut chunks: Vec<String> = Vec::new();
        for b in &bodies {
            for c in skin_chunks(b, &clothes) {
                if !chunks.contains(&c) {
                    chunks.push(c);
                }
            }
        }
        parts.extend(chunks);
        parts.push("lod.body".into());
        parts.extend(clothes.iter().map(|c| format!("lod.{c}")));
        self.ghosts.clear();
        let mut k = 0;
        while k < n && count + k < MAX_CHARACTERS {
            let id = count + k;
            self.ghosts.push(Ghost {
                x: x + (k % 5) as f64 * 1.1,
                z: z + (k / 5) as f64 * 1.1,
                clip: CLIPS[k % CLIPS.len()],
            });
            let body = bodies[k % 2].clone();
            // (`{ ...base, ... }`: the first resident's state, with its own body, players and face.)
            let mut rig = Box::new(base.clone());
            rig.id = id as i32;
            rig.scale = super::actions::base_height(&body.name).unwrap_or(1.72) / body.height;
            rig.body = body.clone();
            rig.head = 1.0;
            rig.stoop = 0.0;
            rig.build = 1.0;
            rig.size = 1.0;
            rig.cur = player();
            rig.prev = player();
            rig.stride = new_stride();
            rig.upper = player();
            rig.upper_prev = player();
            rig.upper_fade = 1.0;
            rig.visible = true;
            rig.x = 0.0;
            rig.z = 0.0;
            rig.yaw = k as f64;
            rig.seed = hash_int(id as f64);
            rig.face = super::face::neutral();
            rig.face_state = vec![0.0; set.morphs.as_ref().map_or(0, |m| m.expressions)];
            rig.eyes = [0.0; 4];
            rig.speech = None;
            let face = super::identity::face_of(None, id as i32);
            self.write_face(&set, &mut rig, id, &face);
            let look: Appearance = serde_json::from_str(
                r##"{"body":"#5F86C9","skin":"#C08A64","hair":"#2B2320","hairStyle":"short","height":1,"top":"top.tee","bottom":"bottom.trousers","shoes":"shoes.sneakers"}"##,
            )
            .unwrap();
            let o = outfit_for(
                id as f64,
                &body.name,
                Some(&look),
                &body,
                Wear::Day,
                None,
                0,
                false,
            );
            let at = self.row(id) + set.bones.len() * BONE_FLOATS;
            write_outfit(&o, &mut self.data, at);
            if self.sims.len() <= id {
                self.sims.resize_with(id + 1, || None);
            }
            self.sims[id] = Some(rig);
            k += 1;
        }
        // The ghosts' meshes (and the low-detail ones' shadow copies), even where nobody in the world wears them.
        for body in &bodies {
            for part in &parts {
                let shadows: &[bool] = if self.casts_shadows && part.starts_with("lod.") {
                    &[false, true]
                } else {
                    &[false]
                };
                for &shadow in shadows {
                    if let Some(pm) = self.part_mesh(body, part, shadow)
                        && !self.pm(pm, shadow).enabled
                    {
                        self.pm_mut(pm, shadow).all.clear();
                        self.enable_part(pm, shadow, true);
                    }
                }
            }
        }
        for shadow in [false, true] {
            let n = if shadow {
                self.shadow_meshes.len()
            } else {
                self.meshes.len()
            };
            for at in 0..n {
                let (key, pm) = if shadow {
                    &self.shadow_meshes[at]
                } else {
                    &self.meshes[at]
                };
                if !pm.enabled {
                    continue;
                }
                let (body_name, part) = split_key(key);
                let mut ids: Vec<f64> = pm.all.iter().step_by(4).map(|&v| f64::from(v)).collect();
                for k in 0..self.ghosts.len() {
                    if bodies[k % 2].name == body_name && parts.iter().any(|p| p == part) {
                        ids.push((count + k) as f64);
                    }
                }
                self.set_instances(at, shadow, &ids);
            }
        }
        self.set = Some(set);
    }

    fn pose_ghosts(&mut self, set: &mut CharacterSet, count: usize, dt: f64, time: f64) {
        for k in 0..self.ghosts.len() {
            let i = count + k;
            let (gx, gz, clip) = (self.ghosts[k].x, self.ghosts[k].z, self.ghosts[k].clip);
            let Some(mut rig) = self.sims[i].take() else {
                continue;
            };
            if rig.cur.key != clip {
                self.start(set, &mut rig, clip, 0.2, 1.0, true, 0.0, 0.0, 0.0);
            }
            advance(&mut rig.cur, dt);
            rig.w = 1.0;
            super::pose::sample_clip(
                set,
                rig.cur.clip.as_ref().unwrap(),
                rig.cur.time,
                &mut self.q_a,
                &mut self.p_a,
            );
            let pa = self.p_a;
            super::pose::blend_into(
                &mut self.q_a,
                &mut self.p_a,
                &set.source_rest_q,
                &pa,
                0.6,
                Some(&self.finger_mask),
            );
            reset_additive(&mut self.add);
            // (The TS's ghost is `{ ...base }`: it shares the first resident's bearing array, eased by each in turn.)
            let base = self
                .sims
                .iter()
                .position(Option::is_some)
                .filter(|&b| b < count);
            if let Some(b) = base {
                rig.bearing = self.sims[b].as_ref().unwrap().bearing;
            }
            self.procedural(set, &mut rig, i, 0, 0, None, 0.0, false, time, dt);
            if let Some(b) = base {
                self.sims[b].as_mut().unwrap().bearing = rig.bearing;
            }
            self.posed_at[i * 2] = gx as f32;
            self.posed_at[i * 2 + 1] = gz as f32;
            let pl = super::pose::Placement {
                qx: 0.0,
                qy: (rig.yaw / 2.0).sin(),
                qz: 0.0,
                qw: (rig.yaw / 2.0).cos(),
                x: gx,
                y: 0.0,
                z: gz,
                scale: rig.scale,
                head: Some(rig.head),
                build: Some(rig.build),
                eyes: Some(&rig.eyes),
            };
            let row = self.row(i);
            super::pose::skin(
                set,
                &rig.body,
                &self.q_a,
                &self.p_a,
                &self.add,
                &pl,
                &mut self.scratch,
                &mut self.data,
                row,
                &mut self.head_tmp,
                true,
            );
            self.visible[i] = 1;
            self.sims[i] = Some(rig);
        }
    }

    /// Stops listening for model files (the renderer goes).
    pub fn dispose(&mut self) {}

    /// Removes the Sims (end of a session); meshes stay cached.
    pub fn clear(&mut self) {
        // (The next game's residents start on a clock of their own.)
        self.restart_clock();
        self.still_key += 1.0;
        self.sims.clear();
        self.ghosts.clear();
        self.restful.clear();
        self.usable.clear();
        self.footstools.clear();
        self.object_by_id.clear();
        self.visible.fill(0);
        for (_, p) in self.meshes.iter_mut().chain(self.shadow_meshes.iter_mut()) {
            p.enabled = false;
            self.view.part_enabled(&mut p.mesh, false);
        }
        for (_, b) in self.blankets.iter_mut() {
            self.view.quilt_enabled(&mut b.quilt, false);
        }
        for i in 0..MAX_CHARACTERS {
            for slot in SLOTS {
                self.write_prop(slot, i, NONE);
            }
        }
        // What each row had of the last game goes with it.
        self.held_by.fill(-1);
        self.mount_id.fill(-1);
        self.face_px.fill(1e6);
        self.spots.fill(f32::NAN);
        self.on_pad_of.fill(None);
        self.park_at.fill(None);
        for rows in [
            &mut self.posed_at,
            &mut self.cradle,
            &mut self.storeys,
            &mut self.group_middle,
            &mut self.mount_on,
            &mut self.wheel_turn,
            &mut self.crank_turn,
            &mut self.head_joints,
            &mut self.sway,
        ] {
            rows.fill(0.0);
        }
        self.bare.fill(0);
        self.groups.fill(0);
        for rows in [
            &mut self.far,
            &mut self.pose_far,
            &mut self.in_car,
            &mut self.in_area,
        ] {
            rows.fill(0);
        }
        // Props built without their files are built (and their files tried) afresh in the next session.
        self.props.drop_failed();
    }

    /// Walk mode's resident row, drawn without a body (-1: none).
    pub fn unseen(&self) -> i32 {
        self.unseen_row
    }
    pub fn set_unseen(&mut self, row: i32) {
        // (Paused, the row given back is posed again, not left as zeroed: `still_key`.)
        if row != self.unseen_row {
            self.still_key += 1.0;
        }
        self.unseen_row = row;
    }

    /// Head-top position of Sim `i` (None if not drawn).
    pub fn head(&self, i: usize) -> Option<[f64; 3]> {
        if i >= MAX_CHARACTERS || self.visible[i] == 0 {
            return None;
        }
        Some([0, 1, 2].map(|k| f64::from(self.heads[i * 3 + k])))
    }

    /// Whether Sim `i` is drawn standing on the ground storey.
    pub fn on_ground(&self, i: usize) -> bool {
        i < MAX_CHARACTERS && self.visible[i] != 0 && self.storeys[i].abs() < 0.01
    }

    /// The stride of Sim `i` while it is drawn walking, jogging or running, for the footsteps' sound: (phase, rate,
    /// gear, bare feet). None otherwise.
    pub fn stride(&self, i: usize) -> Option<(f64, f64, usize, bool)> {
        if i >= MAX_CHARACTERS || self.visible[i] == 0 {
            return None;
        }
        let rig = self.sims.get(i)?.as_deref()?;
        let cur = &rig.cur;
        let clip = cur.clip.as_ref()?;
        if cur.frozen.is_some() || !super::actions::is_gait(&cur.key) {
            return None;
        }
        let at = (cur.time + rig.lag * cur.rate) / clip.duration;
        let gear = super::actions::GEARS.iter().position(|g| *g == cur.key)?;
        Some((
            at - at.floor(),
            cur.rate / clip.duration,
            gear,
            (self.bare[i] & super::outfit::SHELL_BITS.shoes) != 0,
        ))
    }

    /// Where Sim `i` stands (x, z), also when not drawn; None while away or unknown.
    pub fn spot(&self, i: usize) -> Option<(f64, f64)> {
        if i >= MAX_CHARACTERS || self.spots[i * 2].is_nan() {
            return None;
        }
        Some((
            f64::from(self.spots[i * 2]),
            f64::from(self.spots[i * 2 + 1]),
        ))
    }

    pub(crate) fn row(&self, i: usize) -> usize {
        i * self.width * 4
    }

    /// Gives Sim `i` its own face (`identity`): its identity texels, and what the face moves of its eyeballs.
    fn write_face(
        &mut self,
        set: &CharacterSet,
        rig: &mut SimRig,
        i: usize,
        face: &HashMap<String, f64>,
    ) {
        let Some(m) = &set.morphs else { return };
        let o = self.row(i)
            + set.bones.len() * BONE_FLOATS
            + (APPEARANCE_TEXELS + EXPRESSION_TEXELS) * 4;
        super::identity::write_identity(m, &rig.body, face, &mut self.data, o, &mut rig.eyes);
    }

    /// Puts `worn` (one of its `outfits`) on Sim `i`: its appearance texels, and the shells it doesn't draw (`bare`).
    pub(crate) fn wear(
        &mut self,
        set: &CharacterSet,
        rig: &mut SimRig,
        i: usize,
        worn: &OutfitParams,
    ) {
        rig.worn = Some(worn.clone());
        let at = self.row(i) + set.bones.len() * BONE_FLOATS;
        write_outfit(worn, &mut self.data, at);
        if self.bare[i] != worn.bare {
            self.shadows_bare = true;
        }
        self.bare[i] = worn.bare;
        rig.skirt = worn.parts.iter().any(|p| p == "bottom.skirt")
            && (worn.bare & super::outfit::SHELL_BITS.bottom) == 0;
    }

    /// Uploads the pose texture's rows that changed since the last upload, in bands of rows (none while paused).
    pub(crate) fn upload(&mut self) {
        let stride = self.width * 4;
        let mut lo: i64 = -1;
        let mut hi: i64 = -1;
        let mut shadowed = false;
        for i in 0..MAX_CHARACTERS {
            if self.visible[i] == 0 && self.uploaded_visible[i] == 0 {
                continue;
            }
            self.uploaded_visible[i] = self.visible[i];
            let end = (i + 1) * stride;
            let mut k = i * stride;
            while k < end && self.data[k] == self.uploaded[k] {
                k += 1;
            }
            if k == end {
                continue;
            }
            self.uploaded[k..end].copy_from_slice(&self.data[k..end]);
            if lo >= 0 && i as i64 - hi > UPLOAD_GAP as i64 + 1 {
                self.view
                    .upload_pose_rows(lo as usize, (hi - lo + 1) as usize);
                lo = -1;
            }
            if lo < 0 {
                lo = i as i64;
            }
            hi = i as i64;
            if shadowed {
                continue;
            }
            shadowed = self.in_map.as_ref().is_none_or(|m| {
                m(
                    f64::from(self.posed_at[i * 2]),
                    f64::from(self.posed_at[i * 2 + 1]),
                )
            });
        }
        self.posed = lo >= 0;
        self.shadow_posed = shadowed || self.cast_gained;
        self.cast_gained = false;
        if lo >= 0 {
            self.view
                .upload_pose_rows(lo as usize, (hi - lo + 1) as usize);
        }
    }

    /// Whether the frame's snapshots (their first `n` floats) and how far between them are the last paused frame's;
    /// kept for the next.
    fn same_frame(&mut self, frame: &ResidentFrame, n: usize) -> bool {
        let n = n.min(frame.prev.len()).min(frame.curr.len());
        let mut same = frame.alpha == self.still_alpha
            && frame.steps == self.still_steps
            && self.still_prev.len() == n;
        let mut j = 0;
        while same && j < n {
            let (a, b, c, d) = (
                frame.prev[j],
                self.still_prev[j],
                frame.curr[j],
                self.still_curr[j],
            );
            same = (a == b || (a.is_nan() && b.is_nan())) && (c == d || (c.is_nan() && d.is_nan()));
            j += 1;
        }
        if same {
            return true;
        }
        if self.still_prev.len() != n {
            self.still_prev = vec![0.0; n];
            self.still_curr = vec![0.0; n];
        }
        self.still_prev.copy_from_slice(&frame.prev[..n]);
        self.still_curr.copy_from_slice(&frame.curr[..n]);
        self.still_alpha = frame.alpha;
        self.still_steps = frame.steps;
        false
    }

    /// The seat a sitting Sim is on: the object they use if it's a seat, else the seat under them.
    pub(crate) fn seat_under(
        &self,
        rig: &SimRig,
        use_obj: Option<&Rc<PlacedObject>>,
    ) -> Option<Rc<PlacedObject>> {
        if let Some(u) = use_obj
            && u.restful
        {
            return Some(u.clone());
        }
        self.object_at(rig.x, rig.z).or_else(|| use_obj.cloned())
    }

    /// The seat or bed whose bounds (and `REST_MARGIN` round them) hold (x, z): the one whose middle is nearest.
    pub(crate) fn object_at(&self, x: f64, z: f64) -> Option<Rc<PlacedObject>> {
        let (cx, cz) = (rest_cell(x), rest_cell(z));
        if !cx.is_finite() || !cz.is_finite() {
            return None;
        }
        let mut best: Option<&Rc<PlacedObject>> = None;
        let mut best_d = f64::INFINITY;
        for o in self
            .restful
            .get(&rest_key(cx, cz))
            .map_or(&[][..], |v| &v[..])
        {
            if x < o.min_x - REST_MARGIN
                || x > o.max_x + REST_MARGIN
                || z < o.min_z - REST_MARGIN
                || z > o.max_z + REST_MARGIN
            {
                continue;
            }
            let d = (x - o.cx).abs() + (z - o.cz).abs();
            if d < best_d {
                best = Some(o);
                best_d = d;
            }
        }
        best.cloned()
    }

    /// The object a standing Sim faces (within reach), if any.
    pub(crate) fn object_in_front(&self, rig: &SimRig) -> Option<Rc<PlacedObject>> {
        let fx = rig.x + rig.yaw.sin() * 0.55;
        let fz = rig.z + rig.yaw.cos() * 0.55;
        let mut best = None;
        let mut best_d = 0.6;
        for o in &self.usable {
            let qx = client_base::noise::clamp(fx, o.min_x, o.max_x);
            let qz = client_base::noise::clamp(fz, o.min_z, o.max_z);
            let d = (fx - qx).hypot(fz - qz);
            if d < best_d {
                best = Some(o.clone());
                best_d = d;
            }
        }
        best
    }

    /// The tables seats face, with what is in front of them, by seat id: set with each world.
    pub fn set_tables(&mut self, tables: HashMap<i64, TableRoom>) {
        self.tables = tables;
        self.still_key += 1.0;
        self.seat_ids.clear();
        for id in self.tables.keys() {
            if let Some(o) = self.object_by_id.get(id) {
                self.seat_ids.insert(Rc::as_ptr(o), *id);
            }
        }
    }

    /// The chairs pulled in now (`pulled`): each as far as the least pulled-in of those on it.
    fn pull_chairs(&mut self) {
        self.pulled.clear();
        for rig in self.sims.iter().flatten() {
            if !rig.visible || rig.tuck_seat < 0 || rig.tuck <= 0.001 {
                continue;
            }
            let e = self
                .pulled
                .entry(i64::from(rig.tuck_seat))
                .or_insert(rig.tuck);
            *e = e.min(rig.tuck);
        }
    }

    /// Whether a spot casts into the sun's map (None: everywhere): only residents posed there draw the map again.
    pub fn set_shadow_test(&mut self, in_map: Option<SpotTest>) {
        self.in_map = in_map;
    }
    /// Whether a spot may cast into a shadow map (None: everywhere): the shadow-only copies draw only the Sims there.
    pub fn set_cast_test(&mut self, casts_at: Option<SpotTest>) {
        self.casts_at = casts_at;
    }
    /// The seat of the car at a spot, for those sitting there with no object under them.
    pub fn set_car_seat(&mut self, seat_at: Option<CarSeat>) {
        self.car_seat_at = seat_at;
    }
    /// Where those sat in a car that drives sit as it is drawn this frame.
    pub fn set_car_ride(&mut self, ride: Option<CarRide>) {
        self.car_ride = ride;
    }
    /// The land under the residents (the landscape's `heightAt`); None: flat.
    pub fn set_ground(&mut self, ground: Option<Ground>) {
        self.ground = ground;
    }
    /// Where the sim moves residents every tick (None: everywhere).
    pub fn set_detail_area(&mut self, test: Option<SpotTest>) {
        self.detail = test;
    }
    /// Where residents sitting or lying on an object are carried by its moving seat (`ObjectMotion::ride`).
    pub fn set_ride(&mut self, ride_of: Option<RideOf>) {
        self.ride_of = ride_of;
    }
    /// Which way the sun's light goes (x, z).
    pub fn set_sun(&mut self, sun_of: Option<SunOf>) {
        self.sun_of = sun_of;
    }
    /// How far round an object's loop is (`ObjectMotion::loop_phase`).
    pub fn set_loop(&mut self, loop_of: Option<LoopOf>) {
        self.loop_of = loop_of;
    }

    /// The floor Sim `i` at (x, z) stands on, on storey `th`: the storey's height over the land there (a step eased).
    fn floor_at(&mut self, th: f64, x: f64, z: f64, i: usize, dt: f64) -> f64 {
        let at = self.ground.as_ref().map_or(0.0, |g| g(x, z));
        let mut land = if at.is_finite() { at } else { 0.0 };
        let was = self.land_y[i];
        if !was.is_nan() && (land - was).abs() > GROUND_STEP {
            land = was + (land - was) * (1.0 - (-dt.max(0.0) / GROUND_EASE).exp());
        }
        self.land_y[i] = land;
        th * client_base::lens::WALL_HEIGHT + land
    }

    /// A body's seated pelvis offsets and its legs in the clips.
    fn measure_body(&mut self, set: &CharacterSet, body: &BodyData) {
        let mut kit = PoseKit::new(set);
        self.sit_pelvis
            .insert(body.name.clone(), measure_sit(&mut kit, body, "sit"));
        let floors = super::clips::seated::FLOOR_SITS
            .iter()
            .map(|f| (f.name, measure_sit(&mut kit, body, &sit_clips(f.name).sit)))
            .collect();
        self.floor_pelvis.insert(body.name.clone(), floors);
        self.leg_fits
            .insert(body.name.clone(), measure_legs(&mut kit, body));
    }

    /// What a Sim wears now: pyjamas for a night's sleep, the shoes off for a nap on a bed, a towel in the shower and
    /// sat in a bath (swimwear in a hot tub), else the day clothes.
    pub(crate) fn wear_for(
        &mut self,
        rig: &SimRig,
        pose: f64,
        moving: bool,
        w: f64,
        use_obj: Option<&Rc<PlacedObject>>,
        tag: &str,
    ) -> Wear {
        use residents_poses::*;
        if moving {
            return Wear::Day;
        }
        if pose == LIE {
            if !super::actions::is_lying(&rig.cur.key) || w <= 0.5 {
                return Wear::Day;
            }
            // (A lying Sim whose use isn't known is taken to sleep, as its face and its quilt are.)
            if !rig.tag_known || tag == "sleep" {
                return Wear::Night;
            }
            return if tag == "nap"
                && rig
                    .bed
                    .as_ref()
                    .is_some_and(|b| self.slept_in(&b.def.clone()))
            {
                Wear::Rest
            } else {
                Wear::Day
            };
        }
        let def = use_obj.map_or("", |o| o.def.as_str());
        let water = super::seats::bath_wear(def).or(if tag == "bath" || tag == "shower" {
            Some(Wear::Towel)
        } else {
            None
        });
        match water {
            Some(w) if pose == SIT || tag == "shower" => w,
            _ => Wear::Day,
        }
    }

    /// Things slept in (a use tagged `sleep`: beds, the crib), by def.
    fn slept_in(&mut self, def: &str) -> bool {
        if let Some(&b) = self.beds.get(def) {
            return b;
        }
        let b = self
            .content
            .as_ref()
            .and_then(|c| c.object(def))
            .is_some_and(|d| {
                d.interactions.iter().any(|x| {
                    x.tags
                        .as_ref()
                        .is_some_and(|t| t.iter().any(|t| t == "sleep"))
                })
            });
        self.beds.insert(def.to_string(), b);
        b
    }

    /// Length (s) of the clip played for `key` (0 before the set has loaded).
    pub fn clip_duration(&mut self, key: &str) -> f64 {
        match self.set.as_mut() {
            Some(set) => clip_of(set, key).duration,
            None => 0.0,
        }
    }
}

/// The clip played for `key` (turns on the spot baked the first time they're played), else the idle.
mod residents_poses {
    pub(crate) use super::frame::{LIE, SIT};
}

pub(crate) fn clip_of(set: &mut CharacterSet, key: &str) -> Rc<super::data::Clip> {
    if let Some(c) = set.clips.get(key) {
        return c.clone();
    }
    super::turns::turn_clip_in(set, key).unwrap_or_else(|| set.clips.get("idle").cloned().unwrap())
}
