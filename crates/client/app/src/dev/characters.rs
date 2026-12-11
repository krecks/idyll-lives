//! The residents' sheets (`/?dev=characters`): residents in a grid, drawn by the game's own
//! `Characters` with stage directions and a synthetic snapshot, to check bodies, faces, hair and clothes without a
//! game. `Spec` is the page's layout from its flags (pure, tested natively); `Sheet` is the residents running on it.
//!
//! Flags: `family`, `stage`, `hair`, `tops`, `skins`, `builds`, `face=moods`, `body=stand|walk`
//! (`moods`, `go`, `stop`, `sway=0`), `faces=all|random|ends` (`per`, `only`), `hairStyle`, `beard`, `clip`, `t`, `view`,
//! `closeup`, `build`, `cols`, `gap`, `hairColor`, `alpha`, `beta`, `radius`, `y`, `camera=game|near`, `ground=0`, `hd=1`,
//! `skin`, `fov`, `manual` (the page stands after its first second: `__dev.advance(s)` steps it).
//! `labels=0` leaves out the names (`labels.rs`: on each neck in a close-up, else at the feet).
//! Not here: `look=classic`, the visemes sheet.

use super::query::Query;
use client_base::household_types::{Appearance, FACE_CHANNELS, HAIR_STYLES, HairStyle};
use client_base::js::Record;
use client_base::lens::{DEFAULT_ORBIT, LENS, RADIUS_LIMITS, WALL_HEIGHT};
use client_base::noise::mulberry32;
use client_base::protocol_build::{SimInfo, SimLook};
use client_base::snapshot_layout::{HeaderLayout, SimField, SnapshotLayout, sim_fields};
use client_render::device::Gpu;
use client_render::lot::{Camera, Lot};
use client_render::residents::{self, View};
use client_scene::characters::expressions::{FRIENDLY, PartialFace, StageDirection, expression_of};
use client_scene::characters::identity::random_face;
use client_scene::characters::residents::{CharacterFiles, Characters, Keep, ResidentFrame, World};
use client_scene::characters::rig::MAX_CHARACTERS;
use client_scene::environment::{Lighting, RGB, XYZ};
use client_worldgen::household::{garment_bottoms, garment_shoes, garment_tops};
use std::rc::Rc;

const STAGES: [&str; 6] = ["baby", "child", "teen", "youngAdult", "adult", "elder"];
const SKINS: [&str; 8] = [
    "#F3D6C2", "#E8C0A0", "#D9A882", "#C08A64", "#A9714B", "#8D5A3B", "#6B4430", "#4A2E22",
];
/// The emotions the faces know (`EXPRESSIONS`' keys), in order: the snapshot's emotion field counts from 1 into them.
pub const EMOTIONS: [&str; 18] = [
    "happy",
    "flirty",
    "confident",
    "focused",
    "inspired",
    "energized",
    "playful",
    "relaxed",
    "embarrassed",
    "sad",
    "tense",
    "uncomfortable",
    "bored",
    "angry",
    "dazed",
    "surprised",
    "tired",
    "disgusted",
];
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
    SimField::Height,
];
const HEADER_LEN: usize = 6;

/// One resident of the sheet: its look, face direction, emotion, and where it stands.
#[derive(Clone)]
pub struct Cell {
    pub label: String,
    pub gender: &'static str,
    pub look: Appearance,
    pub face: Option<PartialFace>,
    /// An index into `EMOTIONS` plus one (`?body=`).
    pub emotion: usize,
    pub x: f64,
    pub z: f64,
    /// Metres the row is lifted (the close-ups' stacked lines).
    pub lift: f64,
}

/// An orbit: alpha, beta, radius, target.
pub type Orbit = (f64, f64, f64, [f64; 3]);

/// The page's layout.
#[derive(Clone)]
pub struct Spec {
    pub cells: Vec<Cell>,
    /// The lawn's width and depth (m), its colour, and whether there is one (`ground=0`: none).
    pub lawn: (f64, f64),
    pub ground: bool,
    pub orbit: Orbit,
    pub fov: f32,
    pub near: f32,
    pub yaw: f64,
    pub clip: Option<String>,
    pub held: Option<f64>,
    pub body: Option<String>,
    pub moods: bool,
    pub manual: bool,
    pub hd: bool,
    pub sway: bool,
    /// `body=walk`: they stand until `go` s, walk until `stop` s.
    pub go: f64,
    pub stop: f64,
    /// The sun's map reaches this far from the middle.
    pub reach: f64,
    /// Each resident's name over the scene (none with `labels=0`).
    pub labels: Vec<super::labels::Label>,
}

