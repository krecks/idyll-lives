//! Bench and diag URL flags: a port of web/src/debug/benchFlags.ts (W0-119).
//!
//! Everything reads a query string argument (`"?bench=orbit&secs=5"`, the leading `?` optional)
//! instead of `location.search`; the TS module-level constants `BENCH`, `WORLD_FLAG` and
//! `CODE_FLAG` are the functions `bench`, `world_flag` and `code_flag`.

use client_base::js;
use client_base::lens::TOWN_MAX;
use client_base::resolution::is_resolution;
use client_worldgen::world_options::{PartialWorldOptions, parse_options};

/// The camera paths of a benchmark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BenchCamera {
    Orbit,
    Wide,
    Build,
    Dusk,
    Mirror,
    MirrorStill,
    Roam,
    Street,
    Town,
    Over,
    Zoom,
}

/// The diag names (`?diag=…`), in the TS order.
pub const BENCH_DIAGS: [&str; 32] = [
    "noshadows",
    "noaa",
    "nonature",
    "nowoods",
    "nofarwoods",
    "noflowers",
    "nograss",
    "nolamps",
    "nomirrors",
    "noglass",
    "nonight",
    "noao",
    "noclouds",
    "nolayers",
    "noflow",
    "freeze",
    "albedo",
    "normals",
    "nosims",
    "linear",
    "shaders",
    "notown",
    "notownwoods",
    "noimpostors",
    "notownground",
    "notownbuildings",
    "wholeshadows",
    "nowarm",
    "nobloom",
    "nocars",
    "nosignals",
    "nobirds",
];

/// One of `BENCH_DIAGS`.
pub type BenchDiag = &'static str;

/// `?quality=`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BenchQuality {
    Low,
    Medium,
    High,
}

/// The resolution of a run: `auto` (the player's setting) or one of 720, 1080, 1440, 2160.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BenchRes {
    Auto,
    Res(f64),
}

/// What the town view is held over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BenchOver {
    Centre,
    Home,
}

/// `walls=up|cutaway|down`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BenchWalls {
    Up,
    Cutaway,
    Down,
}

/// The orbit's overrides.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BenchOrbit {
    pub radius: Option<f64>,
    pub beta: Option<f64>,
    pub tx: f64,
    pub tz: f64,
    pub town: bool,
}

/// The rendering benchmark's URL flags.
#[derive(Clone, Debug, PartialEq)]
pub struct BenchFlags {
    /// `public/bench/<scene>.json.gz`.
    pub scene: String,
    /// The scene's town laid out `tile × tile` times; 1: as it is.
    pub tile: f64,
    /// A real Big world in this place for the renderer; None: the scene's town.
    pub big: Option<String>,
    /// That world's options.
    pub options: PartialWorldOptions,
    /// `?quality=`.
    pub quality: Option<BenchQuality>,
    /// `?hour=`: the lighting held at that hour; None: the game's clock.
    pub hour: Option<f64>,
    pub cam: BenchCamera,
    /// Resolution: 720, 1080, 1440 or 2160, or `auto`; `1` is 2160.
    pub res: BenchRes,
    /// Seconds measured, after `warmup` seconds of the same camera path.
    pub secs: f64,
    pub warmup: f64,
    /// Frames per second at most (0: every frame).
    pub cap: f64,
    /// Game speed while measured (0 paused).
    pub speed: f64,
    /// The game's interface shown.
    pub hud: bool,
    /// The benchmark's summary shown over the game when it is done.
    pub summary: bool,
    /// GPU time measured.
    pub gpu: bool,
    /// With `freeze`: the camera path at this moment (s), held.
    pub at: f64,
    pub hold: bool,
    /// The orbit's radius and angle, its target moved, and `townCentre`.
    pub orbit: BenchOrbit,
    /// `cam=over`: what the town view is held over.
    pub over: BenchOver,
    /// The walls held that way; None: the game's own.
    pub walls: Option<BenchWalls>,
    /// Diag names, in `BENCH_DIAGS` order.
    pub diag: Vec<BenchDiag>,
    /// Free text kept with the result.
    pub label: String,
}

/// `URLSearchParams`: the pairs of a query string, in order.
struct Params(Vec<(String, String)>);

