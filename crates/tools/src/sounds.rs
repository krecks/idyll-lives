//! `cargo sounds` and `cargo sounds-time`: the game's synthesised sounds, listened to and timed. The sounds are made in
//! Rust (`crates/sound`), so they are made here exactly as the game makes them, off the browser.
//!
//! `cargo sounds [--out <folder>] [--against <folder>]`: every sound to `bench-results/sounds/<name>.wav` (16-bit
//! stereo) with a line in `index.md`: its length, its level (peak and RMS, dBFS; its loudness to the ear, LUFS), where
//! its energy sits (the spectral centroid, Hz) and whether it loops; then the objects and uses of the content that
//! sound it. `--against <folder>`: another render's `index.md` to hold this one to: a sound whose loudness moved by
//! more than 0.25 LU (or its centroid by 2 %) is printed old -> new, a move of more than 1.0 LU exits 1.
//!
//! `cargo sounds-time [--runs n] [--json file] [--compare file] [--min-music makes/s]`: how fast each sound is made
//! (the best of `--runs`, default 3), slowest first, then each family's rate over its sounds.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use client_media::audio_catalog::{GUARD, Group, Plays, STEPS, every_sound};
use client_media::audio_events::random;
use client_media::audio_kinds::{
    BLIPS, FOOTWEAR, MONO, MUSIC, OUTDOORS, ROOM_SIZES, ROOMS, SPECIES, STEP_VERSIONS, SURFACES,
    made,
};
use client_media::loudness::loudness;
use client_media::offline::{Hearing, fft, spaced};
use client_media::outside_rules::{car_sound, leaves_level, nearness};
use serde_json::{Value, json};

use crate::ordered::Node;
use crate::worldsample::{fixed, ms_since, per_s};

pub const USAGE: &str = "usage: cargo sounds [--out <folder>] [--against <folder>] | cargo sounds-time [--runs n] [--json file] [--compare file] [--min-music makes/s]";
const RATE: f64 = 48_000.0;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn from_root(p: &str) -> PathBuf {
    let p = Path::new(p);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        root().join(p)
    }
}

/// A 16-bit stereo WAV of two channels of samples.
fn wav(left: &[f32], right: &[f32]) -> Vec<u8> {
    let n = left.len().min(right.len());
    let mut data = Vec::with_capacity(n * 4);
    for i in 0..n {
        for v in [left[i], right[i]] {
            // Clamped, and rounded away from the sample's own quantisation noise.
            let s = (f64::from(v) * 32767.0 + 0.5)
                .floor()
                .clamp(-32768.0, 32767.0) as i16;
            data.extend_from_slice(&s.to_le_bytes());
        }
    }
    let mut out = Vec::with_capacity(44 + data.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&(RATE as u32).to_le_bytes());
    out.extend_from_slice(&(RATE as u32 * 4).to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend(data);
    out
}

fn db(x: f64) -> f64 {
    if x > 0.0 {
        20.0 * x.log10()
    } else {
        f64::NEG_INFINITY
    }
}

fn num(x: f64, digits: usize) -> String {
    if x.is_finite() {
        fixed(x, digits)
    } else {
        "silent".into()
    }
}

fn pad_start(s: &str, n: usize) -> String {
    format!("{s:>n$}")
}

fn pad_end(s: &str, n: usize) -> String {
    format!("{s:<n$}")
}

/// Peak and RMS over both channels, in dBFS.
fn level(l: &[f32], r: &[f32]) -> (f64, f64) {
    let (mut peak, mut sum) = (0f64, 0f64);
    let n = l.len().min(r.len());
    for i in 0..n {
        let (a, b) = (f64::from(l[i]), f64::from(r[i]));
        peak = peak.max(a.abs()).max(b.abs());
        sum += a * a + b * b;
    }
    (db(peak), db((sum / (n * 2).max(1) as f64).sqrt()))
}

/// The spectral centroid (Hz): where the sound's energy sits on average, from the spectra of 4096 samples of the mono
/// mix every 2048 along the whole sound, added up by their energy.
fn centroid(l: &[f32], r: &[f32]) -> f64 {
    const N: usize = 4096;
    let len = l.len().min(r.len());
    let mut power = vec![0f64; N / 2];
    let (mut re, mut im) = (vec![0f64; N], vec![0f64; N]);
    let mut start = 0;
    while start == 0 || start + N <= len {
        re.fill(0.0);
        im.fill(0.0);
        for i in 0..N.min(len - start) {
            re[i] = ((f64::from(l[start + i]) + f64::from(r[start + i])) / 2.0)
                * (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / (N - 1) as f64).cos());
        }
        fft(&mut re, &mut im, false);
        for k in 1..N / 2 {
            power[k] += re[k] * re[k] + im[k] * im[k];
        }
        start += N / 2;
    }
    let (mut sum, mut weighted) = (0.0, 0.0);
    for (k, p) in power.iter().enumerate().skip(1) {
        let mag = p.sqrt();
        sum += mag;
        weighted += mag * k as f64 * RATE / N as f64;
    }
    if sum > 0.0 { weighted / sum } else { 0.0 }
}

