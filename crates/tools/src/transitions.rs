//! How far a foot on the floor travels while a resident starts or stops walking, measured on the runtime itself (was
//! `tools/characters/transitions.ts`): `client-scene`'s `Characters` pose residents frame by frame from a scripted
//! snapshot over a view that draws nothing (`NoView`), and the pose texture's data is read.
//!
//! The script: on each body at each stage, `PHASES` residents stand a second, walk straight for two seconds and a
//! little more (each a twelfth of a walk cycle longer than the one before) and stand again. A foot is down while its
//! heel (`HEEL` behind the ankle) or its ball is within `DOWN` of its standing height; its travel is the way that point
//! goes over the floor between two frames on which it is down. Measured from just before a start to `SETTLE.0` s after
//! it, and from just before a stop to `SETTLE.1` s after it.

use std::collections::HashMap;
use std::rc::Rc;

use client_base::assets_registry::AssetRegistry;
use client_base::content_index::Content;
use client_base::protocol_build::SimInfo;
use client_base::snapshot_layout::{HeaderLayout, SimField, SnapshotLayout, sim_fields};
use client_base::url::Url;
use client_scene::char_layout::BONE_FLOATS;
use client_scene::characters::blanket::QuiltGeometry;
use client_scene::characters::data::{BodyData, CharacterSet, MorphSet};
use client_scene::characters::residents::{CharacterFiles, Characters, Keep, ResidentFrame, World};
use client_scene::characters::rig::MAX_CHARACTERS;
use client_scene::characters::view::{ResidentProp, ResidentView, RowChange};
use serde_json::Value;

pub const PHASES: usize = 12;
const DOWN: f64 = 0.004;
const HEEL: f64 = 0.05;
const SETTLE: (f64, f64) = (0.5, 0.9);
const PACE: f64 = 1.5;
const FPS: f64 = 60.0;
const INTO_TICK: f64 = 0.4;
const STAND: f64 = 1.0;
const WALK: f64 = 2.0;
const REST: f64 = 1.6;
/// The most a foot on the floor may travel (m) over a start and over a stop.
pub const TRAVEL_LIMIT: (f64, f64) = (0.07, 0.06);
pub const STAGES: [&str; 5] = ["child", "teen", "youngAdult", "adult", "elder"];

#[derive(Clone, Debug)]
pub struct FootTravel {
    pub body: String,
    pub stage: String,
    pub phase: usize,
    pub start: [f64; 2],
    pub stop: [f64; 2],
    pub walk: [f64; 2],
}

pub struct Summary {
    pub body: String,
    pub stage: String,
    /// (mean, max) of the worst foot over the phases.
    pub start: (f64, f64),
    pub stop: (f64, f64),
    pub walk: f64,
}

/// A prop that draws nothing.
pub struct NoProp(Vec<f32>);
impl ResidentProp for NoProp {
    fn matrices(&mut self) -> &mut [f32] {
        &mut self.0
    }
    fn top(&self) -> [f64; 3] {
        [0.0; 3]
    }
    fn failed(&self) -> &[String] {
        &[]
    }
    fn pivot(&self) -> Option<&[f32]> {
        None
    }
}

/// A view that draws nothing; the camera, if any, is where the checks put it.
#[derive(Default)]
pub struct NoView {
    pub width: usize,
    pub cam: Option<[f32; 5]>,
}
impl ResidentView for NoView {
    type Mesh = ();
    type Quilt = ();
    type Prop = NoProp;
    fn init(&mut self, _: &CharacterSet, _: &mut [f32], width: usize, _: usize) {
        self.width = width;
    }
    fn set_morphs(&mut self, _: &MorphSet) {}
    fn upload_poses(&mut self) {}
    fn upload_pose_rows(&mut self, _: usize, _: usize) {}
    fn create_part(&mut self, _: &BodyData, _: &str, _: bool) {}
    fn part_enabled(&mut self, _: &mut (), _: bool) {}
    fn set_part_rows(&mut self, _: &mut (), _: &[f32], _: bool) {}
    fn part_rows(&mut self, _: &mut (), _: &[f32], _: usize, _: RowChange) {}
    fn quilt_material(&mut self, _: f64, _: f64) {}
    fn create_quilt(&mut self, _: &str, _: &QuiltGeometry, _: &[f32], _: &[f32], _: &[f32]) {}
    fn quilt_rows(&mut self, _: &mut (), _: usize, _: bool) {}
    fn quilt_enabled(&mut self, _: &mut (), _: bool) {}
    fn create_ring(&mut self, _: &[f32]) {}
    fn ring_moved(&mut self) {}
    async fn build_prop(&mut self, _: &str) -> Option<NoProp> {
        Some(NoProp(vec![0.0; MAX_CHARACTERS * 16]))
    }
    fn show_prop(&mut self, _: &mut NoProp, _: usize) {}
    fn on_model_file(&mut self, _: Box<dyn FnMut(&str)>) -> usize {
        0
    }
    fn stop_model_file(&mut self, _: usize) {}
    async fn file_colour(&mut self, _: Option<&str>, _: &str) -> Option<String> {
        None
    }
    fn camera(&mut self, out: &mut [f32]) -> bool {
        self.cam.is_some_and(|c| {
            out[..5].copy_from_slice(&c);
            true
        })
    }
}

