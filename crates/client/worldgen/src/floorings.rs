//! Floor coverings and path looks by weight: a port of web/src/game/floorings.ts, web/src/game/pathLooks.ts (W0-047).

use std::collections::{HashMap, HashSet};

use crate::housegen_types::weighted;
pub use crate::housegen_types::{FloorWeights, FlooringSpec, PavingSpec};
use crate::town_types::PlannedRoom;
use client_base::js::Record;

/// A floor laid: `w` × `d` tiles from `(x, z)` in one covering (by id), as the town file has them.
#[derive(Clone, Debug, PartialEq)]
pub struct LaidFloor {
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
    pub covering: String,
}

/// The rooms' kinds whose covering must not be the one beside them: the entrance hall's, the living room's.
const APART: [(&str, &str); 1] = [("entry", "living")];

/// The surfaces a garden path or drive is laid in (`pathLooks.ts`).
pub const PATH_LOOKS: [&str; 6] = ["hex", "concrete", "brick", "flagstone", "gravel", "asphalt"];

/// One of `PATH_LOOKS` (`pathLooks.ts`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathLook {
    Hex,
    Concrete,
    Brick,
    Flagstone,
    Gravel,
    Asphalt,
}

/// The front path's and the drive's looks of a house.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PathLooks {
    pub path: PathLook,
    pub drive: PathLook,
}

fn is_look(k: Option<&str>) -> Option<PathLook> {
    match k? {
        "hex" => Some(PathLook::Hex),
        "concrete" => Some(PathLook::Concrete),
        "brick" => Some(PathLook::Brick),
        "flagstone" => Some(PathLook::Flagstone),
        "gravel" => Some(PathLook::Gravel),
        "asphalt" => Some(PathLook::Asphalt),
        _ => None,
    }
}

/// The front path's and the drive's looks of a house of class `cls`, from `rand` (None: the spec doesn't say).
pub fn path_looks(
    spec: Option<&PavingSpec>,
    cls: Option<&str>,
    rand: &mut impl FnMut() -> f64,
) -> Option<PathLooks> {
    let spec = spec?;
    let empty = Record::new();
    let of = |table: &'_ Record<Record<f64>>| -> Record<f64> {
        table
            .get(cls.unwrap_or(""))
            .or_else(|| table.get("default"))
            .unwrap_or(&empty)
            .clone()
    };
    let path = weighted(rand, &of(&spec.path));
    let drives = of(&spec.drive);
    let same = rand() < spec.match_.unwrap_or(0.0)
        && drives
            .get(path.as_deref().unwrap_or(""))
            .copied()
            .unwrap_or(0.0)
            > 0.0;
    let drive = if same {
        path.clone()
    } else {
        weighted(rand, &drives)
    };
    Some(PathLooks {
        path: is_look(path.as_deref())?,
        drive: is_look(drive.as_deref())?,
    })
}