/// Where the content sounds each kind: the objects and uses that name it.
fn users() -> BTreeMap<String, Vec<String>> {
    let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
    fn add(found: &mut BTreeMap<String, Vec<String>>, kind: &str, who: &str) {
        let list = found.entry(kind.to_string()).or_default();
        if !list.iter().any(|w| w == who) {
            list.push(who.to_string());
        }
    }
    fn walk(found: &mut BTreeMap<String, Vec<String>>, node: &Node, id: &str) {
        match node {
            Node::List(a) => a.iter().for_each(|n| walk(found, n, id)),
            Node::Object(o) => {
                let get = |k: &str| o.iter().find(|(key, _)| key == k).map(|(_, v)| v);
                let name = match get("id") {
                    Some(Node::Text(t)) => t.as_str(),
                    _ => id,
                };
                for key in ["sound", "endSound", "ambient"] {
                    if let Some(Node::Text(s)) = get(key) {
                        add(found, s, name);
                    }
                }
                if let Some(Node::Object(s)) = get("sounds") {
                    for (_, v) in s {
                        if let Node::Text(v) = v {
                            add(found, v, name);
                        }
                    }
                }
                for (k, v) in o {
                    if k != "id" {
                        walk(found, v, name);
                    }
                }
            }
            _ => {}
        }
    }
    fn files(dir: &Path, into: &mut Vec<PathBuf>) {
        let Ok(read) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = read.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                files(&p, into);
            } else if p.extension().is_some_and(|x| x == "json") {
                into.push(p);
            }
        }
    }
    let mut all = vec![];
    files(&root().join("web/public/content"), &mut all);
    for f in all {
        if let Some(json) = std::fs::read_to_string(&f)
            .ok()
            .and_then(|t| serde_json::from_str::<Node>(&t).ok())
        {
            walk(&mut found, &json, "");
        }
    }
    found
}

fn who_of(group: Group) -> &'static str {
    match group {
        Group::Things => "by its animation",
        Group::Steps => "a resident walking",
        Group::Ambience => "the outdoors",
        Group::Interface => "the interface",
    }
}

/// The sounds' rows of an `index.md` this tool wrote: each sound's loudness (LUFS; NaN for a silent one) and centroid.
fn indexed(file: &Path) -> Result<BTreeMap<String, (f64, f64)>, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let lines: Vec<&str> = text.split('\n').collect();
    let mut found = BTreeMap::new();
    let first = lines
        .iter()
        .position(|l| l.starts_with("| sound |"))
        .map_or(0, |i| i + 2);
    let mut i = first;
    while i > 1 && i < lines.len() && lines[i].starts_with('|') {
        let cells: Vec<&str> = lines[i].split('|').map(str::trim).collect();
        let loud = cells[8].parse::<f64>().unwrap_or(f64::NAN);
        found.insert(
            cells[1].replace('`', ""),
            (loud, cells[9].parse::<f64>().unwrap_or(f64::NAN)),
        );
        i += 1;
    }
    Ok(found)
}

/// Someone walking for `seconds` at `cycle` s a stride (two steps), as the footsteps are played in the middle of the picture.
fn walk(surface: &str, wear: &str, cycle: f64, gear: usize, seconds: f64) -> Vec<f32> {
    let si = SURFACES.iter().position(|s| *s == surface).unwrap_or(0);
    let mut r = random(f64::from(0x3a1c + si as u32));
    let mut d = vec![0f32; (seconds * RATE).round() as usize];
    let mut n = 0u32;
    while 0.2 + f64::from(n) * (cycle / 2.0) < seconds - 0.4 {
        let step = sound::steps::make(
            surface,
            wear,
            (r() * f64::from(STEP_VERSIONS)).floor() as u32,
            RATE,
        )
        .unwrap_or_default();
        let speed = (if n % 2 == 1 { 1.02 } else { 0.98 }) * (0.95 + 0.1 * r());
        let gain = STEPS.level_of(surface, wear)
            * STEPS.gear[gear]
            * (0.8 + 0.2 * r())
            * std::f64::consts::FRAC_1_SQRT_2;
        let at = ((0.2 + f64::from(n) * (cycle / 2.0)) * RATE).round() as usize;
        // (Played a little faster or slower: read between its samples.)
        let mut i = 0usize;
        while (i as f64 / speed) < step.len() as f64 - 1.0 && at + i < d.len() {
            let p = i as f64 * speed;
            let k = p.floor() as usize;
            if k + 1 < step.len() {
                d[at + i] += (gain
                    * (f64::from(step[k])
                        + (f64::from(step[k + 1]) - f64::from(step[k])) * (p - k as f64)))
                    as f32;
            }
            i += 1;
        }
        n += 1;
    }
    d
}

