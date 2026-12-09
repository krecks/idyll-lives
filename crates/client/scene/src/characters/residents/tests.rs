//! The residents' tests: the scripted lot against its record (`tests/golden/residents.json`) and the recorded matrix
//! maths, their cost, on the land, riding, crossfades and the close-up body.

use super::*;
use crate::characters::data::golden::to_base64;
use crate::characters::view::RowChange;
use client_base::snapshot_layout::{HeaderLayout, SimField, SnapshotLayout, sim_fields};
use client_base::testing::check_golden;
use client_base::url::Url;
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

mod allocs;
mod blend;
mod close_up;
mod cost;
mod rides;

// ---------------------------------------------------------------------------------------------------------------
// The page's world in a test: files from web/public, the shipped content and manifests, a recording view.

/// Runs a future that never waits on anything outside (the test's files are on disk).
pub(super) fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

/// Files under web/public by URL path; every name asked for, and the names answered as missing.
#[derive(Default)]
pub(super) struct Public {
    pub fetched: Vec<String>,
    pub missing: HashSet<String>,
}
impl CharacterFiles for Public {
    async fn fetch(&mut self, url: &str) -> Option<Vec<u8>> {
        let page = Url::parse("http://localhost/", None);
        let path =
            Url::parse(url, page.as_ref()).map_or(url.to_string(), |u| u.pathname().to_string());
        let name = path.rsplit('/').next().unwrap_or("").to_string();
        self.fetched.push(name.clone());
        if self.missing.contains(&name) {
            return None;
        }
        let file = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../web/public")
            .join(path.trim_start_matches('/'));
        std::fs::read(file).ok()
    }
}

pub(super) fn content() -> Rc<Content> {
    thread_local!(static C: Rc<Content> = Rc::new(Content::new(client_base::testing::merged_content()).unwrap()));
    C.with(Rc::clone)
}

pub(super) fn assets() -> Rc<AssetRegistry> {
    use client_base::assets_build::BuildQuery;
    use client_base::assets_types::Manifest;
    fn stack(url: Url, out: &mut Vec<(Url, Manifest)>) {
        let path = url.pathname().trim_start_matches('/').to_string();
        let m: Manifest = serde_json::from_str(&client_base::testing::public_file(&path)).unwrap();
        let packs = m.packs.clone().unwrap_or_default();
        out.push((url.clone(), m));
        for pack in packs {
            stack(Url::parse(&pack, Some(&url)).unwrap(), out);
        }
    }
    thread_local!(static A: Rc<AssetRegistry> = {
        let mut manifests = Vec::new();
        stack(Url::parse("http://localhost/assets/manifest.json", None).unwrap(), &mut manifests);
        Rc::new(AssetRegistry::from_manifests(&BuildQuery::new(None, Url::parse("http://localhost/", None).unwrap()), &manifests))
    });
    A.with(Rc::clone)
}

/// A part mesh as the recording view keeps it.
#[derive(Clone, Debug, Default)]
pub(super) struct PartRec {
    pub name: String,
    pub shadow: bool,
    pub enabled: bool,
    pub rows: Vec<f32>,
    pub count: usize,
}
impl PartRec {
    pub fn ids(&self) -> Vec<usize> {
        (0..self.count).map(|j| self.rows[j * 4] as usize).collect()
    }
}
#[derive(Clone, Debug, Default)]
pub(super) struct QuiltRec {
    pub enabled: bool,
    pub count: usize,
}
/// A prop as the test's view builds it: its matrices, its top (a part's: [0, 0.95, 0.12]), a node's pivot.
pub(super) struct TestProp {
    pub key: String,
    pub matrices: Vec<f32>,
    pub top: [f64; 3],
    pub pivot: Option<Vec<f32>>,
    pub count: usize,
}
impl ResidentProp for TestProp {
    fn matrices(&mut self) -> &mut [f32] {
        &mut self.matrices
    }
    fn top(&self) -> [f64; 3] {
        self.top
    }
    fn failed(&self) -> &[String] {
        &[]
    }
    fn pivot(&self) -> Option<&[f32]> {
        self.pivot.as_deref()
    }
}

/// Each node's pivot (`model#node:<name>`) as a test's view builds it.
pub(super) type Pivots = fn(&str) -> Option<Vec<f32>>;