/// A house's floor picker: the covering of a room of `kind` (`below`: in the basement), None to keep the
/// automatic floor. `known`: the coverings the content has (ids missing from it are passed over). The same
/// `rng` draws give the same floors, so a house keeps its floors as long as its town keeps its world code.
pub fn floor_picker<'a>(
    spec: &'a FlooringSpec,
    cls: Option<&'a str>,
    known: &'a HashSet<String>,
    mut rng: impl FnMut() -> f64 + 'a,
) -> impl FnMut(&str, bool) -> Option<String> + 'a {
    let mut chosen: HashMap<String, Option<String>> = HashMap::new();
    let mut bedrooms = 0u32;
    let weights_of = move |kind: &str, below: bool| -> Option<&'a Record<f64>> {
        (if below {
            spec.below.as_ref().and_then(|b| b.get(kind))
        } else {
            None
        })
        .or_else(|| cls.and_then(|c| spec.classes.as_ref()?.get(c)?.get(kind)))
        .or_else(|| spec.rooms.get(kind))
    };
    let draw = move |kind: &str,
                     below: bool,
                     chosen: &HashMap<String, Option<String>>,
                     rng: &mut dyn FnMut() -> f64|
          -> Option<String> {
        let mut weights: Record<f64> = weights_of(kind, below).cloned().unwrap_or_default();
        let ids: Vec<String> = weights.entries().map(|(k, _)| k.to_string()).collect();
        for id in ids {
            if !known.contains(&id) {
                weights.remove(&id);
            }
        }
        // Kept apart from a kind already chosen (else that one is drawn again away from it).
        for (a, b) in APART {
            let other = if kind == a {
                Some(b)
            } else if kind == b {
                Some(a)
            } else {
                None
            };
            let theirs = other.and_then(|o| chosen.get(o)).and_then(|t| t.as_deref());
            if let Some(t) = theirs
                && !t.is_empty()
                && weights.len() > 1
            {
                weights.remove(t);
            }
        }
        weighted(&mut || rng(), &weights)
    };
    move |kind, below| {
        let key = if below {
            format!("below:{kind}")
        } else {
            kind.to_string()
        };
        if kind == "bedroom" {
            let before = bedrooms;
            bedrooms += 1;
            if before > 0 && rng() < spec.own_bedroom.unwrap_or(0.0) {
                return draw(kind, below, &chosen, &mut rng);
            }
        }
        if !chosen.contains_key(&key) {
            let v = draw(kind, below, &chosen, &mut rng);
            chosen.insert(key.clone(), v);
        }
        chosen[&key].clone()
    }
}