fn read(lp: &[f32], at: f64) -> f64 {
    let k = at.floor();
    let a = f64::from(lp[k as usize % lp.len()]);
    a + (f64::from(lp[(k as usize + 1) % lp.len()]) - a) * (at - k)
}

/// A car driving by at `speed` m/s on screen along a road `aside` m from where the camera looks (24 m out), left to
/// right over `seconds`: its level by how near it is, its place by where it is.
fn car_pass(speed: f64, aside: f64, seconds: f64) -> (Vec<f32>, Vec<f32>) {
    let mono = |k: &str| match sound::make(k, RATE) {
        Some(sound::Made::Mono(m)) => m,
        _ => panic!("no sound {k}"),
    };
    let (engine, tyres) = (mono("carEngine"), mono("carTyres"));
    let n = (seconds * RATE).round() as usize;
    let (mut left, mut right) = (vec![0f32; n], vec![0f32; n]);
    let s = car_sound(speed, 1.0);
    let (mut e, mut t) = (0.0, 0.0);
    for i in 0..n {
        let along = speed * (i as f64 / RATE - seconds / 2.0);
        let near = nearness(aside.hypot(along), 24.0);
        // (The picture is about 14 m to either side at that distance; off it, 0.8 of the way to that side.)
        let pan = (along / 14.0).clamp(-1.0, 1.0) * 0.8;
        let v = (read(&engine, e) * s.engine + read(&tyres, t) * s.tyres) * near;
        left[i] = (v * ((pan + 1.0) * std::f64::consts::PI / 4.0).cos()) as f32;
        right[i] = (v * ((pan + 1.0) * std::f64::consts::PI / 4.0).sin()) as f32;
        e += s.engine_rate;
        t += s.tyres_rate;
    }
    (left, right)
}

/// The wind in the leaves for `seconds` as gusts roll by, from the game's own zoom, outdoors.
fn windy(seconds: f64) -> (Vec<f32>, Vec<f32>) {
    let Some(sound::Made::Stereo(lp)) = sound::make("leaves", RATE) else {
        panic!("no sound leaves")
    };
    let n = (seconds * RATE).round() as usize;
    let (mut left, mut right) = (vec![0f32; n], vec![0f32; n]);
    for i in 0..n {
        let t = i as f64 / RATE;
        let gust = (0.5 + 0.45 * (t * 0.9).sin() + 0.25 * (t * 0.37 + 1.0).sin()).clamp(0.0, 1.0);
        let level = leaves_level(gust, 24.0, 0.0);
        left[i] = (f64::from(lp.left[i % lp.left.len()]) * level) as f32;
        right[i] = (f64::from(lp.right[i % lp.right.len()]) * level) as f32;
    }
    (left, right)
}

pub fn main_with(args: &[String]) -> i32 {
    match listen(args) {
        Ok(code) => code,
        Err(why) => {
            eprintln!("{why}\n{USAGE}");
            2
        }
    }
}

pub fn time_with(args: &[String]) -> i32 {
    match time(args) {
        Ok(code) => code,
        Err(why) => {
            eprintln!("{why}\n{USAGE}");
            2
        }
    }
}

struct Heard {
    name: String,
    group: Group,
    plays: &'static str,
    loud: f64,
    centroid: f64,
}