/// The recording view: a stand-in renderer that keeps what it is given.
#[derive(Default)]
pub(super) struct RecView {
    pub parts: Vec<PartRec>,
    pub quilts: Vec<QuiltRec>,
    pub log: Vec<String>,
    pub width: usize,
    /// The camera: position, the drawing's height (px), its field of view; None: no camera.
    pub cam: Option<[f64; 5]>,
    /// Props built with a part's top ([0, 0.95, 0.12]: the residents test's).
    pub part_tops: bool,
    /// Each node's pivot (`model#node:<name>`, the bike tests').
    pub pivots: Option<Pivots>,
    pub morphs: Vec<usize>,
    pub uploads: Vec<(usize, usize)>,
    pub record_uploads: bool,
    pub keep_log: bool,
    /// Parts made (not shadow copies), by name, in order (the close-up test's).
    pub made: Vec<String>,
}
impl ResidentView for RecView {
    type Mesh = usize;
    type Quilt = usize;
    type Prop = TestProp;
    fn init(&mut self, _set: &CharacterSet, _data: &mut [f32], width: usize, _rows: usize) {
        self.width = width;
    }
    fn set_morphs(&mut self, morphs: &MorphSet) {
        self.morphs.push(morphs.height);
    }
    fn upload_poses(&mut self) {
        if self.keep_log {
            self.log.push("poses".into());
        }
    }
    fn upload_pose_rows(&mut self, from: usize, count: usize) {
        if self.record_uploads {
            self.uploads.push((from, count));
        }
        if self.keep_log {
            self.log.push(format!("rows {from} {count}"));
        }
    }
    fn create_part(&mut self, body: &BodyData, part: &str, shadow: bool) -> usize {
        if !shadow {
            self.made.push(format!("{}:{part}", body.name));
        }
        self.parts.push(PartRec {
            name: format!(
                "{}:{}:{part}",
                if shadow { "shadow" } else { "part" },
                body.name
            ),
            shadow,
            enabled: true,
            rows: Vec::new(),
            count: 0,
        });
        self.parts.len() - 1
    }
    fn part_enabled(&mut self, mesh: &mut usize, on: bool) {
        self.parts[*mesh].enabled = on;
    }
    fn set_part_rows(&mut self, mesh: &mut usize, rows: &[f32], per_frame: bool) {
        let p = &mut self.parts[*mesh];
        p.rows = rows.to_vec();
        p.count = rows.len() / 4;
        if self.keep_log {
            let line = format!("set {} {} {per_frame}", p.name, p.count);
            self.log.push(line);
        }
    }
    fn part_rows(&mut self, mesh: &mut usize, rows: &[f32], count: usize, change: RowChange) {
        let p = &mut self.parts[*mesh];
        // (Into its own room: the allocation test counts the residents' allocations, not this view's.)
        p.rows.clear();
        p.rows.extend_from_slice(rows);
        p.count = count;
        if self.keep_log && change == RowChange::New {
            let line = format!("new {} {count}", p.name);
            self.log.push(line);
        }
    }
    fn quilt_material(&mut self, toe_z: f64, foot_z: f64) {
        if self.keep_log {
            self.log.push(format!("quilts {toe_z} {foot_z}"));
        }
    }
    fn create_quilt(
        &mut self,
        _name: &str,
        _g: &crate::characters::blanket::QuiltGeometry,
        _m: &[f32],
        _e: &[f32],
        _t: &[f32],
    ) -> usize {
        self.quilts.push(QuiltRec {
            enabled: false,
            count: 0,
        });
        self.quilts.len() - 1
    }
    fn quilt_rows(&mut self, quilt: &mut usize, count: usize, _upload: bool) {
        self.quilts[*quilt].count = count;
    }
    fn quilt_enabled(&mut self, quilt: &mut usize, on: bool) {
        self.quilts[*quilt].enabled = on;
    }
    fn create_ring(&mut self, _matrix: &[f32]) {}
    fn ring_moved(&mut self) {}
    async fn build_prop(&mut self, key: &str) -> Option<TestProp> {
        let top = if self.part_tops && key.contains('#') {
            [0.0, 0.95, 0.12]
        } else {
            [0.0; 3]
        };
        Some(TestProp {
            key: key.to_string(),
            matrices: vec![0.0; MAX_CHARACTERS * 16],
            top,
            pivot: self.pivots.and_then(|p| p(key)),
            count: 0,
        })
    }
    fn show_prop(&mut self, prop: &mut TestProp, count: usize) {
        prop.count = count;
    }
    async fn file_colour(&mut self, _entry: Option<&str>, _name: &str) -> Option<String> {
        None
    }
    fn camera(&mut self, out: &mut [f32]) -> bool {
        match self.cam {
            Some(c) => {
                for k in 0..5 {
                    out[k] = c[k] as f32;
                }
                true
            }
            None => false,
        }
    }
}

pub(super) type Chars = Characters<RecView>;

/// Characters on a recording view, initialised on the shipped set.
pub(super) fn characters(view: RecView, casts_shadows: bool) -> Chars {
    let mut c = Characters::new(view, assets(), Some(content()), casts_shadows);
    assert!(block_on(c.init(&mut Public::default())));
    c
}
pub(super) fn build(c: &mut Chars, sims: &[SimInfo], objects: &[ObjectPlacement], keep: Keep) {
    block_on(c.build(
        &mut Public::default(),
        World {
            sims,
            objects,
            ..World::default()
        },
        keep,
    ));
}

/// A resident as the tests write them (`SimInfo`), with `look` over the plain tee-and-trousers look.
pub(super) fn sim(id: usize, gender: &str, look: serde_json::Value) -> SimInfo {
    let mut a = serde_json::json!({ "body": "#5F86C9", "skin": "#C08A64", "hair": "#2B2320", "hairStyle": "short", "height": 1, "build": 1, "top": "top.tee", "bottom": "bottom.trousers", "shoes": "shoes.sneakers" });
    a.as_object_mut()
        .unwrap()
        .extend(look.as_object().unwrap().clone());
    serde_json::from_value(serde_json::json!({ "id": id, "name": format!("sim{id}"), "household": 0, "gender": gender, "attractedTo": [], "appearance": a, "traits": [], "perks": [] })).unwrap()
}

/// An object as the tests place them.
pub(super) fn object(
    id: usize,
    def: &str,
    x: f64,
    z: f64,
    rot: f64,
    w: f64,
    d: f64,
) -> ObjectPlacement {
    serde_json::from_value(serde_json::json!({ "id": id, "def": def, "x": x, "z": z, "rot": rot, "w": w, "d": d, "quality": 0, "sellValue": null })).unwrap()
}