/// The floors of a storey's rooms, as a picker lays them (`below`: a basement's).
pub fn laid_floors(
    rooms: Option<&[PlannedRoom]>,
    pick: &mut impl FnMut(&str, bool) -> Option<String>,
    below: bool,
) -> Vec<LaidFloor> {
    let mut out = Vec::new();
    // The entrance hall before the rest, so the living room keeps away from it whichever comes first in the plan.
    let mut order: Vec<&PlannedRoom> = rooms.unwrap_or(&[]).iter().collect();
    order.sort_by_key(|r| std::cmp::Reverse(r.kind == "entry"));
    for r in order {
        let covering = if r.w > 0.0 && r.d > 0.0 {
            pick(&r.kind, below)
        } else {
            None
        };
        if let Some(covering) = covering {
            out.push(LaidFloor {
                x: r.x,
                z: r.z,
                w: r.w,
                d: r.d,
                covering,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::testing;

    const FLOOR_FINISHES: [&str; 17] = [
        "wood",
        "whitewash",
        "tile",
        "carpet",
        "stone",
        "parquet",
        "checker",
        "hex",
        "terrazzo",
        "marble",
        "cork",
        "lino",
        "concrete",
        "pavers",
        "encaustic",
        "sisal",
        "laminate",
    ];

    fn coverings() -> Vec<(String, String)> {
        let content: serde_json::Value = serde_json::from_str(testing::merged_content()).unwrap();
        content["floorCoverings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| {
                (
                    c["id"].as_str().unwrap().to_string(),
                    c["finish"].as_str().unwrap().to_string(),
                )
            })
            .collect()
    }

    #[test]
    fn the_content_has_a_covering_of_every_finish() {
        let finishes: HashSet<String> = coverings().into_iter().map(|c| c.1).collect();
        for f in FLOOR_FINISHES {
            assert!(finishes.contains(f), "{f}");
        }
    }

    #[test]
    fn every_covering_the_floorings_name_is_one_the_content_has() {
        let ids: HashSet<String> = coverings().into_iter().map(|c| c.0).collect();
        let cfg: crate::housegen_types::HouseGenConfig =
            serde_json::from_str(&testing::public_file("content/housegen.json")).unwrap();
        let spec = cfg.floorings.unwrap();
        let mut by_kind: Vec<&Record<f64>> = spec.rooms.entries().map(|e| e.1).collect();
        if let Some(b) = &spec.below {
            by_kind.extend(b.entries().map(|e| e.1));
        }
        if let Some(c) = &spec.classes {
            for (_, kinds) in c.entries() {
                by_kind.extend(kinds.entries().map(|e| e.1));
            }
        }
        let missing: Vec<&str> = by_kind
            .iter()
            .flat_map(|w| w.entries().map(|e| e.0))
            .filter(|id| !ids.contains(*id))
            .collect();
        assert!(missing.is_empty(), "{missing:?}");
    }

    fn housegen() -> crate::housegen_types::HouseGenConfig {
        serde_json::from_str(&testing::public_file("content/housegen.json")).unwrap()
    }

    fn ids() -> HashSet<String> {
        coverings().into_iter().map(|c| c.0).collect()
    }

    fn rooms(list: &[(&str, f64, f64, f64, f64)]) -> Vec<PlannedRoom> {
        list.iter()
            .map(|&(kind, x, z, w, d)| PlannedRoom {
                kind: kind.into(),
                x,
                z,
                w,
                d,
            })
            .collect()
    }

    #[test]
    fn the_entrance_hall_is_never_laid_like_the_living_room_nor_in_wood() {
        let (cfg, ids) = (housegen(), ids());
        let spec = cfg.floorings.as_ref().unwrap();
        let finish: HashMap<String, String> = coverings().into_iter().collect();
        let classes: Vec<Option<&str>> = std::iter::once(None)
            .chain(cfg.classes.entries().map(|(_, c)| Some(c.label.as_str())))
            .collect();
        for cls in classes {
            for seed in 1..=300 {
                let mut r = client_base::noise::mulberry32(seed as f64);
                let mut pick = floor_picker(spec, cls, &ids, move || r.next());
                // Whichever is asked first.
                let (entry, living) = if seed % 2 == 1 {
                    let e = pick("entry", false);
                    (e, pick("living", false))
                } else {
                    let l = pick("living", false);
                    (pick("entry", false), l)
                };
                let entry = entry.expect("an entry covering");
                assert_ne!(Some(&entry), living.as_ref());
                assert!(
                    !["wood", "whitewash", "parquet", "laminate"]
                        .contains(&finish[&entry].as_str())
                );
            }
        }
    }

    #[test]
    fn a_house_lays_one_covering_a_kind_the_entrance_hall_first() {
        let (cfg, ids) = (housegen(), ids());
        let mut r = client_base::noise::mulberry32(7.0);
        let mut pick = floor_picker(
            cfg.floorings.as_ref().unwrap(),
            Some("villa"),
            &ids,
            move || r.next(),
        );
        let list = rooms(&[
            ("living", 0.0, 0.0, 4.0, 4.0),
            ("bathroom", 4.0, 0.0, 2.0, 2.0),
            ("entry", 4.0, 2.0, 2.0, 2.0),
            ("bathroom", 6.0, 0.0, 2.0, 2.0),
            ("stockroom", 6.0, 2.0, 2.0, 2.0),
        ]);
        let laid = laid_floors(Some(&list), &mut pick, false);
        assert_eq!(
            laid.iter().map(|f| f.x * 10.0 + f.z).collect::<Vec<_>>(),
            vec![42.0, 0.0, 40.0, 60.0]
        );
        assert_eq!(laid[2].covering, laid[3].covering);
    }

    // paving.test.ts: "each house's path and drive are drawn by its class, the drive now and then laid as the path".
    #[test]
    fn each_houses_path_and_drive_are_drawn_by_its_class() {
        let spec: PavingSpec = serde_json::from_str(
            r#"{ "match": 0.5, "path": { "default": { "concrete": 1 }, "cottage": { "flagstone": 1, "gravel": 1 } }, "drive": { "default": { "asphalt": 1 }, "cottage": { "gravel": 1, "concrete": 1 } } }"#,
        )
        .unwrap();
        let mut r = client_base::noise::mulberry32(7.0);
        let mut rand = || r.next();
        let mut seen = HashSet::new();
        for _ in 0..200 {
            let looks = path_looks(Some(&spec), Some("cottage"), &mut rand).unwrap();
            assert!([PathLook::Flagstone, PathLook::Gravel].contains(&looks.path));
            assert!([PathLook::Gravel, PathLook::Concrete].contains(&looks.drive));
            seen.insert((looks.path as u8, looks.drive as u8));
        }
        // Every pair a cottage may have, a flagstone path with a gravel drive and a gravel one with gravel.
        assert_eq!(seen.len(), 4);
        assert_eq!(
            path_looks(Some(&spec), Some("villa"), &mut rand),
            Some(PathLooks {
                path: PathLook::Concrete,
                drive: PathLook::Asphalt
            })
        );
        assert_eq!(path_looks(None, Some("villa"), &mut rand), None);
    }

    /// `floor_picker`, `laid_floors` and `path_looks` on 3 seeds against `goldens/floorings.json` (from `bun` on the TS).
    #[test]
    fn bun_goldens() {
        #[derive(serde::Deserialize)]
        struct Laid {
            x: f64,
            z: f64,
            w: f64,
            d: f64,
            covering: String,
        }
        #[derive(serde::Deserialize)]
        struct Looks {
            path: String,
            drive: String,
        }
        #[derive(serde::Deserialize)]
        struct G {
            kinds: Vec<String>,
            rooms: Vec<PlannedRoom>,
            picker: Record<Vec<Option<String>>>,
            laid: Record<[Vec<Laid>; 3]>,
            looks: Record<Vec<Option<Looks>>>,
        }
        let g: G = serde_json::from_str(include_str!("../goldens/floorings.json")).unwrap();
        let (cfg, ids) = (housegen(), ids());
        let spec = cfg.floorings.as_ref().unwrap();
        let cls_of = |c: &str| {
            if c == "none" {
                None
            } else {
                Some(c.to_string())
            }
        };
        for (key, want) in g.picker.entries() {
            let (seed, cls) = key.split_once(':').unwrap();
            let cls = cls_of(cls);
            let mut r = client_base::noise::mulberry32(seed.parse().unwrap());
            let mut pick = floor_picker(spec, cls.as_deref(), &ids, move || r.next());
            let mut got: Vec<Option<String>> = g.kinds.iter().map(|k| pick(k, false)).collect();
            got.extend([
                pick("hall", true),
                pick("games", true),
                pick("living", true),
            ]);
            assert_eq!(&got, want, "{key}");
        }
        for (key, want) in g.laid.entries() {
            let (seed, cls) = key.split_once(':').unwrap();
            let cls = cls_of(cls);
            let mut r = client_base::noise::mulberry32(seed.parse().unwrap());
            let mut pick = floor_picker(spec, cls.as_deref(), &ids, move || r.next());
            let got = [
                laid_floors(Some(&g.rooms), &mut pick, false),
                laid_floors(Some(&g.rooms), &mut pick, true),
                laid_floors(None, &mut pick, false),
            ];
            for (got, want) in got.iter().zip(want) {
                let want: Vec<LaidFloor> = want
                    .iter()
                    .map(|f| LaidFloor {
                        x: f.x,
                        z: f.z,
                        w: f.w,
                        d: f.d,
                        covering: f.covering.clone(),
                    })
                    .collect();
                assert_eq!(got, &want, "{key}");
            }
        }
        let name = |l: PathLook| PATH_LOOKS[l as usize].to_string();
        for (key, want) in g.looks.entries() {
            let (seed, cls) = key.split_once(':').unwrap();
            let cls = cls_of(cls);
            let mut r = client_base::noise::mulberry32(seed.parse().unwrap());
            let mut rand = || r.next();
            for w in want {
                let got = path_looks(cfg.paving.as_ref(), cls.as_deref(), &mut rand)
                    .map(|l| (name(l.path), name(l.drive)));
                assert_eq!(
                    got,
                    w.as_ref().map(|l| (l.path.clone(), l.drive.clone())),
                    "{key}"
                );
            }
        }
    }

    // not ported: floorings "the town lays its homes floors..." and "the homes about the town use the new floors" need generateWorld/layoutTown
}