fn listen(args: &[String]) -> Result<i32, String> {
    let out =
        arg(args, "--out").map_or_else(|| root().join("bench-results/sounds"), |o| from_root(&o));
    let against = arg(args, "--against");
    let against_dir = against.as_deref().map(from_root);
    if against_dir
        .as_ref()
        .is_some_and(|a| a.canonicalize().ok() == out.canonicalize().ok() && out.exists())
    {
        return Err(format!(
            "--against {} is where this render is written (--out): it would be held to itself",
            against.unwrap_or_default()
        ));
    }
    // The other render's sounds, read before this one writes anything.
    let old = against_dir
        .as_ref()
        .map(|d| indexed(&d.join("index.md")))
        .transpose()?;
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let put = |name: &str, bytes: Vec<u8>| {
        std::fs::write(out.join(name), bytes).map_err(|e| format!("{name}: {e}"))
    };
    let sounds = every_sound();
    let where_ = users();
    let mut rows: Vec<String> = vec![];
    let mut heard: Vec<Heard> = vec![];
    println!("{} sounds, {} Hz\n", sounds.len(), RATE);
    for s in &sounds {
        // As the game plays it: at its level, in the middle of the picture.
        let h = (s.heard)(RATE);
        let (peak, rms) = level(&h.left, &h.right);
        let loud = loudness(&h.left, &h.right, RATE);
        let c = centroid(&h.left, &h.right);
        let secs = h.left.len() as f64 / RATE;
        put(&format!("{}.wav", s.name), wav(&h.left, &h.right))?;
        let used = if s.group == Group::Things {
            where_.get(&s.name).cloned().unwrap_or_default()
        } else {
            vec![]
        };
        let who = if used.is_empty() {
            format!(
                "{}{}",
                s.who.unwrap_or(who_of(s.group)),
                s.note.as_ref().map_or(String::new(), |n| format!(" ({n})"))
            )
        } else {
            used.join(", ")
        };
        let shown = client_base::js::number_to_string((s.level * 1e4).round() / 1e4);
        let plays = if s.plays == Plays::Loop {
            "loop"
        } else {
            "once"
        };
        rows.push(format!(
            "| `{}` | {} | {} | {plays} | {shown} | {} | {} | {} | {} | {who} |",
            s.name,
            s.group.as_str(),
            num(secs, 2),
            num(peak, 1),
            num(rms, 1),
            num(loud, 1),
            num(c, 0)
        ));
        heard.push(Heard {
            name: s.name.clone(),
            group: s.group,
            plays,
            loud,
            centroid: c,
        });
        println!(
            "{} {} {} s  {}  level {}  peak {}  rms {} dBFS  {} LUFS  centroid {} Hz  {who}",
            pad_end(&s.name, 15),
            pad_end(s.group.as_str(), 9),
            pad_start(&num(secs, 2), 5),
            pad_end(plays, 4),
            pad_end(&shown, 6),
            pad_start(&num(peak, 1), 6),
            pad_start(&num(rms, 1), 6),
            pad_start(&num(loud, 1), 6),
            pad_start(&num(c, 0), 6)
        );
    }
    // The same sounds heard from somewhere: in a room, through a wall, from far off.
    let from: Vec<(String, Hearing, String)> = ROOM_SIZES
        .iter()
        .map(|size| {
            let send = ROOMS
                .iter()
                .find(|r| r.0 == *size)
                .map_or(0.0, |r| r.1.send);
            (
                (format!("room-{size}")),
                Hearing {
                    room: Some(size),
                    ..Default::default()
                },
                format!(
                    "in a {size} room (its reverb {} dB under the sound)",
                    num(db(send), 1)
                ),
            )
        })
        .chain([
            (
                "wall".to_string(),
                Hearing {
                    muffle: Some(1.0),
                    ..Default::default()
                },
                "from another room, the camera close in on this one".to_string(),
            ),
            (
                "far".to_string(),
                Hearing {
                    radius: Some(95.0),
                    ..Default::default()
                },
                "from the play camera's farthest, 95 m".to_string(),
            ),
            (
                "town".to_string(),
                Hearing {
                    radius: Some(400.0),
                    ..Default::default()
                },
                "from the town view, 400 m".to_string(),
            ),
        ])
        .collect();
    let mut spaced_rows: Vec<String> = vec![];
    println!("\nheard from somewhere");
    for name in ["tv", "shower", "knock"] {
        let sound = sounds
            .iter()
            .find(|s| s.name == name)
            .ok_or(format!("no sound {name}"))?;
        let dry = (sound.heard)(RATE);
        let plain = loudness(&dry.left, &dry.right, RATE);
        for (tag, hearing, words) in &from {
            let h = spaced(&dry, RATE, hearing, sound.plays == Plays::Loop);
            let loud = loudness(&h.left, &h.right, RATE);
            let c = centroid(&h.left, &h.right);
            let file = format!("space-{name}-{tag}.wav");
            put(&file, wav(&h.left, &h.right))?;
            spaced_rows.push(format!(
                "| `{file}` | `{name}` {words} | {} | {} | {} |",
                num(loud, 1),
                num(loud - plain, 1),
                num(c, 0)
            ));
            println!(
                "{} {} LUFS  {} LU  centroid {} Hz  {words}",
                pad_end(&file, 30),
                pad_start(&num(loud, 1), 6),
                pad_start(&num(loud - plain, 1), 6),
                pad_start(&num(c, 0), 6)
            );
        }
    }
    for size in ROOM_SIZES {
        let r = sound::rooms::response(size, RATE).ok_or(format!("no room {size}"))?;
        put(&format!("room-{size}.wav"), wav(&r.left, &r.right))?;
    }
    let mut walk_rows: Vec<String> = vec![];
    println!("\nwalking");
    let mut walks: Vec<(&str, &str, f64, usize, String)> = vec![];
    for wear in ["shoe", "bare"] {
        for s in SURFACES {
            walks.push((
                s,
                wear,
                1.1,
                0,
                format!(
                    "a walk {} on {s}",
                    if wear == "shoe" {
                        "in shoes"
                    } else {
                        "barefoot"
                    }
                ),
            ));
        }
    }
    walks.push(("paving", "shoe", 0.7, 1, "a jog on paving".into()));
    walks.push(("grass", "shoe", 0.6, 2, "a run on grass".into()));
    for (surface, wear, cycle, gear, words) in &walks {
        let d = walk(surface, wear, *cycle, *gear, 6.0);
        let loud = loudness(&d, &d, RATE);
        let file = format!(
            "walk-{surface}-{wear}{}.wav",
            match gear {
                0 => "",
                1 => "-jog",
                _ => "-run",
            }
        );
        put(&file, wav(&d, &d))?;
        walk_rows.push(format!(
            "| `{file}` | {words}, 6 s | {} | {} |",
            num(loud, 1),
            num(centroid(&d, &d), 0)
        ));
        println!(
            "{} {} LUFS  centroid {} Hz  {words}",
            pad_end(&file, 30),
            pad_start(&num(loud, 1), 6),
            pad_start(&num(centroid(&d, &d), 0), 6)
        );
    }
    let mut outside_rows: Vec<String> = vec![];
    println!("\nthe street and the weather");
    for (file, (left, right), words) in [
        (
            "car-pass-street.wav",
            car_pass(30.0, 10.0, 6.0),
            "a car driving by at a street's speed (30 m/s on screen), 10 m from where the camera looks, left to right",
        ),
        (
            "car-pass-slow.wav",
            car_pass(8.0, 10.0, 10.0),
            "a car driving by slowly (8 m/s on screen), 10 m from where the camera looks",
        ),
        (
            "car-pass-far.wav",
            car_pass(30.0, 40.0, 6.0),
            "the same car at a street's speed, 40 m off",
        ),
        (
            "wind-gusts.wav",
            windy(20.0),
            "the wind in the leaves over 20 s of gusts",
        ),
    ] {
        let loud = loudness(&left, &right, RATE);
        let (peak, _) = level(&left, &right);
        put(file, wav(&left, &right))?;
        outside_rows.push(format!(
            "| `{file}` | {words} | {} | {} | {} |",
            num(loud, 1),
            num(peak, 1),
            num(centroid(&left, &right), 0)
        ));
        println!(
            "{} {} LUFS  peak {}  centroid {} Hz  {words}",
            pad_end(file, 30),
            pad_start(&num(loud, 1), 6),
            pad_start(&num(peak, 1), 6),
            pad_start(&num(centroid(&left, &right), 0), 6)
        );
    }

    // How far apart the sounds are in loudness, by what they belong to, loops and sounds played once apart.
    let mut spread = vec![
        "| of | plays | sounds | quietest | median | loudest | spread | held within |".to_string(),
        "|---|---|---|---|---|---|---|---|".to_string(),
    ];
    for (group, range) in GUARD {
        for plays in ["loop", "once"] {
            let mut list: Vec<&Heard> = heard
                .iter()
                .filter(|h| h.group == group && h.plays == plays && h.loud.is_finite())
                .collect();
            list.sort_by(|a, b| a.loud.total_cmp(&b.loud));
            let (Some(first), Some(last)) = (list.first(), list.last()) else {
                continue;
            };
            let mid = list[list.len() / 2];
            spread.push(format!(
                "| {} | {plays} | {} | `{}` {} | {} | `{}` {} | {} LU | {} to {} |",
                group.as_str(),
                list.len(),
                first.name,
                num(first.loud, 1),
                num(mid.loud, 1),
                last.name,
                num(last.loud, 1),
                num(last.loud - first.loud, 1),
                client_base::js::number_to_string(range[0]),
                client_base::js::number_to_string(range[1])
            ));
        }
    }
    let index = [
        vec!["# The game's sounds, rendered".to_string(), String::new(), "`cargo sounds` (`crates/tools/src/sounds.rs`): every synthesised sound of the game as a WAV, with".into(), "what can be measured — length, level, where its energy sits — and the objects and uses that sound".into(), "it. Listen to them here; the numbers say what to expect, not whether it sounds like the thing.".into(), String::new(), "| sound | of | s | plays | level | peak | rms | LUFS | centroid | who sounds it |".into(), "|---|---|---|---|---|---|---|---|---|---|".into()],
        rows,
        vec![String::new()],
        spread,
        vec![String::new(), "Each WAV is written at the level the game plays it (`crates/client/media/src/audio_catalog.rs`) and as it comes out in the".into(), "middle of the picture (a sound of one channel through its panner: 0.71 of it each side), so one".into(), "against another sounds as it does in the game; peak and RMS are dBFS at that level, LUFS is how loud".into(), "it is to the ear (ITU-R BS.1770, gated; a sound under 0.4 s over its own length: the second table is how far".into(), "apart the sounds are, and the range the tests hold each group to), and the centroid".into(), "is the middle of the sound's energy in Hz (a fan sits low, a hi-hat high). A loop is made to be".into(), "repeated, its end running on into its start; a sound played once is a use starting or ending, a bird's".into(), "song, a knock, a click of the interface.".into(), String::new(), "## Heard from somewhere".into(), String::new(), "Three of them as the mix places them (`crates/client/media/src/offline.rs`): in a room of each size (the sound plus".into(), "its reverb), through a wall, and from far off. `room-small.wav`, `room-medium.wav` and `room-large.wav`".into(), "are the rooms' responses themselves (a click heard in each).".into(), String::new(), "| file | what | LUFS | against the sound alone | centroid |".into(), "|---|---|---|---|---|".into()],
        spaced_rows,
        vec![String::new(), "## Walking".into(), String::new(), "One resident walking for six seconds on each surface, as the footsteps are played (`crates/client/audio/src/footsteps.rs`:".into(), "a version of the step picked each time, the feet a touch apart in pitch), in the middle of the picture, dry.".into(), String::new(), "| file | what | LUFS | centroid |".into(), "|---|---|---|---|".into()],
        walk_rows,
        vec![String::new(), "## The street and the weather".into(), String::new(), "A car passing and the wind over a while, as `crates/client/audio/src/outside.rs` plays them (the rows `car`, `town`".into(), "and `leaves` above are their loops at full level).".into(), String::new(), "| file | what | LUFS | peak | centroid |".into(), "|---|---|---|---|---|".into()],
        outside_rows,
        vec![String::new(), "\"by its animation\" means no content names the sound: it comes from the animation tag the use".into(), "plays (`world.rs`'s `ACTION_SOUNDS`), so it is heard wherever that animation is (an oven's fan".into(), "on every `bake`, a shower on every `shower`). The water's sounds are chosen by what is washed".into(), "(`soundOf`), which is why `shower`, `washUp` and `bathFill` name no object either.".into(), String::new()],
    ]
    .concat()
    .join("\n");
    put("index.md", index.into_bytes())?;
    println!(
        "\nwrote {} WAVs and index.md to {}",
        sounds.len(),
        out.display()
    );

    if let Some(old) = old {
        let (mut moved, mut added, mut worst) = (vec![], vec![], 0f64);
        for h in &heard {
            let Some(&(was_loud, was_centroid)) = old.get(&h.name) else {
                added.push(h.name.clone());
                continue;
            };
            let silent = !h.loud.is_finite();
            let lu = if !silent && was_loud.is_finite() {
                h.loud - was_loud
            } else if silent == !was_loud.is_finite() {
                0.0
            } else {
                f64::INFINITY
            };
            let shift = if was_centroid > 0.0 {
                h.centroid / was_centroid - 1.0
            } else {
                0.0
            };
            worst = worst.max(lu.abs());
            if lu.abs() > 0.25 || shift.abs() > 0.02 {
                moved.push(format!(
                    "{} {} → {} LUFS ({}{})  centroid {} → {} Hz ({}{} %){}",
                    pad_end(&h.name, 15),
                    pad_start(&num(was_loud, 1), 6),
                    pad_start(&num(h.loud, 2), 6),
                    if lu >= 0.0 { "+" } else { "" },
                    num(lu, 2),
                    pad_start(&client_base::js::number_to_string(was_centroid), 6),
                    pad_start(&num(h.centroid, 0), 6),
                    if shift >= 0.0 { "+" } else { "" },
                    fixed(shift * 100.0, 1),
                    if lu.abs() > 1.0 { "  OVER 1 LU" } else { "" }
                ));
            }
        }
        let missing: Vec<&String> = old
            .keys()
            .filter(|n| !heard.iter().any(|h| &h.name == *n))
            .collect();
        println!(
            "\nagainst {}: {} moved by more than 0.25 LU or 2 % of their centroid",
            against.unwrap_or_default(),
            moved.len()
        );
        for line in &moved {
            println!("{line}");
        }
        if !added.is_empty() {
            println!("new (not in the old index): {}", added.join(", "));
        }
        if !missing.is_empty() {
            println!(
                "missing (in the old index, not made here): {}",
                missing
                    .iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        if worst > 1.0 {
            eprintln!("a sound moved by {} LU, more than 1.0", num(worst, 2));
            return Ok(1);
        }
    }
    Ok(0)
}

/// Timings as `--json` writes them.
struct Timing {
    sounds: Vec<(String, &'static str, f64)>,
}

/// The rate of making all of these sounds one after another, given each one's rate.
fn together(rates: impl Iterator<Item = f64>) -> f64 {
    let (n, secs) = rates.fold((0.0, 0.0), |(n, s), r| (n + 1.0, s + 1.0 / r));
    if secs > 0.0 { n / secs } else { 0.0 }
}

fn time(args: &[String]) -> Result<i32, String> {
    let runs: usize = arg(args, "--runs").map_or(Ok(3), |v| {
        v.parse::<f64>()
            .map(|v| (v as usize).max(1))
            .map_err(|_| format!("--runs {v}"))
    })?;
    let min_music = arg(args, "--min-music")
        .map(|v| {
            v.parse::<f64>()
                .ok()
                .filter(|m| *m > 0.0)
                .ok_or(format!("--min-music {v}: not a rate in makes/s"))
        })
        .transpose()?;
    const FAMILIES: [&str; 8] = [
        "music", "made", "outdoors", "mono", "blips", "steps", "birds", "rooms",
    ];
    type Make = Box<dyn Fn()>;
    let mut jobs: Vec<(String, &'static str, Make)> = vec![];
    let mk = |kind: &'static str| -> Make { Box::new(move || drop(sound::make(kind, RATE))) };
    for name in MUSIC {
        jobs.push((name.into(), "music", mk(name)));
    }
    for name in made() {
        jobs.push((name.into(), "made", mk(name)));
    }
    for name in OUTDOORS {
        jobs.push((name.into(), "outdoors", mk(name)));
    }
    for name in MONO {
        jobs.push((
            name.into(),
            "mono",
            Box::new(move || drop(sound::mono::make(name, RATE))),
        ));
    }
    for name in BLIPS {
        jobs.push((
            format!("ui-{name}"),
            "blips",
            Box::new(move || drop(sound::blips::make(name, RATE))),
        ));
    }
    for surface in SURFACES {
        for wear in FOOTWEAR {
            jobs.push((
                format!("step-{surface}-{wear}"),
                "steps",
                Box::new(move || drop(sound::steps::make(surface, wear, 0, RATE))),
            ));
        }
    }
    for (i, sp) in SPECIES.iter().enumerate() {
        // (A typical bird of its species, as the catalogue lists it: the middle of its range.)
        let voice = sound::birdsong::Voice {
            species: sp.name.to_string(),
            seed: i as f64,
            pitch: (sp.pitch[0] + sp.pitch[1]) / 2.0,
            pace: 1.0,
            near: 0.575,
        };
        jobs.push((
            format!("bird-{}", sp.name),
            "birds",
            Box::new(move || drop(sound::birdsong::song(&voice, 0, RATE))),
        ));
    }
    for size in ROOM_SIZES {
        jobs.push((
            format!("room-{size}"),
            "rooms",
            Box::new(move || drop(sound::rooms::response(size, RATE))),
        ));
    }
    let mut timing = Timing { sounds: vec![] };
    for (name, family, make) in &jobs {
        let mut best = 0.0f64;
        for _ in 0..runs {
            let t0 = Instant::now();
            make();
            best = best.max(per_s(ms_since(t0)));
        }
        timing.sounds.push((name.clone(), family, best));
    }
    let families: Vec<(&str, f64)> = FAMILIES
        .iter()
        .map(|f| {
            (
                *f,
                together(timing.sounds.iter().filter(|s| s.1 == *f).map(|s| s.2)),
            )
        })
        .collect();
    let compared = arg(args, "--compare");
    let before: Option<Value> = compared
        .as_deref()
        .map(|c| {
            std::fs::read_to_string(from_root(c))
                .map_err(|e| e.to_string())
                .and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string()))
        })
        .transpose()?;
    let was: BTreeMap<String, f64> = before
        .as_ref()
        .and_then(|b| b["sounds"].as_array())
        .map(|a| {
            a.iter()
                .filter_map(|s| {
                    // older baselines kept the time in ms
                    let rate = s["per_s"]
                        .as_f64()
                        .or_else(|| s["ms"].as_f64().map(per_s))?;
                    Some((s["name"].as_str()?.to_string(), rate))
                })
                .collect()
        })
        .unwrap_or_default();
    let rate = |x: Option<f64>| pad_start(&x.map_or("-".into(), |x| fixed(x, 1)), 8);
    let ratio = |a: Option<f64>, b: f64| {
        a.filter(|a| *a > 0.0).map_or(String::new(), |a| {
            pad_start(&format!("{}×", fixed(a.recip() * b, 2)), 7)
        })
    };
    println!(
        "{} sounds at {} Hz, the least of {runs} run{} each{}\n",
        timing.sounds.len(),
        RATE,
        if runs > 1 { "s" } else { "" },
        compared
            .as_ref()
            .map_or(String::new(), |c| format!(" (before: {c})"))
    );
    println!(
        "{}",
        if before.is_some() {
            format!(
                "{} {} {} {}  ratio",
                pad_end("sound", 18),
                pad_end("family", 9),
                pad_start("before", 8),
                pad_start("makes/s", 8)
            )
        } else {
            format!(
                "{} {} {}",
                pad_end("sound", 18),
                pad_end("family", 9),
                pad_start("makes/s", 8)
            )
        }
    );
    let mut by_time: Vec<&(String, &str, f64)> = timing.sounds.iter().collect();
    by_time.sort_by(|a, b| a.2.total_cmp(&b.2));
    for (name, family, t) in by_time {
        if before.is_some() {
            println!(
                "{} {} {} {}  {}",
                pad_end(name, 18),
                pad_end(family, 9),
                rate(was.get(name).copied()),
                rate(Some(*t)),
                ratio(was.get(name).copied(), *t)
            );
        } else {
            println!(
                "{} {} {}",
                pad_end(name, 18),
                pad_end(family, 9),
                rate(Some(*t))
            );
        }
    }
    println!();
    let total = together(timing.sounds.iter().map(|s| s.2));
    let total_before = together(was.values().copied());
    for (f, t) in &families {
        let b = before.as_ref().and_then(|b| b["families"][*f].as_f64());
        if before.is_some() {
            println!(
                "{} {} {}  {}",
                pad_end(f, 28),
                rate(b),
                rate(Some(*t)),
                ratio(b, *t)
            );
        } else {
            println!("{} {}", pad_end(f, 28), rate(Some(*t)));
        }
    }
    if before.is_some() {
        println!(
            "{} {} {}  {}",
            pad_end("all", 28),
            rate(Some(total_before)),
            rate(Some(total)),
            ratio(Some(total_before), total)
        );
    } else {
        println!("{} {}", pad_end("all", 28), rate(Some(total)));
    }
    if let Some(json) = arg(args, "--json") {
        let path = from_root(&json);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let doc = json!({"rate": RATE, "runs": runs, "sounds": timing.sounds.iter().map(|s| json!({"name": s.0, "family": s.1, "per_s": s.2})).collect::<Vec<_>>(), "families": families.iter().map(|f| (f.0.to_string(), json!(f.1))).collect::<serde_json::Map<_, _>>()});
        std::fs::write(
            &path,
            format!(
                "{}\n",
                serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?
            ),
        )
        .map_err(|e| e.to_string())?;
        println!("\nwrote {}", path.display());
    }
    let music = families
        .iter()
        .find(|f| f.0 == "music")
        .map_or(0.0, |f| f.1);
    if let Some(min) = min_music
        && music < min
    {
        eprintln!(
            "\nthe music was made at {} makes/s, under {min}",
            fixed(music, 1)
        );
        return Ok(1);
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wav_is_a_header_and_four_bytes_a_frame_clamped() {
        let w = wav(&[0.0, 2.0, -2.0], &[0.5, 0.0, 0.0]);
        assert_eq!(w.len(), 44 + 12);
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(i16::from_le_bytes([w[48], w[49]]), 32767);
        assert_eq!(i16::from_le_bytes([w[52], w[53]]), -32768);
    }

    #[test]
    fn the_centroid_of_a_tone_is_its_pitch() {
        let tone: Vec<f32> = (0..48_000)
            .map(|i| (2.0 * std::f64::consts::PI * 1000.0 * f64::from(i) / RATE).sin() as f32)
            .collect();
        assert!((centroid(&tone, &tone) - 1000.0).abs() < 50.0);
    }

    #[test]
    fn an_index_row_is_read_back() {
        let dir = std::env::temp_dir().join("sounds-index-test");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("index.md");
        std::fs::write(&file, "x\n| sound | of |\n|---|---|\n| `tv` | things | 5.00 | loop | 0.35 | -20.6 | -37.4 | -33.5 | 4275 | who |\n\nafter\n").unwrap();
        let found = indexed(&file).unwrap();
        assert_eq!(found["tv"], (-33.5, 4275.0));
    }
}