/// The tests' snapshot layout: these fields, room for every row, the shipped content's actions and items.
pub(super) fn layout(
    fields: &[SimField],
    ticks_per_second: f64,
    ticks_per_minute: f64,
    drive_scale: f64,
) -> SnapshotLayout {
    let c = content();
    SnapshotLayout {
        capacity: 6.0 + fields.len() as f64 * MAX_CHARACTERS as f64,
        header_len: 6.0,
        sim_stride: fields.len() as f64,
        max_sims: MAX_CHARACTERS as f64,
        ticks_per_second,
        ticks_per_minute,
        drive_scale,
        header: HeaderLayout {
            tick: 0.0,
            day: 1.0,
            minute: 2.0,
            speed: 3.0,
            sim_count: 4.0,
            structure_version: 5.0,
            ..HeaderLayout::default()
        },
        sim: sim_fields(fields),
        actions: c.animations.clone(),
        items: Some(c.items.iter().map(|it| it.id.clone()).collect()),
        ..SnapshotLayout::default()
    }
}
pub(super) const FIELDS: [SimField; 17] = [
    SimField::Id,
    SimField::X,
    SimField::Z,
    SimField::Yaw,
    SimField::Pose,
    SimField::Moving,
    SimField::Social,
    SimField::Outcome,
    SimField::Partner,
    SimField::Anim,
    SimField::Emotion,
    SimField::Role,
    SimField::Away,
    SimField::Object,
    SimField::Action,
    SimField::Mood,
    SimField::Held,
];
/// sim-core's rates (`TICKS_PER_SECOND`, `TICKS_PER_MINUTE`, `DRIVE_SCALE`).
pub(super) fn tick_rates() -> (f64, f64, f64) {
    let src = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sim-core/src/lib.rs"),
    )
    .unwrap();
    let c = |name: &str| -> f64 {
        let at = src
            .find(&format!("const {name}:"))
            .unwrap_or_else(|| panic!("{name}"));
        let line = &src[at..];
        let v = &line[line.find('=').unwrap() + 1..line.find(';').unwrap()];
        v.trim().replace('_', "").parse().unwrap()
    };
    (
        c("TICKS_PER_SECOND"),
        c("TICKS_PER_MINUTE"),
        c("DRIVE_SCALE"),
    )
}

/// One frame: `update` at `now` (ms, the owner's clock too), `in_view` deciding who is drawn.
#[allow(clippy::too_many_arguments)]
pub(super) fn step(
    c: &mut Chars,
    prev: &[f32],
    curr: &[f32],
    alpha: f64,
    layout: &SnapshotLayout,
    now: f64,
    shadows: &mut [f32],
    in_view: &dyn Fn(f64, f64, f64) -> bool,
) {
    c.set_clock_ms(now);
    let frame = ResidentFrame {
        prev,
        curr,
        alpha,
        steps: 1.0,
        layout,
        now,
    };
    c.update(&frame, in_view, shadows, f64::INFINITY, None);
}
pub(super) fn all(_: f64, _: f64, _: f64) -> bool {
    true
}