fn appearance(gender: &str, q: &Query) -> Appearance {
    let female = gender == "female";
    Appearance {
        body: if female { "#C9725F" } else { "#5F86C9" }.into(),
        skin: "#C08A64".into(),
        hair: q.get("hairColor").unwrap_or("#4A3020").into(),
        hair_style: if female {
            HairStyle::Long
        } else {
            HairStyle::Short
        },
        eyes: Some("#4E7BA6".into()),
        height: 1.0,
        beard: None,
        top: Some("top.tee".into()),
        bottom: Some(
            if female {
                "bottom.skirt"
            } else {
                "bottom.trousers"
            }
            .into(),
        ),
        shoes: Some("shoes.sneakers".into()),
        bottom_color: Some("#33415C".into()),
        shoes_color: None,
        build: None,
        model: None,
        hair_base: None,
        stage: None,
        stage_scale: None,
        stage_head: None,
        stage_stoop: None,
        voice: None,
        // The shared face (a look without one gets a face from its id): a sheet compares one thing at a time.
        face: Some(Record::new()),
    }
}

fn hair_style(name: &str) -> Option<HairStyle> {
    serde_json::from_value(serde_json::Value::String(name.into())).ok()
}

fn hair_name(h: HairStyle) -> String {
    serde_json::to_value(h)
        .ok()
        .and_then(|v| v.as_str().map(String::from))
        .unwrap_or_default()
}

/// A random face as a record in the channels' order.
fn face_record(map: &std::collections::HashMap<String, f64>) -> Record<f64> {
    let mut r = Record::new();
    for c in FACE_CHANNELS {
        if let Some(v) = map.get(c.name()) {
            r.set(c.name(), *v);
        }
    }
    r
}

struct Row(Vec<Pending>);
struct Pending {
    label: String,
    gender: &'static str,
    look: Appearance,
    face: Option<PartialFace>,
    emotion: usize,
}