fn decode(s: &str) -> String {
    let src = s.replace('+', " ");
    let b = src.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = std::str::from_utf8(&b[i + 1..i + 3]).ok();
            if let Some(v) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl Params {
    fn new(search: &str) -> Params {
        let q = search.strip_prefix('?').unwrap_or(search);
        let q = q.split('#').next().unwrap_or("");
        Params(
            q.split('&')
                .filter(|p| !p.is_empty())
                .map(|p| match p.split_once('=') {
                    Some((k, v)) => (decode(k), decode(v)),
                    None => (decode(p), String::new()),
                })
                .collect(),
        )
    }
    fn get(&self, key: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
    fn has(&self, key: &str) -> bool {
        self.get(key).is_some()
    }
    /// `Number(params.get(key))`: null is 0.
    fn number(&self, key: &str) -> f64 {
        self.get(key).map_or(0.0, js::to_number)
    }
}

fn diag_of(params: &Params) -> Vec<BenchDiag> {
    let names: Vec<&str> = params
        .get("diag")
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .collect();
    BENCH_DIAGS
        .iter()
        .copied()
        .filter(|d| names.contains(d))
        .collect()
}

/// `?diag=…`: features left out (unknown names are ignored).
pub fn bench_diag(search: &str) -> Vec<BenchDiag> {
    diag_of(&Params::new(search))
}

fn num(params: &Params, key: &str, fallback: f64, min: f64, max: f64) -> f64 {
    let v = params.number(key);
    if params.has(key) && v.is_finite() {
        max.min(min.max(v))
    } else {
        fallback
    }
}

fn parse(params: &Params) -> Option<BenchFlags> {
    let scene = params.get("bench")?;
    if scene.is_empty()
        || !scene
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
    {
        return None;
    }
    let diag = diag_of(params);
    let camera = match params.get("cam") {
        Some("wide") => BenchCamera::Wide,
        Some("build") => BenchCamera::Build,
        Some("dusk") => BenchCamera::Dusk,
        Some("mirror") => BenchCamera::Mirror,
        Some("mirror-still") => BenchCamera::MirrorStill,
        Some("roam") => BenchCamera::Roam,
        Some("street") => BenchCamera::Street,
        Some("town") => BenchCamera::Town,
        Some("over") => BenchCamera::Over,
        Some("zoom") => BenchCamera::Zoom,
        _ => BenchCamera::Orbit,
    };
    let frozen = diag.contains(&"freeze");
    let res = match params.get("res") {
        None | Some("auto") => BenchRes::Auto,
        Some("1") => BenchRes::Res(2160.0),
        Some(r) => {
            let n = js::to_number(r);
            if is_resolution(n) {
                BenchRes::Res(n)
            } else {
                BenchRes::Auto
            }
        }
    };
    let hud = params.get("hud");
    let hour = params.number("hour");
    Some(BenchFlags {
        scene: scene.to_string(),
        tile: num(params, "tile", 1.0, 1.0, 6.0),
        big: if scene == "bigworld" {
            Some(params.get("big").unwrap_or("country").to_string())
        } else {
            params.get("big").map(str::to_string)
        },
        options: parse_options(params.get("options"), None),
        quality: match params.get("quality") {
            Some("low") => Some(BenchQuality::Low),
            Some("medium") => Some(BenchQuality::Medium),
            Some("high") => Some(BenchQuality::High),
            _ => None,
        },
        hour: if params.has("hour") && hour.is_finite() {
            Some(hour)
        } else {
            None
        },
        cam: camera,
        res,
        secs: num(params, "secs", 20.0, 0.0, 600.0),
        warmup: num(params, "warmup", 5.0, 0.0, 120.0),
        cap: num(params, "cap", 0.0, 0.0, 1000.0),
        // Build mode and the paused still view stand still; the dusk run hurries through the evening; a frozen picture
        // doesn't move.
        speed: if frozen || camera == BenchCamera::Build || camera == BenchCamera::MirrorStill {
            0.0
        } else {
            num(
                params,
                "speed",
                if camera == BenchCamera::Dusk {
                    3.0
                } else {
                    1.0
                },
                0.0,
                4.0,
            )
        },
        hud: hud != Some("0"),
        summary: hud != Some("0") && hud != Some("game"),
        gpu: params.get("gpu") != Some("0"),
        at: num(params, "at", 0.0, 0.0, 3600.0),
        hold: params.get("hold") == Some("1"),
        // (The radius out to the town view's farthest: `cam=over&radius=900`.)
        orbit: BenchOrbit {
            radius: params
                .has("radius")
                .then(|| num(params, "radius", 24.0, 2.0, TOWN_MAX)),
            beta: params
                .has("beta")
                .then(|| num(params, "beta", 0.9, 0.1, 1.5)),
            tx: num(params, "tx", 0.0, -200.0, 200.0),
            tz: num(params, "tz", 0.0, -200.0, 200.0),
            town: params.get("townCentre") == Some("1"),
        },
        over: if params.get("over") == Some("centre") {
            BenchOver::Centre
        } else {
            BenchOver::Home
        },
        walls: match params.get("walls") {
            Some("up") => Some(BenchWalls::Up),
            Some("cutaway") => Some(BenchWalls::Cutaway),
            Some("down") => Some(BenchWalls::Down),
            _ => None,
        },
        diag,
        label: params.get("label").unwrap_or("").to_string(),
    })
}

/// The benchmark asked for in the URL, or None (a normal game).
pub fn bench(search: &str) -> Option<BenchFlags> {
    parse(&Params::new(search))
}

/// `?world=<place>`: the place step 1 makes its first world in, with `?options=`; None: the countryside.
#[derive(Clone, Debug, PartialEq)]
pub struct WorldFlag {
    pub kind: String,
    pub options: PartialWorldOptions,
}

/// `WORLD_FLAG`.
pub fn world_flag(search: &str) -> Option<WorldFlag> {
    let params = Params::new(search);
    params.has("world").then(|| WorldFlag {
        kind: params.get("world").unwrap_or("").to_string(),
        options: parse_options(params.get("options"), None),
    })
}

/// `?code=`: the world's code step 1 of a new game opens with, as written; None: none (`CODE_FLAG`).
pub fn code_flag(search: &str) -> Option<String> {
    Params::new(search).get("code").map(str::to_string)
}

/// `?random=<n>`: the seed of New game's dice, drawn as the tools seed the TS page's `Math.random` (`seeded`): a tool
/// makes the same world twice. Not `?seed=`: that is the simulation's own dice. None: the browser's.
pub fn random_flag(search: &str) -> Option<u32> {
    Params::new(search).get("random")?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_seed() {
        assert_eq!(random_flag("?code=x&random=7"), Some(7));
        assert_eq!(random_flag("?random=x"), None);
        assert_eq!(random_flag("?seed=7"), None);
    }

    #[test]
    fn no_bench_is_a_normal_game() {
        assert_eq!(bench(""), None);
        assert_eq!(bench("?bench="), None);
        assert_eq!(bench("?bench=a%20b"), None);
    }

    #[test]
    fn defaults() {
        let b = bench("?bench=orbit").unwrap();
        assert_eq!(b.scene, "orbit");
        assert_eq!(
            (b.tile, b.secs, b.warmup, b.cap, b.speed, b.at),
            (1.0, 20.0, 5.0, 0.0, 1.0, 0.0)
        );
        assert_eq!(b.cam, BenchCamera::Orbit);
        assert_eq!(b.res, BenchRes::Auto);
        assert!(b.hud && b.summary && b.gpu && !b.hold);
        assert_eq!(b.big, None);
        assert_eq!(b.over, BenchOver::Home);
        assert_eq!(b.walls, None);
        assert_eq!(b.orbit.radius, None);
        assert_eq!(b.label, "");
    }

    #[test]
    fn flags_clamp_and_parse() {
        let b = bench("bench=bigworld&cam=dusk&secs=9999&tile=0&res=1&hud=game&radius=5000&diag=freeze,bogus,noaa").unwrap();
        assert_eq!(b.big.as_deref(), Some("country"));
        assert_eq!(b.secs, 600.0);
        assert_eq!(b.tile, 1.0);
        assert_eq!(b.res, BenchRes::Res(2160.0));
        assert!(b.hud && !b.summary);
        assert_eq!(b.orbit.radius, Some(900.0));
        assert_eq!(b.diag, vec!["noaa", "freeze"]);
        assert_eq!(b.speed, 0.0);
        assert_eq!(bench("?bench=x&cam=dusk").unwrap().speed, 3.0);
        assert_eq!(
            bench("?bench=x&cam=mirror-still&speed=2").unwrap().speed,
            0.0
        );
        assert_eq!(
            bench("?bench=x&res=1440").unwrap().res,
            BenchRes::Res(1440.0)
        );
        assert_eq!(bench("?bench=x&res=999").unwrap().res, BenchRes::Auto);
        assert_eq!(bench("?bench=x&hour=abc").unwrap().hour, None);
        assert_eq!(bench("?bench=x&hour=6.5").unwrap().hour, Some(6.5));
        assert!(!bench("?bench=x&hud=0").unwrap().hud);
    }

    #[test]
    fn world_and_code() {
        assert_eq!(world_flag("?bench=x"), None);
        assert_eq!(world_flag("?world=dense").unwrap().kind, "dense");
        assert_eq!(code_flag("?code=12%2B3"), Some("12+3".to_string()));
        assert_eq!(code_flag(""), None);
    }
}