pub(super) fn base64(text: &str) -> Vec<u8> {
    let val = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        _ => 63,
    } as u32;
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for c in text.bytes().filter(|&c| c != b'=') {
        acc = (acc << 6) | val(c);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    out
}
/// `bytes` in standard base64, as [`base64`] reads it.
fn base64_of(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = c
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= c.len() {
                A[(n >> (18 - 6 * i) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    out
}

fn f32s(text: &str) -> Vec<f32> {
    base64(text)
        .chunks(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect()
}

/// A recorded run of numbers (`{ f32 }`, `{ f64 }` base64, or a plain array).
fn numbers(v: &serde_json::Value) -> Vec<f64> {
    if let Some(a) = v.as_array() {
        return a.iter().map(|x| x.as_f64().unwrap()).collect();
    }
    if let Some(s) = v.get("f32") {
        return f32s(s.as_str().unwrap())
            .into_iter()
            .map(f64::from)
            .collect();
    }
    if let Some(s) = v.get("f64") {
        return base64(s.as_str().unwrap())
            .chunks(8)
            .map(|c| f64::from_le_bytes(c.try_into().unwrap()))
            .collect();
    }
    base64(v["u32"].as_str().unwrap())
        .chunks(4)
        .map(|c| f64::from(u32::from_le_bytes(c.try_into().unwrap())))
        .collect()
}

/// A second user of the set (the faces after the residents) is given the first's: no file fetched, the same clips.
#[test]
fn a_second_user_of_the_set_fetches_nothing_and_shares_its_clips() {
    let first = characters(RecView::default(), false);
    let mut files = Public::default();
    let mut second = Characters::new(RecView::default(), assets(), Some(content()), false);
    assert!(block_on(second.init(&mut files)));
    assert!(files.fetched.is_empty(), "{:?}", files.fetched);
    let (a, b) = (
        &first.set().unwrap().clips.0,
        &second.set().unwrap().clips.0,
    );
    assert!(!a.is_empty() && a.len() == b.len());
    assert!(a.iter().zip(b).all(|((_, x), (_, y))| Rc::ptr_eq(x, y)));
}

/// The matrix maths the residents' code uses (`compose`, `multiply`, `rotation_of`, `bind_y`) against the recorded
/// numbers, number for number (`tests/golden/recorded/residents.json`).
#[test]
fn the_matrix_maths_the_residents_code_uses() {
    const PATH: &str = "crates/client/scene/tests/golden/recorded/residents.json";
    let b: serde_json::Value = serde_json::from_slice(
        &std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../")
                .join(PATH),
        )
        .unwrap(),
    )
    .unwrap();
    let cases = b["cases"].as_u64().unwrap() as usize;
    assert_eq!(cases, 200);
    let c = &b["compose"];
    let [q, t, ride] = ["q", "t", "ride"].map(|k| numbers(&c[k]));
    let (mut composed, mut multiplied, mut rotation, mut heights) =
        (vec![], vec![], vec![], vec![]);
    for n in 0..cases {
        // A placement carried by a ride, composed, multiplied and decomposed (in float32 matrices).
        let mut m = [0f64; 16];
        let f = |v: f64| v;
        crate::math::compose(
            1.0,
            1.0,
            1.0,
            &[
                f(q[n * 4]),
                f(q[n * 4 + 1]),
                f(q[n * 4 + 2]),
                f(q[n * 4 + 3]),
            ],
            f(t[n * 3]),
            f(t[n * 3 + 1]),
            f(t[n * 3 + 2]),
            &mut m,
        );
        let ours: [f32; 16] = m.map(|v| v as f32);
        composed.extend(ours.iter().flat_map(|v| v.to_le_bytes()));
        let r: [f64; 16] = std::array::from_fn(|k| f(ride[n * 16 + k]));
        let mut out = [0f64; 16];
        crate::math::multiply(&ours.map(f64::from), &r, &mut out);
        let ours: [f32; 16] = out.map(|v| v as f32);
        multiplied.extend(ours.iter().flat_map(|v| v.to_le_bytes()));
        let rot = crate::characters::rig::rotation_of(&ours);
        rotation.extend(rot.iter().flat_map(|v| v.to_le_bytes()));
    }
    // A bone's height at rest, from the inverse of its inverse bind matrix.
    let inverse = numbers(&b["bindY"]["inverseBinds"]);
    let mut m = vec![0f32; 32];
    for n in 0..cases {
        for k in 0..16 {
            m[16 + k] = inverse[n * 16 + k] as f32;
        }
        heights.extend(crate::characters::rig::bind_y(&m, 1).to_le_bytes());
    }
    check_golden(
        PATH,
        [
            ("/compose/composed/f32", composed),
            ("/compose/multiplied/f32", multiplied),
            ("/compose/rotation/f64", rotation),
            ("/bindY/heights/f64", heights),
        ]
        .map(|(k, v)| (k, serde_json::json!(to_base64(&v)))),
    );
}

/// The residents test's lot: a station each, in a row.
pub(super) struct Lot {
    stations: Vec<Station>,
    actors: Vec<Actor>,
    pub objects: Vec<ObjectPlacement>,
    pub sims: Vec<SimInfo>,
}
#[derive(Default, Clone)]
struct Station {
    def: Option<&'static str>,
    tag: Option<&'static str>,
    pose: Option<f64>,
    social: Option<f64>,
    script: Vec<(f64, f64, Option<&'static str>)>,
    female: bool,
    stage: Option<&'static str>,
    held: Option<&'static str>,
    walk: bool,
    baby: bool,
    pair: bool,
}
#[derive(Default, Clone)]
struct Actor {
    station: usize,
    x: f64,
    z: f64,
    yaw: f64,
    object: f64,
    partner: f64,
    role: f64,
    front_x: f64,
    front_z: f64,
    baby: bool,
    female: bool,
}

const SKINS: [&str; 4] = ["#C08A64", "#8D5A3B", "#E8C0A0", "#6B4430"];
const HAIRS: [&str; 4] = ["#2B2320", "#7A4A2A", "#C9A15A", "#1A1A1A"];

pub(super) fn lot() -> Lot {
    fn s(f: fn(&mut Station)) -> Station {
        let mut x = Station::default();
        f(&mut x);
        x
    }
    let stations = vec![
        s(
            |x| {
                (x.def, x.tag, x.pose, x.pair) = (Some("bedDouble"), Some("sleep"), Some(2.0), true)
            },
        ),
        s(|x| {
            (x.def, x.script) = (
                Some("bed"),
                vec![(3.0, 0.0, None), (6.0, 2.0, Some("sleep"))],
            )
        }),
        s(|x| {
            (x.def, x.baby, x.female, x.script) = (
                Some("crib"),
                true,
                true,
                vec![
                    (3.0, 0.0, Some("idle")),
                    (15.0, 0.0, Some("cuddle")),
                    (3.0, 0.0, Some("idle")),
                ],
            )
        }),
        s(|x| {
            (x.def, x.script) = (
                Some("diningChair"),
                vec![(2.0, 0.0, None), (8.0, 1.0, Some("eat"))],
            )
        }),
        s(|x| {
            (x.def, x.tag, x.pose, x.stage) =
                (Some("rockingHorse"), Some("play"), Some(1.0), Some("child"))
        }),
        s(|x| {
            (x.def, x.tag, x.pose, x.female) = (Some("sofaThree"), Some("watch"), Some(1.0), true)
        }),
        s(|x| (x.def, x.tag, x.female) = (Some("guitarAcoustic"), Some("music"), true)),
        s(|x| (x.def, x.tag) = (Some("shower"), Some("shower"))),
        s(|x| (x.def, x.tag, x.held) = (Some("counter"), Some("chop"), Some("ingredients"))),
        s(|x| {
            (x.def, x.tag, x.pose, x.female, x.stage) = (
                Some("chaise"),
                Some("relax"),
                Some(1.0),
                true,
                Some("elder"),
            )
        }),
        s(|x| {
            (x.def, x.tag, x.pose, x.female) = (Some("bedDaybed"), Some("relax"), Some(2.0), true)
        }),
        s(|x| x.social = Some(1.0)),
        s(|x| x.social = Some(6.0)),
        s(|x| (x.held, x.walk, x.female) = (Some("mealPlate"), true, true)),
        s(|x| (x.walk, x.stage) = (true, Some("teen"))),
    ];
    let c = content();
    let mut objects = Vec::new();
    let mut actors: Vec<Actor> = Vec::new();
    for (n, s) in stations.iter().enumerate() {
        let cx = (n % 5) as f64 * 3.4 - 6.8;
        let cz = (n / 5) as f64 * 3.4 - 3.4;
        if s.social.is_some() {
            let l = actors.len() as f64;
            actors.push(Actor {
                station: n,
                x: cx,
                z: cz - 0.5,
                yaw: 0.0,
                object: -1.0,
                partner: l + 1.0,
                role: 1.0,
                ..Actor::default()
            });
            actors.push(Actor {
                station: n,
                x: cx,
                z: cz + 0.5,
                yaw: std::f64::consts::PI,
                object: -1.0,
                partner: l,
                role: 2.0,
                female: true,
                ..Actor::default()
            });
        } else if let Some(def_id) = s.def {
            let def = c.object(def_id);
            let (w, d) = def.and_then(|d| d.footprint).unwrap_or((1.0, 1.0));
            let ox = client_base::js::round(cx - w / 2.0);
            let oz = client_base::js::round(cz - d / 2.0);
            let id = objects.len();
            objects.push(object(id, def_id, ox, oz, 0.0, w, d));
            let at = |k: usize| crate::object_motion::slot_place(&objects[id], def, k);
            let (fx, fz) = (ox + ((w - 1.0) / 2.0).floor() + 0.5, oz + d + 0.5);
            let (x, z, yaw) = at(0);
            actors.push(Actor {
                station: n,
                x,
                z,
                yaw,
                object: id as f64,
                partner: -1.0,
                front_x: fx,
                front_z: fz,
                female: s.female,
                ..Actor::default()
            });
            if s.baby {
                actors.push(Actor {
                    station: n,
                    x,
                    z,
                    yaw,
                    object: id as f64,
                    partner: -1.0,
                    front_x: fx,
                    front_z: fz,
                    baby: true,
                    ..Actor::default()
                });
            }
            if s.pair {
                let (x, z, yaw) = at(1);
                actors.push(Actor {
                    station: n,
                    x,
                    z,
                    yaw,
                    object: id as f64,
                    partner: -1.0,
                    front_x: fx,
                    front_z: fz,
                    female: true,
                    ..Actor::default()
                });
            }
        } else {
            actors.push(Actor {
                station: n,
                x: cx,
                z: cz,
                object: -1.0,
                partner: -1.0,
                female: s.female,
                ..Actor::default()
            });
        }
    }
    let sims = actors
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let mut look = serde_json::json!({
                "body": if a.female { "#C9725F" } else { "#5F86C9" },
                "skin": SKINS[i % 4],
                "hair": HAIRS[i % 4],
                "hairStyle": if a.female { "long" } else { "short" },
                "bottom": if a.female { "bottom.skirt" } else { "bottom.trousers" },
            });
            if i % 5 == 3 {
                look["beard"] = true.into();
            }
            if a.baby {
                look["stage"] = "baby".into();
            } else if let Some(st) = stations[a.station].stage {
                look["stage"] = st.into();
            }
            sim(i, if a.female { "female" } else { "male" }, look)
        })
        .collect();
    Lot {
        stations,
        actors,
        objects,
        sims,
    }
}

/// The residents test's snapshot at time `t` (s).
fn write_snapshot(lot: &Lot, layout: &SnapshotLayout, snap: &mut [f32], t: f64) {
    let c = content();
    let k = &layout.sim;
    let actions = &layout.actions;
    let items = layout.items.as_ref().unwrap();
    let set = |snap: &mut [f32], o: f64, f: f64, v: f64| snap[(o + f) as usize] = v as f32;
    snap[layout.header.speed as usize] = if t < 14.0 {
        1.0
    } else if t < 18.0 {
        3.0
    } else {
        1.0
    };
    snap[layout.header.sim_count as usize] = lot.actors.len() as f32;
    let index =
        |list: &[String], s: &str| list.iter().position(|x| x == s).map_or(-1.0, |p| p as f64);
    for (i, a) in lot.actors.iter().enumerate() {
        let s = &lot.stations[a.station];
        let o = layout.header_len + i as f64 * layout.sim_stride;
        let mut pose = s.pose.unwrap_or(0.0);
        let mut tag = s.tag.unwrap_or("");
        if !s.script.is_empty() {
            let total: f64 = s.script.iter().map(|x| x.0).sum();
            let mut r = t % total;
            let stp = s
                .script
                .iter()
                .find(|x| {
                    r -= x.0;
                    r < 0.0
                })
                .unwrap();
            (pose, tag) = (stp.1, stp.2.unwrap_or(""));
        }
        if a.baby {
            (pose, tag) = (2.0, "");
        }
        let standing = pose == 0.0 && a.object >= 0.0 && tag != "shower";
        set(snap, o, k.id, i as f64);
        set(snap, o, k.x, if standing { a.front_x } else { a.x });
        set(snap, o, k.z, if standing { a.front_z } else { a.z });
        set(
            snap,
            o,
            k.yaw,
            if standing {
                std::f64::consts::PI
            } else {
                a.yaw
            },
        );
        set(snap, o, k.pose, pose);
        set(snap, o, k.moving, 0.0);
        if s.walk {
            let u = (t * 0.45) % 2.0;
            set(
                snap,
                o,
                k.z,
                a.z - 0.9 + 1.8 * if u > 1.0 { 2.0 - u } else { u },
            );
            set(
                snap,
                o,
                k.yaw,
                if u > 1.0 { std::f64::consts::PI } else { 0.0 },
            );
            set(snap, o, k.moving, 1.0);
        }
        set(
            snap,
            o,
            k.held.unwrap(),
            s.held.map_or(0.0, |h| index(items, h) + 1.0),
        );
        set(
            snap,
            o,
            k.social,
            if s.social.is_some() { 1.0 } else { 0.0 },
        );
        set(snap, o, k.anim, s.social.unwrap_or(0.0));
        set(
            snap,
            o,
            k.outcome,
            if s.social.is_some() && t > 8.0 {
                1.0
            } else {
                0.0
            },
        );
        set(snap, o, k.partner, a.partner);
        set(snap, o, k.role, a.role);
        set(
            snap,
            o,
            k.emotion,
            ((t / 3.0).floor() + i as f64) % (c.emotions.len() as f64 + 1.0),
        );
        set(snap, o, k.away, 0.0);
        set(
            snap,
            o,
            k.object,
            if !s.script.is_empty() && pose == 0.0 && tag.is_empty() {
                -1.0
            } else {
                a.object
            },
        );
        set(
            snap,
            o,
            k.action,
            if s.social.is_some() {
                index(actions, "talk")
            } else if !tag.is_empty() {
                index(actions, tag)
            } else {
                -1.0
            },
        );
        set(snap, o, k.mood.unwrap(), 0.3 + (i % 5) as f64 * 0.15);
    }
}

/// A rocking horse's ride (`setRide`: `math::compose`, in a float32 matrix).
fn rock(t: f64) -> [f32; 16] {
    let q = crate::math::quat_yaw_pitch_roll(0.0, 0.2 * (t * 3.0).sin(), 0.0)
        .map(|v| f64::from(v as f32));
    let mut m = [0f64; 16];
    crate::math::compose(1.0, 1.0, 1.0, &q, 0.0, 0.03, 0.0, &mut m);
    m.map(|v| v as f32)
}

/// The tables the residents test gives every object (one top 0.75 m up, a box in front).
fn tables(objects: &[ObjectPlacement]) -> HashMap<i64, TableRoom> {
    objects
        .iter()
        .map(|o| {
            (
                o.id as i64,
                TableRoom {
                    host: o.id,
                    top: 0.75,
                    boxes: vec![-0.5, 0.5, 0.7, 0.76, 0.35, 1.1],
                },
            )
        })
        .collect()
}

/// The residents test's script set up: the lot built, its tables, the rocking horse's ride (on the clock `t` holds,
/// s), the sun, the loops, the second resident selected.
fn scripted(view: RecView, t: Rc<Cell<f64>>) -> (Chars, Lot, SnapshotLayout) {
    let lot = lot();
    let layout = layout(&FIELDS, 20.0, 20.0, 1.0);
    let mut c = characters(view, true);
    let ids: Vec<String> = content().emotions.iter().map(|e| e.id.clone()).collect();
    c.set_emotions(&ids);
    build(&mut c, &lot.sims, &lot.objects, Keep::None);
    c.set_tables(tables(&lot.objects));
    let defs: Vec<String> = lot.objects.iter().map(|o| o.def.clone()).collect();
    let tr = t.clone();
    c.set_ride(Some(Box::new(move |id| {
        (defs.get(id as usize).map(String::as_str) == Some("rockingHorse")).then(|| rock(tr.get()))
    })));
    c.set_sun(Some(Box::new(|| Some((-0.45, -0.35)))));
    let tl = t.clone();
    c.set_loop(Some(Box::new(move |_| Some((tl.get() * 0.4) % 1.0))));
    c.select(Some(1));
    (c, lot, layout)
}
use std::cell::Cell;

fn track() -> client_media::visemes::VisemeTrack {
    client_media::visemes::VisemeTrack {
        times: vec![0.0, 0.12, 0.3, 0.45, 0.7, 0.9],
        visemes: vec![10, 11, 13, 1, 4],
        energy: vec![0.4, 0.8, 1.0, 0.6, 0.3],
    }
}

/// Pose data, rows, props and quilts per frame, as recorded (`residents.json`; `BLESS=1` re-records it): the scripted
/// lot (sleeping, a cuddle at the crib, sitting at a table, a ride, talking and hugging, carrying, a guitar, a shower
/// stepped into, walkers, a rebuild) over 24 s.
#[test]
fn pose_data_rows_props_and_quilts_per_frame_as_recorded() {
    let g: serde_json::Value = serde_json::from_slice(
        &std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/residents.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let t = Rc::new(Cell::new(0.0));
    let view = RecView {
        part_tops: true,
        keep_log: true,
        cam: Some([0.0, 6.0, 12.0, 720.0, 0.8]),
        ..RecView::default()
    };
    let (mut c, lot, layout) = scripted(view, t.clone());
    let width = c.width();
    assert_eq!(width as u64, g["width"].as_u64().unwrap());
    let rows = g["rows"].as_u64().unwrap() as usize;
    let per = g["perRow"].as_u64().unwrap() as usize;
    let sums = f32s(g["sums"].as_str().unwrap());
    let frames = g["frames"].as_array().unwrap();
    let cap = layout.capacity as usize;
    let (mut prev, mut curr) = (vec![0f32; cap], vec![0f32; cap]);
    let mut shadows = vec![0f32; MAX_CHARACTERS * 16];
    let step_s = 1.0 / 20.0;
    let mut tick = 0usize;
    write_snapshot(&lot, &layout, &mut prev, 0.0);
    write_snapshot(&lot, &layout, &mut curr, step_s);
    let speaker = lot.actors.iter().position(|a| a.role == 1.0).unwrap();
    c.view_mut().log.clear();
    let mut drawn_gold: Vec<String> = Vec::new();
    // (The recording writes the parts drawn only when they change: null for as before.)
    let mut drawn_was: Option<Vec<String>> = None;
    let mut worst = (0.0f64, String::new());
    let mut full_worst = 0f64;
    let mut bad: Vec<String> = Vec::new();
    let bless = std::env::var_os("BLESS").is_some();
    let (mut out_sums, mut out_frames, mut out_full) =
        (Vec::new(), Vec::new(), serde_json::Map::new());
    for (f, fr) in frames.iter().enumerate() {
        let tt = f as f64 / 30.0;
        t.set(tt);
        while (tick + 1) as f64 * step_s <= tt {
            tick += 1;
            prev.copy_from_slice(&curr);
            write_snapshot(&lot, &layout, &mut curr, (tick + 1) as f64 * step_s);
        }
        let alpha = (tt - tick as f64 * step_s) / step_s;
        let now = 1000.0 + tt * 1000.0;
        c.view_mut().cam = Some([
            (tt * 0.3).sin() * (2.0 + tt),
            1.6 + tt * 0.4,
            (tt * 0.3).cos() * (2.0 + tt),
            720.0,
            0.8,
        ]);
        if f == 60 {
            c.set_speech(speaker, Some(track()), now);
        }
        if f == 450 {
            block_on(c.build_props());
            build(&mut c, &lot.sims, &lot.objects, Keep::Residents);
        }
        step(
            &mut c,
            &prev,
            &curr,
            alpha,
            &layout,
            now,
            &mut shadows,
            &all,
        );
        // The rows' numbers.
        let data = c.data();
        for i in 0..rows {
            let row = &data[i * width * 4..(i + 1) * width * 4];
            let s: f64 = row.iter().map(|&v| f64::from(v)).sum();
            let m: f64 = row.iter().map(|&v| f64::from(v).abs()).sum();
            let h = &c.heads;
            let ours = [
                s,
                m,
                f64::from(h[i * 3]),
                f64::from(h[i * 3 + 1]),
                f64::from(h[i * 3 + 2]),
                f64::from(shadows[i * 16]),
                f64::from(shadows[i * 16 + 12]),
                f64::from(shadows[i * 16 + 13]),
                f64::from(shadows[i * 16 + 14]),
                f64::from(c.visible[i]),
            ];
            out_sums.extend(ours.iter().map(|&v| v as f32));
            for (n, &v) in ours.iter().enumerate() {
                let want = f64::from(sums[(f * rows + i) * per + n]);
                // (The golden's sums are float32: within its rounding, and float noise.)
                let tol = 1e-5 * want.abs().max(1.0);
                let off = (v - want).abs();
                if off > worst.0 {
                    worst = (off, format!("frame {f} row {i} field {n}: {v} vs {want}"));
                }
                if off > tol && bad.len() < 40 {
                    bad.push(format!("frame {f} row {i} field {n}: {v} vs {want}"));
                }
            }
        }
        // Every number of the rows, at some frames.
        if let Some(full) = g["full"].get(f.to_string()) {
            let bytes: Vec<u8> = data[..rows * width * 4]
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .collect();
            out_full.insert(f.to_string(), base64_of(&bytes).into());
            let want = f32s(full.as_str().unwrap());
            for (k, (&v, &w)) in data[..rows * width * 4].iter().zip(&want).enumerate() {
                let (v, w) = (f64::from(v), f64::from(w));
                full_worst = full_worst.max((v - w).abs());
                if (v - w).abs() > 1e-5 * w.abs().max(1.0) && bad.len() < 40 {
                    bad.push(format!(
                        "frame {f} row {} float {}: {v} vs {w}",
                        k / (width * 4),
                        k % (width * 4)
                    ));
                }
            }
        }
        if let Some(d) = fr["drawn"].as_array() {
            drawn_gold = d.iter().map(|x| x.as_str().unwrap().to_string()).collect();
        }
        let mut drawn: Vec<String> = c
            .view()
            .parts
            .iter()
            .filter(|p| p.enabled && p.count > 0)
            .map(|p| {
                format!(
                    "{} {}",
                    p.name,
                    p.ids()
                        .iter()
                        .map(|i| i.to_string())
                        .collect::<Vec<_>>()
                        .join(",")
                )
            })
            .collect();
        drawn.sort();
        if drawn != drawn_gold && bad.len() < 40 {
            let missing: Vec<_> = drawn_gold.iter().filter(|d| !drawn.contains(d)).collect();
            let extra: Vec<_> = drawn.iter().filter(|d| !drawn_gold.contains(d)).collect();
            bad.push(format!(
                "frame {f} drawn: missing {missing:?} extra {extra:?}"
            ));
        }
        let log: Vec<String> = std::mem::take(&mut c.view_mut().log);
        let log_gold: Vec<String> = fr["log"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_str().unwrap().to_string())
            .collect();
        if log != log_gold && bad.len() < 40 {
            bad.push(format!("frame {f} log: {log:?} vs {log_gold:?}"));
        }
        let ring = c.ring();
        for (n, k) in [0, 2, 12, 14].into_iter().enumerate() {
            let want = fr["ring"][n].as_f64().unwrap();
            if (f64::from(ring[k]) - want).abs() > 1e-4 && bad.len() < 40 {
                bad.push(format!("frame {f} ring {k}: {} vs {want}", ring[k]));
            }
        }
        // Quilts: who is covered, and where.
        let covered: Vec<(String, usize, f64, f64, f64)> = c
            .blankets
            .iter()
            .filter(|(_, b)| b.drawn > 0)
            .map(|(k, b)| {
                let s =
                    |a: &[f32], n: usize| a[..n].iter().map(|v| f64::from(*v).abs()).sum::<f64>();
                (
                    format!("simBlanket:{k}"),
                    b.drawn,
                    s(&b.matrices, b.drawn * 16),
                    s(&b.ext, b.drawn * 2),
                    s(&b.tint, b.drawn * 3),
                )
            })
            .collect();
        let covered_gold = fr["covered"].as_array().unwrap();
        let same = covered.len() == covered_gold.len()
            && covered.iter().zip(covered_gold).all(|(a, b)| {
                a.0 == b[0].as_str().unwrap()
                    && a.1 as u64 == b[1].as_u64().unwrap()
                    && [a.2, a.3, a.4].iter().zip(2..5).all(|(v, k)| {
                        (v - b[k].as_f64().unwrap()).abs()
                            <= 1e-3 * b[k].as_f64().unwrap().abs().max(1.0)
                    })
            });
        if !same && bad.len() < 40 {
            bad.push(format!("frame {f} quilts {covered:?} vs {covered_gold:?}"));
        }
        // Props in hand: which, and where.
        let mut held: Vec<(String, f64)> = Vec::new();
        c.props.for_each_built(|p, _| {
            let p = p.prop.borrow();
            if p.count > 0 {
                held.push((
                    p.key.clone(),
                    p.matrices[..rows * 16]
                        .iter()
                        .map(|v| f64::from(*v).abs())
                        .sum(),
                ));
            }
        });
        held.sort_by(|a, b| a.0.cmp(&b.0));
        let held_gold = fr["held"].as_array().unwrap();
        let same = held.len() == held_gold.len()
            && held.iter().zip(held_gold).all(|(a, b)| {
                a.0 == b[0].as_str().unwrap()
                    && (a.1 - b[1].as_f64().unwrap()).abs()
                        <= 1e-3 * b[1].as_f64().unwrap().abs().max(1.0)
            });
        if !same && bad.len() < 40 {
            bad.push(format!("frame {f} held {held:?} vs {held_gold:?}"));
        }
        let mut pulled: Vec<(i64, f64)> = c.pulled.iter().map(|(k, v)| (*k, *v)).collect();
        pulled.sort_by_key(|p| p.0);
        let mut pulled_gold: Vec<(i64, f64)> = fr["pulled"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| (p[0].as_i64().unwrap(), p[1].as_f64().unwrap()))
            .collect();
        pulled_gold.sort_by_key(|p| p.0);
        let same = pulled.len() == pulled_gold.len()
            && pulled
                .iter()
                .zip(&pulled_gold)
                .all(|(a, b)| a.0 == b.0 && (a.1 - b.1).abs() < 1e-6);
        if !same && bad.len() < 40 {
            bad.push(format!("frame {f} pulled {pulled:?} vs {pulled_gold:?}"));
        }
        let ring_at = [0, 2, 12, 14].map(|k| f64::from(ring[k]));
        let drawn_out = (drawn_was.as_ref() != Some(&drawn)).then(|| drawn.clone());
        drawn_was = Some(drawn);
        out_frames.push(serde_json::json!({
            "drawn": drawn_out,
            "log": log,
            "ring": ring_at,
            "covered": covered,
            "held": held,
            "pulled": pulled,
        }));
    }
    eprintln!(
        "worst: {} ({}); every float of the full rows within {full_worst}",
        worst.0, worst.1
    );
    if bless {
        let out = serde_json::json!({
            "width": width,
            "rows": rows,
            "perRow": per,
            "sums": base64_of(&out_sums.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>()),
            "frames": out_frames,
            "full": out_full,
        });
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/residents.json");
        std::fs::write(path, serde_json::to_string(&out).unwrap()).unwrap();
    } else {
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }
    // Quit: no part left drawn, the shadow-only copies with the rest.
    c.clear();
    assert!(c.view().parts.iter().all(|p| !p.enabled));
}

/// FNV-1a over float32 bits.
fn hash(a: &[f32]) -> u32 {
    let mut h: u32 = 2166136261;
    for v in a {
        h = (h ^ v.to_bits()).wrapping_mul(16777619);
    }
    h
}

/// Paused, those left as posed are drawn as when everyone is posed every frame.
#[test]
fn paused_those_left_as_posed_are_drawn_as_when_everyone_is_posed_every_frame() {
    let run = |every_frame: bool| -> (Vec<String>, u32) {
        let game = Rc::new(Cell::new(0.0));
        // (Everyone near, faces large: posed every frame and in full whether `every_frame` or not, but for the pauses.)
        let view = RecView {
            part_tops: true,
            cam: Some([0.0, 6.0, 12.0, 20000.0, 0.8]),
            ..RecView::default()
        };
        let (mut c, lot, layout) = scripted(view, game.clone());
        c.select(None);
        c.set_sun(None);
        c.every_frame = every_frame;
        let cap = layout.capacity as usize;
        let (mut prev, mut curr) = (vec![0f32; cap], vec![0f32; cap]);
        let mut shadows = vec![0f32; MAX_CHARACTERS * 16];
        let step_s = 1.0 / 20.0;
        let mut tick = 0usize;
        write_snapshot(&lot, &layout, &mut prev, 0.0);
        write_snapshot(&lot, &layout, &mut curr, step_s);
        let speaker = lot.actors.iter().position(|a| a.role == 1.0).unwrap();
        let mut frames = Vec::new();
        let mut paused_posed = 0;
        let mut alpha = 0.0;
        let mut now = 0.0;
        for f in 0..450 {
            // Paused three times: a voice line starting in the first, the contact shadows taken away a moment; in the
            // second everyone out of view a moment, then a resident moved; in the third one getting up from bed.
            let paused =
                (60..150).contains(&f) || (200..260).contains(&f) || (422..440).contains(&f);
            if !paused {
                game.set(game.get() + 1.0 / 30.0);
                while (tick + 1) as f64 * step_s <= game.get() {
                    tick += 1;
                    prev.copy_from_slice(&curr);
                    write_snapshot(&lot, &layout, &mut curr, (tick + 1) as f64 * step_s);
                }
                alpha = (game.get() - tick as f64 * step_s) / step_s;
            }
            let sp = layout.header.speed as usize;
            prev[sp] = if paused { 0.0 } else { 1.0 };
            curr[sp] = prev[sp];
            if f == 90 {
                c.set_speech(speaker, Some(track()), now / 1000.0);
            }
            if f == 230 {
                curr[(layout.header_len + 7.0 * layout.sim_stride + layout.sim.x) as usize] += 3.0;
            }
            now = 1000.0 + (f as f64 / 30.0) * 1000.0;
            let a = f as f64 * 0.01;
            c.view_mut().cam = Some([a.sin() * 12.0, 6.0, a.cos() * 12.0, 20000.0, 0.8]);
            c.chosen = 0;
            let hidden = (210..214).contains(&f);
            step(
                &mut c,
                &prev,
                &curr,
                alpha,
                &layout,
                now,
                &mut shadows,
                &|_, _, _| !hidden,
            );
            if (100..110).contains(&f) {
                shadows.fill(0.0);
            }
            if paused {
                paused_posed += c.chosen;
            }
            let mut line = format!(
                "{f} {} {} {}",
                hash(c.data()),
                hash(&shadows),
                hash(&c.heads)
            );
            for (k, b) in &c.blankets {
                line += &format!(
                    " {k} {} {} {}",
                    b.drawn,
                    hash(&b.matrices[..b.drawn * 16]),
                    hash(&b.ext[..b.drawn * 2])
                );
            }
            frames.push(line);
        }
        c.clear();
        (frames, paused_posed)
    };
    let (left, left_posed) = run(false);
    let (all, all_posed) = run(true);
    for (a, b) in left.iter().zip(&all) {
        assert_eq!(a, b);
    }
    // (Most of them left as posed while paused: not those lying down, holding a thing in hand or stepping in.)
    assert!(left_posed * 2 < all_posed, "{left_posed} of {all_posed}");
}