impl Spec {
    /// The layout `q` asks for; an error when it needs more residents than there are rows.
    pub fn of(q: &Query) -> Result<Spec, String> {
        let families: Vec<&'static str> = match q.get("family") {
            Some("male") => vec!["male"],
            Some("female") => vec!["female"],
            Some(_) | None => vec!["male", "female"],
        };
        let stage_param = q.get("stage").filter(|s| !s.is_empty());
        let life_stage = stage_param.filter(|s| *s != "all");
        let build = q.num("build").filter(|b| *b != 0.0);
        // What every resident of the page has (`common`).
        let make = |g: &str, f: &dyn Fn(&mut Appearance)| -> Appearance {
            let mut a = appearance(g, q);
            if let Some(s) = life_stage {
                a.stage = Some(s.into());
            }
            a.build = build.or(a.build);
            if let Some(h) = q.get("hairStyle").and_then(hair_style) {
                a.hair_style = h;
            }
            if q.has("beard") {
                a.beard = Some(true);
            }
            if let Some(s) = q.get("skin").filter(|s| !s.is_empty()) {
                a.skin = s.into();
            }
            f(&mut a);
            a
        };
        let sheets = ["hair", "tops", "skins", "builds", "face", "faces", "body"]
            .iter()
            .filter(|k| q.has(k))
            .count();
        let body = q.get("body").filter(|b| !b.is_empty()).map(String::from);
        let shown: Vec<String> = q
            .list("moods")
            .unwrap_or_else(|| EMOTIONS.iter().map(|e| e.to_string()).collect());
        let mut rows: Vec<Row> = Vec::new();
        let pending = |label: &str, gender: &'static str, look: Appearance| Pending {
            label: label.into(),
            gender,
            look,
            face: None,
            emotion: 0,
        };
        if sheets == 0 || stage_param == Some("all") {
            for g in &families {
                let stages: Vec<&str> = life_stage.map_or(STAGES.to_vec(), |s| vec![s]);
                rows.push(Row(stages
                    .iter()
                    .map(|s| {
                        pending(
                            &format!("{g} {s}"),
                            g,
                            make(g, &|a| a.stage = Some((*s).into())),
                        )
                    })
                    .collect()));
            }
        }
        for g in &families {
            if let Some(pick) = q.list("hair") {
                let mut styles: Vec<String> = HAIR_STYLES.iter().map(|h| hair_name(*h)).collect();
                if *g == "male" {
                    styles.push("beard".into());
                }
                let all = pick.iter().any(|p| p == "all");
                rows.push(Row(styles
                    .iter()
                    .filter(|h| all || pick.contains(h))
                    .map(|h| {
                        if h == "beard" {
                            pending(
                                h,
                                g,
                                make(g, &|a| {
                                    a.hair_style = HairStyle::Short;
                                    a.beard = Some(true);
                                }),
                            )
                        } else {
                            let style = hair_style(h).unwrap_or(HairStyle::Short);
                            pending(h, g, make(g, &|a| a.hair_style = style))
                        }
                    })
                    .collect()));
            }
            if q.has("tops") {
                let mut ids: Vec<&str> = Vec::new();
                for id in garment_tops(g)
                    .iter()
                    .chain(garment_bottoms(g))
                    .chain(garment_shoes())
                {
                    if !ids.contains(id) {
                        ids.push(id);
                    }
                }
                rows.push(Row(ids
                    .iter()
                    .map(|id| {
                        let look = make(g, &|a| {
                            if id.starts_with("top.") {
                                a.top = Some((*id).into());
                            } else if id.starts_with("bottom.") {
                                a.bottom = Some((*id).into());
                                // Bottoms under a short top, so the waistband shows.
                                a.top = Some(
                                    if *g == "female" {
                                        "top.tank"
                                    } else {
                                        "top.tee"
                                    }
                                    .into(),
                                );
                            } else {
                                a.shoes = Some((*id).into());
                            }
                        });
                        pending(id, g, look)
                    })
                    .collect()));
            }
            if let Some(kind) = q.get("faces") {
                let only: Option<Vec<String>> = if kind == "random" || kind == "ends" {
                    Some(Vec::new())
                } else {
                    q.list("only")
                };
                let channels: Vec<_> = FACE_CHANNELS
                    .iter()
                    .filter(|c| {
                        only.as_ref()
                            .is_none_or(|o| o.iter().any(|n| n == c.name()))
                    })
                    .collect();
                let per = q.num("per").filter(|p| *p >= 1.0).map_or(4, |p| p as usize);
                for chunk in channels.chunks(per) {
                    let mut row = vec![pending("shared", g, make(g, &|_| {}))];
                    for c in chunk {
                        for v in [-1.0, 1.0] {
                            let mut face = Record::new();
                            face.set(c.name(), v);
                            row.push(pending(
                                &format!("{} {}", c.name(), if v < 0.0 { "-1" } else { "+1" }),
                                g,
                                make(g, &|a| a.face = Some(face.clone())),
                            ));
                        }
                    }
                    rows.push(Row(row));
                }
                let glen = g.len() as f64;
                if kind == "ends" {
                    let ends = |label: &str, end: &mut dyn FnMut() -> f64| {
                        let mut face = Record::new();
                        for c in FACE_CHANNELS {
                            face.set(c.name(), end());
                        }
                        pending(label, g, make(g, &|a| a.face = Some(face.clone())))
                    };
                    let mut coin = mulberry32(104729.0 + glen);
                    let mut row = vec![ends("all -1", &mut || -1.0), ends("all +1", &mut || 1.0)];
                    for n in 0..8 {
                        row.push(ends(&format!("ends {}", n + 1), &mut || {
                            if coin.next() < 0.5 { -1.0 } else { 1.0 }
                        }));
                    }
                    rows.push(Row(row));
                } else if only.as_ref().is_none_or(Vec::is_empty) {
                    rows.push(Row((0..8)
                        .map(|n| {
                            let mut rng = mulberry32(7919.0 * f64::from(n + 1) + glen);
                            let face = face_record(&random_face(&mut || rng.next()));
                            pending(
                                &format!("random {}", n + 1),
                                g,
                                make(g, &|a| a.face = Some(face.clone())),
                            )
                        })
                        .collect()));
                }
            }
            if q.has("skins") {
                rows.push(Row(SKINS
                    .iter()
                    .map(|s| pending(s, g, make(g, &|a| a.skin = (*s).into())))
                    .collect()));
            }
            if q.has("builds") {
                rows.push(Row([0.85, 1.0, 1.2]
                    .iter()
                    .map(|b| pending(&format!("build {b}"), g, make(g, &|a| a.build = Some(*b))))
                    .collect()));
            }
            if q.get("face") == Some("moods") {
                let mut row = vec![Pending {
                    face: Some(PartialFace::default()),
                    ..pending("neutral", g, make(g, &|_| {}))
                }];
                for m in EMOTIONS {
                    row.push(Pending {
                        face: expression_of(m),
                        ..pending(m, g, make(g, &|_| {}))
                    });
                }
                row.push(Pending {
                    face: Some(FRIENDLY),
                    ..pending("friendly", g, make(g, &|_| {}))
                });
                // Half (`eyeBlink` 0.5) and full blinks.
                row.push(Pending {
                    face: Some(PartialFace {
                        lid_u: Some(1.0 / 0.9),
                        ..PartialFace::default()
                    }),
                    ..pending("half blink", g, make(g, &|_| {}))
                });
                row.push(Pending {
                    face: Some(PartialFace {
                        mood: Some("asleep"),
                        ..PartialFace::default()
                    }),
                    ..pending("blink", g, make(g, &|_| {}))
                });
                rows.push(Row(row));
            } else if body.is_some() && sheets == 1 {
                let mut row = vec![pending("neutral", g, make(g, &|_| {}))];
                for m in &shown {
                    let at = EMOTIONS.iter().position(|e| e == m).map_or(0, |i| i + 1);
                    row.push(Pending {
                        emotion: at,
                        ..pending(m, g, make(g, &|_| {}))
                    });
                }
                rows.push(Row(row));
            }
        }
        rows.retain(|r| !r.0.is_empty());
        let total: usize = rows.iter().map(|r| r.0.len()).sum();
        if total > MAX_CHARACTERS {
            return Err(format!("{total} residents (max {MAX_CHARACTERS})"));
        }
        let closeup = q.get("closeup") == Some("1");
        let packed = closeup && q.has("faces");
        let widest = rows.iter().map(|r| r.0.len()).max().unwrap_or(1);
        let cols = q
            .num("cols")
            .filter(|c| *c >= 1.0)
            .map_or(widest, |c| c as usize)
            .max(1);
        let gap = q.num("gap").filter(|g| *g != 0.0).unwrap_or(if packed {
            0.32
        } else if closeup {
            0.36
        } else {
            0.9
        });
        // Close-ups stack the lines on raised floors (one head height apart), each lower one nearer the camera.
        let row_gap = if packed {
            0.32
        } else if closeup {
            0.36
        } else {
            2.1
        };
        let mut line_of_row = Vec::new();
        let mut lines = 0;
        for r in &rows {
            line_of_row.push(lines);
            lines += r.0.len().div_ceil(cols);
        }
        let lines = lines.max(1);
        let z_of = |line: usize| {
            if closeup {
                line as f64 * 0.3
            } else {
                -(line as f64 - (lines as f64 - 1.0) / 2.0) * row_gap
            }
        };
        let lift_of = |line: usize| {
            if closeup {
                (lines as f64 - 1.0 - line as f64) * row_gap
            } else {
                0.0
            }
        };
        let mut cells = Vec::new();
        for (r, row) in rows.into_iter().enumerate() {
            let n = row.0.len();
            for (k, p) in row.0.into_iter().enumerate() {
                let col = k % cols;
                let line = line_of_row[r] + k / cols;
                // The camera looks down -z, where +x is on the viewer's left: mirror so rows read left to right.
                let x = -(col as f64 - (cols.min(n) as f64 - 1.0) / 2.0) * gap;
                cells.push(Cell {
                    label: p.label,
                    gender: p.gender,
                    look: p.look,
                    face: p.face,
                    emotion: p.emotion,
                    x,
                    z: z_of(line),
                    lift: lift_of(line),
                });
            }
        }
        // Each name on the neck in a close-up (its line's floor raised), else at the feet, a little in front.
        let labels = match q.get("labels") {
            Some("0") => Vec::new(),
            _ => (cells.iter())
                .map(|c| {
                    let y = match (closeup, packed) {
                        (true, true) if c.gender == "female" => c.lift + 1.4,
                        (true, true) => c.lift + 1.49,
                        (true, false) => c.lift + 1.32,
                        (false, _) => -0.02,
                    };
                    super::labels::Label::tag(c.label.clone(), [c.x, y, c.z + 0.25])
                })
                .collect(),
        };
        let width = cols as f64 * gap + 4.0;
        let depth = lines as f64 * row_gap + 4.0;
        let lines_f = lines as f64;
        let face_y = (if packed && families[0] == "female" {
            1.5
        } else if packed {
            1.6
        } else {
            1.5
        }) + (lines_f - 1.0) * row_gap * 0.5;
        let game_radius = match q.get("camera") {
            Some("game") => DEFAULT_ORBIT.radius,
            Some("near") => RADIUS_LIMITS[0],
            _ => 0.0,
        };
        let radius = q
            .num("radius")
            .filter(|r| *r != 0.0)
            .unwrap_or(if game_radius > 0.0 {
                game_radius
            } else if packed {
                (cols as f64 * gap * 2.05).max((lines_f * row_gap + 0.3) * 3.6)
            } else if closeup {
                (cols as f64 * gap * 1.5).max(lines_f * row_gap * 2.6)
            } else {
                (width * 0.75).max(lines_f * row_gap * 1.3).max(3.0)
            });
        let beta = q.num("beta").unwrap_or(if game_radius > 0.0 {
            DEFAULT_ORBIT.beta
        } else if closeup {
            std::f64::consts::FRAC_PI_2
        } else {
            1.3
        });
        let target_y = if closeup {
            q.num("y").filter(|y| *y != 0.0).unwrap_or(face_y)
        } else {
            0.85
        };
        let fov = q.num("fov").map_or(
            if game_radius > 0.0 {
                LENS.fov as f32
            } else if packed {
                0.3
            } else {
                0.8
            },
            |f| f as f32,
        );
        let view = q.get("view");
        let yaw = match view {
            Some("side") => std::f64::consts::FRAC_PI_2,
            Some("back") => std::f64::consts::PI,
            _ => 0.0,
        };
        Ok(Spec {
            cells,
            lawn: (width, depth),
            ground: q.get("ground") != Some("0"),
            orbit: (
                q.num("alpha").unwrap_or(std::f64::consts::FRAC_PI_2),
                beta,
                radius,
                [0.0, target_y, 0.0],
            ),
            fov,
            near: 0.02,
            yaw,
            clip: q.get("clip").filter(|c| !c.is_empty()).map(String::from),
            held: q.num("t"),
            body,
            moods: q.has("moods"),
            manual: q.has("manual"),
            hd: q.get("hd") == Some("1"),
            sway: q.get("sway") != Some("0"),
            go: q.num("go").unwrap_or(0.0),
            stop: q.num("stop").unwrap_or(f64::INFINITY),
            reach: width.hypot(depth) / 2.0,
            labels,
        })
    }

    /// The gallery's residents for scale (`?scale`): each `(x, z, life stage, female)`, at the idle
    /// facing `yaw`, in the gallery's plain looks (four skins and hair colours in turn), left to the snapshot (no
    /// stage directions); `still`: they stand after their first second.
    pub fn beside(people: &[(f64, f64, &str, bool)], yaw: f64, still: bool) -> Spec {
        const SKIN: [&str; 4] = ["#C08A64", "#8D5A3B", "#E8C0A0", "#6B4430"];
        const HAIR: [&str; 4] = ["#2B2320", "#7A4A2A", "#C9A15A", "#1A1A1A"];
        let cells = (people.iter().enumerate())
            .map(|(i, &(x, z, stage, female))| Cell {
                label: String::new(),
                gender: if female { "female" } else { "male" },
                look: Appearance {
                    body: if female { "#C9725F" } else { "#5F86C9" }.into(),
                    skin: SKIN[i % 4].into(),
                    hair: HAIR[i % 4].into(),
                    hair_style: if female {
                        HairStyle::Long
                    } else {
                        HairStyle::Short
                    },
                    stage: Some(stage.into()),
                    eyes: None,
                    top: None,
                    bottom: None,
                    shoes: None,
                    bottom_color: None,
                    face: None,
                    ..appearance("male", &Query::of(""))
                },
                face: None,
                emotion: 0,
                x,
                z,
                lift: 0.0,
            })
            .collect();
        Spec {
            cells,
            lawn: (0.0, 0.0),
            ground: false,
            orbit: (0.0, 0.0, 1.0, [0.0; 3]),
            fov: 0.8,
            near: 0.1,
            yaw,
            clip: None,
            held: None,
            // (Not "walk": they stand, without stage directions, as the gallery's `Characters` with its snapshot.)
            body: Some("stand".into()),
            moods: false,
            manual: still,
            hd: false,
            sway: true,
            go: 0.0,
            stop: f64::INFINITY,
            reach: 0.0,
            labels: Vec::new(),
        }
    }

    /// The stage's light: sky 0.7, a sun of 3 from `[-0.35, -1, -0.6]`, the environment at 1.
    pub fn lighting() -> Lighting {
        let rgb = |r, g, b| RGB { r, g, b };
        let n = (0.35f64 * 0.35 + 1.0 + 0.6 * 0.6).sqrt();
        Lighting {
            sun_direction: XYZ {
                x: -0.35 / n,
                y: -1.0 / n,
                z: -0.6 / n,
            },
            sun_intensity: 3.0,
            sun_color: rgb(1.0, 0.96, 0.88),
            sky_intensity: 0.7,
            sky_color: rgb(1.0, 1.0, 1.0),
            ground_color: rgb(0.32, 0.36, 0.25),
            env_intensity: 1.0,
            exposure: 1.1,
            night: 0.0,
            sun_up: 1.0,
            lamps: 0.0,
            ..Lighting::default()
        }
    }
}