/// The files under `web/public`, as the page fetches them.
pub struct Public;
impl CharacterFiles for Public {
    async fn fetch(&mut self, url: &str) -> Option<Vec<u8>> {
        let page = Url::parse("http://localhost/", None);
        let path =
            Url::parse(url, page.as_ref()).map_or(url.to_string(), |u| u.pathname().to_string());
        std::fs::read(
            crate::repo_root()
                .join("web/public")
                .join(path.trim_start_matches('/')),
        )
        .ok()
    }
}

/// Runs a future that never waits on anything outside.
pub fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let mut f = std::pin::pin!(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

fn public(path: &str) -> Result<String, String> {
    std::fs::read_to_string(crate::repo_root().join("web/public").join(path))
        .map_err(|e| format!("{path}: {e}"))
}

/// The shipped content and asset registry, as the residents' tests build them.
pub fn world_files() -> Result<(Rc<Content>, Rc<AssetRegistry>), String> {
    use client_base::assets_build::BuildQuery;
    use client_base::assets_types::Manifest;
    fn stack(url: Url, out: &mut Vec<(Url, Manifest)>) -> Result<(), String> {
        let m: Manifest = serde_json::from_str(&public(url.pathname().trim_start_matches('/'))?)
            .map_err(|e| e.to_string())?;
        let packs = m.packs.clone().unwrap_or_default();
        out.push((url.clone(), m));
        for pack in packs {
            stack(Url::parse(&pack, Some(&url)).ok_or("bad pack url")?, out)?;
        }
        Ok(())
    }
    let mut manifests = Vec::new();
    stack(
        Url::parse("http://localhost/assets/manifest.json", None).ok_or("url")?,
        &mut manifests,
    )?;
    let assets = AssetRegistry::from_manifests(
        &BuildQuery::new(None, Url::parse("http://localhost/", None).ok_or("url")?),
        &manifests,
    );
    let content =
        Content::new(client_base::testing::merged_content()).map_err(|e| format!("{e:?}"))?;
    Ok((Rc::new(content), Rc::new(assets)))
}

const FIELDS: [SimField; 17] = [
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

/// The layout the checks' snapshots use: these fields, room for every row, the sim's rates.
pub fn layout(content: &Content) -> SnapshotLayout {
    SnapshotLayout {
        capacity: 6.0 + FIELDS.len() as f64 * MAX_CHARACTERS as f64,
        header_len: 6.0,
        sim_stride: FIELDS.len() as f64,
        max_sims: MAX_CHARACTERS as f64,
        ticks_per_second: f64::from(sim_core::TICKS_PER_SECOND),
        ticks_per_minute: sim_core::TICKS_PER_MINUTE as f64,
        drive_scale: f64::from(sim_core::DRIVE_SCALE),
        header: HeaderLayout {
            tick: 0.0,
            day: 1.0,
            minute: 2.0,
            speed: 3.0,
            sim_count: 4.0,
            structure_version: 5.0,
            ..HeaderLayout::default()
        },
        sim: sim_fields(&FIELDS),
        actions: content.animations.clone(),
        items: Some(content.items.iter().map(|it| it.id.clone()).collect()),
        ..SnapshotLayout::default()
    }
}

/// A resident for the checks: the plain tee-and-trousers look at `stage`.
pub fn sim(id: usize, name: String, gender: &str, stage: &str) -> Result<SimInfo, String> {
    let a = serde_json::json!({ "body": "#5F86C9", "skin": "#C08A64", "hair": "#4A3020", "hairStyle": "short", "eyes": "#4E7BA6", "height": 1, "top": "top.tee", "bottom": "bottom.trousers", "shoes": "shoes.sneakers", "stage": stage, "face": {} });
    serde_json::from_value(serde_json::json!({ "id": id, "name": name, "household": 0, "gender": gender, "attractedTo": [], "appearance": a, "traits": [], "perks": [] })).map_err(|e| e.to_string())
}

/// Every resident's travel, on `bodies` at `stages`.
pub fn measure(bodies: &[String], stages: &[String]) -> Result<Vec<FootTravel>, String> {
    let rig: Value =
        serde_json::from_str(&public("assets/characters/rig.json")?).map_err(|e| e.to_string())?;
    let (content, assets) = world_files()?;
    let who: Vec<(String, String, usize)> = bodies
        .iter()
        .flat_map(|b| {
            stages
                .iter()
                .flat_map(move |s| (0..PHASES).map(move |p| (b.clone(), s.clone(), p)))
        })
        .collect();
    if who.len() > MAX_CHARACTERS {
        return Err(format!(
            "transitions: {} residents (max {MAX_CHARACTERS})",
            who.len()
        ));
    }
    let sims: Vec<SimInfo> = who
        .iter()
        .enumerate()
        .map(|(i, w)| sim(i, format!("{} {} {}", w.0, w.1, w.2), &w.0, &w.1))
        .collect::<Result<_, _>>()?;
    let mut c = Characters::new(
        NoView {
            cam: Some([0.0, 1.6, 6.0, 1080.0, 0.8]),
            ..NoView::default()
        },
        assets,
        Some(content.clone()),
        false,
        true,
    );
    if !block_on(c.init(&mut Public)) {
        return Err("transitions: no character set".into());
    }
    c.every_frame = true;
    block_on(c.build(
        &mut Public,
        World {
            sims: &sims,
            ..World::default()
        },
        Keep::None,
    ));

    let layout = layout(&content);
    let tick = 1.0 / layout.ticks_per_second;
    let cycle = (1.1 * 1.1) / PACE;
    let walk_for =
        |phase: usize| ((WALK + cycle * phase as f64 / PHASES as f64) / tick).round() * tick;
    let k = &layout.sim;
    let snapshot = |snap: &mut [f32], n: f64| {
        let t = n * tick;
        snap[layout.header.speed as usize] = 1.0;
        snap[layout.header.sim_count as usize] = who.len() as f32;
        for (i, w) in who.iter().enumerate() {
            let o = layout.header_len + i as f64 * layout.sim_stride;
            let walked = (t - STAND).max(0.0).min(walk_for(w.2));
            let mut set = |f: f64, v: f64| snap[(o + f) as usize] = v as f32;
            set(k.id, i as f64);
            set(k.x, (i % 24) as f64 * 1.5);
            set(k.z, (i / 24) as f64 * 12.0 + PACE * walked);
            set(k.yaw, 0.0);
            set(k.pose, 0.0);
            set(
                k.moving,
                if t > STAND && t - STAND < walk_for(w.2) {
                    1.0
                } else {
                    0.0
                },
            );
            set(k.partner, -1.0);
            set(k.object, -1.0);
            set(k.action, -1.0);
            set(k.mood.unwrap_or(0.0), 0.8);
        }
    };

    // Each foot's two contact points at rest in its body's frame, the heel and the ball.
    let bones: Vec<&str> = rig["bones"]
        .as_array()
        .ok_or("rig bones")?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let parents: Vec<i64> = rig["parents"]
        .as_array()
        .ok_or("rig parents")?
        .iter()
        .filter_map(Value::as_i64)
        .collect();
    let index = |name: &str| {
        bones
            .iter()
            .position(|b| *b == name)
            .ok_or(format!("no bone {name}"))
    };
    type Foot = (usize, [[f64; 3]; 2]);
    let mut feet: Vec<[Foot; 2]> = vec![];
    for w in &who {
        let b = &rig["bodies"][&w.0];
        let s = if b["stage"].as_str() == Some(w.1.as_str()) {
            b
        } else {
            &b["stages"][&w.1]
        };
        let rest: Vec<f64> = s["restT"]
            .as_array()
            .ok_or("restT")?
            .iter()
            .filter_map(Value::as_f64)
            .collect();
        let pelvis_scale = s["pelvisScale"].as_f64().ok_or("pelvisScale")?;
        let joint = |name: &str| -> Result<[f64; 3], String> {
            let mut at = [0.0; 3];
            let mut j = index(name)? as i64;
            while j >= 0 {
                for (c, a) in at.iter_mut().enumerate() {
                    *a += rest[j as usize * 3 + c];
                }
                j = parents[j as usize];
            }
            Ok(at)
        };
        let one = |side: &str| -> Result<Foot, String> {
            let (ankle, ball) = (
                joint(&format!("foot_{side}"))?,
                joint(&format!("ball_{side}"))?,
            );
            Ok((
                index(&format!("foot_{side}"))?,
                [[ankle[0], ball[1], ankle[2] - HEEL * pelvis_scale], ball],
            ))
        };
        feet.push([one("l")?, one("r")?]);
    }
    let width = c.width();
    let contact = |poses: &[f32], i: usize, side: usize, point: usize| -> [f64; 3] {
        let (bone, points) = &feet[i][side];
        let at = points[point];
        let d = i * width * 4 + bone * BONE_FLOATS;
        std::array::from_fn(|r| {
            f64::from(poses[d + r * 4]) * at[0]
                + f64::from(poses[d + r * 4 + 1]) * at[1]
                + f64::from(poses[d + r * 4 + 2]) * at[2]
                + f64::from(poses[d + r * 4 + 3])
        })
    };

    let cap = layout.capacity as usize;
    let (mut prev, mut curr) = (vec![0f32; cap], vec![0f32; cap]);
    let mut shadows = vec![0f32; MAX_CHARACTERS * 16];
    let mut out: Vec<FootTravel> = who
        .iter()
        .map(|w| FootTravel {
            body: w.0.clone(),
            stage: w.1.clone(),
            phase: w.2,
            start: [0.0; 2],
            stop: [0.0; 2],
            walk: [0.0; 2],
        })
        .collect();
    let seconds = STAND + WALK + cycle + REST;
    let mut last = vec![[[[f64::NAN; 3]; 2]; 2]; who.len()];
    let mut floor = vec![[[f64::INFINITY; 2]; 2]; who.len()];
    let mut n = -1.0f64;
    for f in 0..=(seconds * FPS) as usize {
        let t = f as f64 / FPS + INTO_TICK * tick;
        let at = (t / tick).floor();
        if at != n {
            n = at;
            snapshot(&mut prev, n);
            snapshot(&mut curr, n + 1.0);
        }
        let now = 1000.0 + t * 1000.0;
        c.set_clock_ms(now);
        let frame = ResidentFrame {
            prev: &prev,
            curr: &curr,
            alpha: t / tick - n,
            steps: 1.0,
            layout: &layout,
            now,
        };
        c.update(&frame, &|_, _, _| true, &mut shadows, f64::INFINITY, None);
        let poses = c.data();
        for (i, w) in who.iter().enumerate() {
            let stop_at = STAND + walk_for(w.2);
            for side in 0..2 {
                let p = [contact(poses, i, side, 0), contact(poses, i, side, 1)];
                let (was, low) = (&mut last[i][side], &mut floor[i][side]);
                if t < STAND {
                    for k in 0..2 {
                        low[k] = low[k].min(p[k][1]);
                    }
                } else {
                    let k = usize::from(p[0][1] - low[0] >= p[1][1] - low[1]);
                    if p[k][1] < low[k] + DOWN && was[k][1] < low[k] + DOWN {
                        let way = (p[k][0] - was[k][0]).hypot(p[k][2] - was[k][2]);
                        if t >= STAND - tick && t < STAND + SETTLE.0 {
                            out[i].start[side] += way;
                        } else if t >= stop_at - tick && t < stop_at + SETTLE.1 {
                            out[i].stop[side] += way;
                        } else if (STAND + 1.0..STAND + 2.0).contains(&t) {
                            out[i].walk[side] += way;
                        }
                    }
                }
                *was = p;
            }
        }
    }
    Ok(out)
}

/// The worst foot of each resident (m), per body and stage: the mean and the most over the stride's phases.
pub fn summarise(travel: &[FootTravel]) -> Vec<Summary> {
    let mut order: Vec<String> = vec![];
    let mut groups: HashMap<String, Vec<&FootTravel>> = HashMap::new();
    for t in travel {
        let key = format!("{} {}", t.body, t.stage);
        if !groups.contains_key(&key) {
            order.push(key.clone());
        }
        groups.entry(key).or_default().push(t);
    }
    order
        .iter()
        .map(|k| {
            let g = &groups[k];
            let of = |f: fn(&FootTravel) -> [f64; 2]| {
                let worst: Vec<f64> = g.iter().map(|t| f(t)[0].max(f(t)[1])).collect();
                (
                    worst.iter().sum::<f64>() / worst.len() as f64,
                    worst.iter().copied().fold(0.0, f64::max),
                )
            };
            Summary {
                body: g[0].body.clone(),
                stage: g[0].stage.clone(),
                start: of(|t| t.start),
                stop: of(|t| t.stop),
                walk: g
                    .iter()
                    .map(|t| t.walk[0].max(t.walk[1]))
                    .fold(0.0, f64::max),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_walking_start_and_stop_keep_the_feet_within_the_limits() {
        let s = summarise(&measure(&["male".to_string()], &["youngAdult".to_string()]).unwrap());
        assert_eq!(s.len(), 1);
        assert!(
            s[0].start.1 <= TRAVEL_LIMIT.0 && s[0].stop.1 <= TRAVEL_LIMIT.1,
            "{:?}",
            (s[0].start, s[0].stop)
        );
        assert!(s[0].start.1 > 0.0, "the feet were measured");
    }
}