/// The snapshot layout of the sheet's rows.
fn layout() -> SnapshotLayout {
    SnapshotLayout {
        capacity: (HEADER_LEN + FIELDS.len() * MAX_CHARACTERS) as f64,
        header_len: HEADER_LEN as f64,
        sim_stride: FIELDS.len() as f64,
        max_sims: MAX_CHARACTERS as f64,
        ticks_per_second: client_base::snapshot_layout::TICK_RATES.ticks_per_second,
        ticks_per_minute: client_base::snapshot_layout::TICK_RATES.ticks_per_minute,
        drive_scale: client_base::snapshot_layout::TICK_RATES.drive_scale,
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
        actions: Vec::new(),
        ..SnapshotLayout::default()
    }
}

/// The residents running on a `Spec`.
pub struct Sheet {
    chars: Characters<View>,
    layout: SnapshotLayout,
    snap: Vec<f32>,
    shadows: Vec<f32>,
    cells: Vec<(f64, f64, f64, usize)>,
    walk: bool,
    manual: bool,
    go: f64,
    stop: f64,
    yaw: f64,
    /// The sheet's clock (s).
    clock: f64,
    warmed: bool,
    count: usize,
}

impl Sheet {
    /// The residents of `spec` built (their set loaded through `files`), `view` the renderer's side.
    pub async fn make(
        spec: &Spec,
        chars: Characters<View>,
        files: &mut impl CharacterFiles,
    ) -> Result<Sheet, String> {
        let mut chars = chars;
        chars.swaying = spec.sway;
        if !chars.init(files).await {
            return Err("the residents' set did not load".into());
        }
        let sims: Vec<SimInfo> = spec
            .cells
            .iter()
            .enumerate()
            .map(|(i, c)| SimInfo {
                id: i as f64,
                name: c.label.clone(),
                household: 0.0,
                gender: c.gender.into(),
                attracted_to: Vec::new(),
                appearance: SimLook::Look(Box::new(c.look.clone())),
                traits: Vec::new(),
                perks: Vec::new(),
                gone: None,
                generation: None,
                stage: None,
                outfit: None,
            })
            .collect();
        let close_up: Vec<f64> = if spec.hd {
            sims.iter().map(|s| s.id).collect()
        } else {
            Vec::new()
        };
        if spec.hd {
            for c in &spec.cells {
                chars
                    .close_up(files, c.gender, c.look.stage.as_deref())
                    .await;
            }
        }
        chars.set_emotions(&EMOTIONS.map(String::from));
        let world = World {
            sims: &sims,
            close_up: &close_up,
            ..World::default()
        };
        chars.build(files, world, Keep::None).await;
        chars.directions = spec
            .cells
            .iter()
            .map(|c| {
                // (Body language is off under stage directions: `?body=` leaves the residents to the snapshot.)
                if spec.body.is_some() {
                    return None;
                }
                let mut d = StageDirection {
                    face: c.face.clone(),
                    ..StageDirection::default()
                };
                d.clip.clone_from(&spec.clip);
                if let Some(t) = spec.held {
                    d.still = true;
                    d.time = Some(t);
                    d.clip.get_or_insert_with(|| "idle".into());
                }
                Some(Rc::new(d))
            })
            .collect();
        let layout = layout();
        let cap = layout.capacity as usize;
        let mut sheet = Sheet {
            chars,
            snap: vec![0.0; cap],
            shadows: vec![0.0; MAX_CHARACTERS * 16],
            cells: spec
                .cells
                .iter()
                .map(|c| (c.x, c.z, c.lift, c.emotion))
                .collect(),
            walk: spec.body.as_deref() == Some("walk"),
            manual: spec.manual,
            go: spec.go,
            stop: spec.stop,
            yaw: spec.yaw,
            clock: 0.0,
            warmed: false,
            count: spec.cells.len(),
            layout,
        };
        sheet.fill();
        Ok(sheet)
    }

    /// The rows of the snapshot at the sheet's clock.
    fn fill(&mut self) {
        let (h, k) = (&self.layout.header, &self.layout.sim);
        let s = &mut self.snap;
        s[h.speed as usize] = 1.0;
        s[h.sim_count as usize] = self.count as f32;
        for (i, (x, z, lift, emotion)) in self.cells.iter().enumerate() {
            let o = HEADER_LEN + i * FIELDS.len();
            let mut put = |f: f64, v: f64| s[o + f as usize] = v as f32;
            put(k.id, i as f64);
            put(k.x, *x);
            // Walking towards the camera (+z faces it), from a step back.
            let walked = if self.walk {
                -2.0 + 1.3 * (self.clock.min(self.stop) - self.go).max(0.0)
            } else {
                0.0
            };
            put(k.z, z + walked);
            put(k.yaw, self.yaw);
            for f in [k.pose, k.social, k.outcome, k.anim, k.role, k.away] {
                put(f, 0.0);
            }
            for f in [k.partner, k.object, k.action] {
                put(f, -1.0);
            }
            put(k.mood.expect("a field"), 0.8);
            put(k.emotion, *emotion as f64);
            put(
                k.moving,
                if self.walk && self.clock >= self.go && self.clock < self.stop {
                    1.0
                } else {
                    0.0
                },
            );
            put(k.height.expect("a field"), lift / WALL_HEIGHT);
        }
    }

    /// One step of `dt` seconds: the snapshot and the residents posed.
    fn step(&mut self, dt: f64) {
        self.clock += dt;
        self.fill();
        self.chars.set_clock_ms(self.clock * 1000.0);
        let frame = ResidentFrame {
            prev: &self.snap,
            curr: &self.snap,
            alpha: 0.0,
            steps: 1.0,
            layout: &self.layout,
            now: self.clock * 1000.0,
        };
        self.chars.update(
            &frame,
            &|_, _, _| true,
            &mut self.shadows,
            f64::INFINITY,
            None,
        );
    }

    /// `__dev.advance(seconds)`: that much time in steps of 1/30 s.
    pub fn advance(&mut self, seconds: f64) {
        let mut t = 0.0;
        while t < seconds - 1e-6 {
            self.step(1.0 / 30.0);
            t += 1.0 / 30.0;
        }
    }

    /// The residents' own state (for the page's report).
    pub fn count(&self) -> usize {
        self.count
    }

    /// A frame: the first one runs the page's first second in steps of 1/30 s; later ones go on in real time unless the
    /// page is `manual`. `camera` and the render `height`: where the residents' detail is chosen from. Whether anything
    /// drawn changed.
    pub fn tick(
        &mut self,
        lot: &mut Lot,
        gpu: &Gpu,
        camera: &Camera,
        height: u32,
        dt_ms: f64,
    ) -> bool {
        self.chars.view_mut().camera = Some([
            camera.eye[0],
            camera.eye[1],
            camera.eye[2],
            height as f32,
            camera.fov,
        ]);
        if !self.warmed {
            self.warmed = true;
            self.advance(1.0);
        } else if !self.manual {
            self.step(dt_ms / 1000.0);
        } else {
            return false;
        }
        // (No contact shadows: the pages' stage draws none; the game's renderer does.)
        residents::sync(lot, gpu, &mut self.chars, &[], self.count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(q: &str) -> Spec {
        Spec::of(&Query::of(&format!("http://x/rs/?{q}"))).expect("a layout")
    }

    #[test]
    fn the_shot_pages_fit_the_rows() {
        // The 19 `characters-*` configs of `cargo webbench render` (and the plain one).
        for q in [
            "manual",
            "manual&view=side&labels=0",
            "manual&closeup=1&labels=0",
            "manual&builds=all&closeup=1&labels=0&radius=1.3",
            "manual&builds=all&family=male&closeup=1&gap=0.9&radius=0.75&y=0.84&labels=0",
            "manual&skins=all&closeup=1&labels=0",
            "manual&hair=all&labels=0",
            "manual&tops=all&labels=0",
            "manual&builds=all&labels=0",
            "manual&camera=game&labels=0",
            "manual&camera=near&labels=0",
            "manual&family=male&stage=youngAdult&closeup=1&labels=0&fov=0.46&radius=1.07&skin=%23F3D6C2&hairStyle=none&t=0",
            "manual&face=moods&family=female&cols=6&closeup=1&labels=0",
            "manual&faces=all&family=male&closeup=1&t=0",
            "manual&faces=random&closeup=1&t=0&cols=4",
            "manual&faces=ends&closeup=1&t=0&cols=5",
        ] {
            let s = spec(q);
            assert!(
                !s.cells.is_empty() && s.cells.len() <= MAX_CHARACTERS,
                "{q}: {}",
                s.cells.len()
            );
        }
    }

    #[test]
    fn the_sheets_have_the_ts_counts() {
        // Every stage of both families; all hairstyles (+ the beard for men); eight skins a family; 16 channels x 2 + shared a line of four.
        assert_eq!(spec("manual").cells.len(), 12);
        assert_eq!(spec("manual&hair=all&family=female").cells.len(), 12);
        assert_eq!(spec("manual&hair=all&family=male").cells.len(), 13);
        assert_eq!(spec("manual&skins=all").cells.len(), 16);
        assert_eq!(spec("manual&builds=all").cells.len(), 6);
        assert_eq!(spec("manual&faces=all&family=male").cells.len(), 4 * 9 + 8);
        assert_eq!(spec("manual&faces=random").cells.len(), 16);
        assert_eq!(spec("manual&faces=ends&family=male").cells.len(), 10);
    }

    #[test]
    fn the_cells_stand_in_rows_that_read_left_to_right() {
        let s = spec("manual&skins=all&family=male");
        assert_eq!(s.cells.len(), 8);
        // Left to right on the picture is -x to +x mirrored: the first cell is on the largest x.
        assert!(s.cells[0].x > s.cells[7].x);
        assert!((s.cells.iter().map(|c| c.x).sum::<f64>()).abs() < 1e-9);
    }

    #[test]
    fn each_name_stands_on_its_neck_in_a_close_up_and_at_the_feet_else() {
        let s = spec("manual&faces=all&family=male&closeup=1&t=0");
        assert_eq!(s.labels.len(), s.cells.len());
        let (c, l) = (&s.cells[0], &s.labels[0]);
        assert_eq!(l.text, "shared");
        assert_eq!(l.at, [c.x, c.lift + 1.49, c.z + 0.25]);
        let s = spec("manual");
        assert_eq!(s.labels[0].at[1], -0.02);
        assert!(spec("manual&labels=0").labels.is_empty());
        // The gallery's residents: no labels, left to the snapshot.
        let b = Spec::beside(&[(1.0, 2.0, "adult", true)], 0.5, true);
        assert_eq!(
            (b.cells[0].gender, b.cells[0].look.stage.as_deref()),
            ("female", Some("adult"))
        );
        assert!(b.labels.is_empty() && b.body.is_some() && b.manual);
    }
}
