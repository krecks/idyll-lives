//! Who stands still on the road each tick, and why (`--features profile` only: a global record
//! that grows every tick; the big-world benchmark prints it).

use super::*;
use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

#[derive(Default)]
pub struct Census {
    /// Car-ticks standing, by cause.
    pub ticks: BTreeMap<String, u64>,
    /// Finished episodes (consecutive standing ticks with one cause), by cause.
    pub episodes: BTreeMap<String, Vec<u32>>,
    open: HashMap<usize, (String, u32)>,
    pub moving: u64,
    pub hours: BTreeMap<u32, u64>,
    /// Left-turners' own waits for their claim (episodes): with someone standing behind them or not.
    pub turner_waits: Vec<(u32, bool)>,
    turner_open: HashMap<usize, (u32, bool)>,
}

pub static CENSUS: Mutex<Option<Census>> = Mutex::new(None);

fn turn_of(w: &World, c: usize) -> &'static str {
    let car = &w.cars[c];
    let Some((_, r)) = car.route.as_ref() else {
        return "none";
    };
    let t = car.progress;
    let Some(first) = r.claims.iter().find(|cl| cl.to > t) else {
        return "none";
    };
    let (from, to) = r
        .claims
        .iter()
        .filter(|cl| cl.group == first.group)
        .fold((f32::MAX, f32::MIN), |(a, b), cl| {
            (a.min(cl.from), b.max(cl.to))
        });
    let mid = r.at((from + to) / 2.0).0;
    let junction = w
        .travel
        .graph
        .junction_near(mid)
        .is_some_and(|j| crate::travel::dist(j, mid) < 12.0);
    if !junction {
        return "nonjunction";
    }
    let a = lane::unit2(r.at(from).0, r.at(from + 3.0).0);
    let b = lane::unit2(r.at(to - 3.0).0, r.at(to).0);
    let turn = lane::turned(a, b);
    if turn < -0.35 {
        "left"
    } else if turn > 0.35 {
        "right"
    } else {
        "straight"
    }
}

fn road_of(w: &World, c: usize) -> String {
    let Some(s) = w.cars[c].shown else {
        return "?".into();
    };
    match enterable_near(&w.travel.graph, s.0, 10.0) {
        Some(p) => {
            let road = &w.travel.graph.roads[p.road as usize];
            format!(
                "{:?}{}",
                road.kind,
                if !road.oneway.is_both() {
                    "-oneway"
                } else {
                    ""
                }
            )
        }
        None => "?".into(),
    }
}

fn on_road(car: &Car) -> bool {
    matches!(car.state, CarState::Leaving | CarState::Arriving)
        && car.sight == Sight::Seen
        && car.route.is_some()
        && car.shown.is_some()
}

/// Why car `c` (standing) stands: its own reason, without looking behind it.
fn own(w: &World, c: usize) -> Option<String> {
    let car = &w.cars[c];
    let key = car_first(c);
    if w.traffic.red_for(key) {
        return Some("red".into());
    }
    if w.traffic.asking(key) {
        return Some(format!("claim_{}", turn_of(w, c)));
    }
    if car.zebra_wait > 0 || !car.on_foot.is_empty() {
        return Some("foot".into());
    }
    None
}

pub fn record(w: &World) {
    let mut g = CENSUS.lock().unwrap();
    let census = g.get_or_insert_with(Census::default);
    let mut seen_now: Vec<usize> = Vec::new();
    let mut turners_now: Vec<(usize, bool)> = Vec::new();
    for c in 0..w.cars.len() {
        let car = &w.cars[c];
        if !on_road(car) {
            continue;
        }
        if car.moved {
            census.moving += 1;
            continue;
        }
        let cause = if car.outside() {
            "outside".to_string()
        } else if let Some(o) = own(w, c) {
            o
        } else if let Some(k) = car.waits_for.filter(|k| k >> 63 == 1) {
            let b = car_index(k);
            let same = w
                .cars
                .get(b)
                .and_then(|o| o.shown)
                .zip(car.shown)
                .is_some_and(|(o, m)| {
                    let (a, bb) = (m.1, o.1);
                    (a - bb).cos() > 0.3
                });
            if !same {
                "other_dir_car".to_string()
            } else {
                // Down the queue to its head.
                let mut h = b;
                let mut depth = 1;
                let reason = loop {
                    let Some(hc) = w.cars.get(h) else {
                        break "gone".to_string();
                    };
                    if !on_road(hc) {
                        break "offroad_car".to_string();
                    }
                    if hc.moved {
                        break "moving".to_string();
                    }
                    if let Some(o) = own(w, h) {
                        break o;
                    }
                    match hc.waits_for.filter(|k| k >> 63 == 1) {
                        Some(k2) if depth < 40 && car_index(k2) != c => {
                            h = car_index(k2);
                            depth += 1;
                        }
                        _ => break "standing_other".to_string(),
                    }
                };
                if reason == "claim_left" {
                    turners_now.push((h, true));
                    let hour = (crate::clock::total_minutes(w.tick) as u64) / 60 % 24;
                    *census.hours.entry(hour as u32).or_default() += 1;
                    let me = turn_of(w, c);
                    let road = road_of(w, h);
                    if depth == 1 {
                        format!("behind_left_direct[{road}]_me_{me}")
                    } else {
                        format!("behind_left_queue[{road}]_me_{me}")
                    }
                } else {
                    format!(
                        "behind{}_{reason}",
                        if depth == 1 { "_direct" } else { "_queue" }
                    )
                }
            }
        } else {
            "standing_other".to_string()
        };
        if cause == "claim_left" {
            turners_now.push((c, false));
        }
        *census.ticks.entry(cause.clone()).or_default() += 1;
        seen_now.push(c);
        let e = census.open.entry(c).or_insert((cause.clone(), 0));
        if e.0 != cause {
            let (old, n) = std::mem::replace(e, (cause, 0));
            census.episodes.entry(old).or_default().push(n);
        }
        census.open.get_mut(&c).unwrap().1 += 1;
    }
    let gone: Vec<usize> = census
        .open
        .keys()
        .copied()
        .filter(|c| !seen_now.contains(c))
        .collect();
    for c in gone {
        let (cause, n) = census.open.remove(&c).unwrap();
        census.episodes.entry(cause).or_default().push(n);
    }
    // Left-turners' waits.
    let mut now: HashMap<usize, bool> = HashMap::new();
    for (c, behind) in turners_now {
        *now.entry(c).or_default() |= behind;
    }
    for (&c, &behind) in &now {
        let e = census.turner_open.entry(c).or_insert((0, false));
        e.0 += 1;
        e.1 |= behind;
    }
    let done: Vec<usize> = census
        .turner_open
        .keys()
        .copied()
        .filter(|c| !now.contains_key(c))
        .collect();
    for c in done {
        let v = census.turner_open.remove(&c).unwrap();
        census.turner_waits.push(v);
    }
}

fn dist(v: &mut [u32]) -> String {
    if v.is_empty() {
        return "-".into();
    }
    v.sort_unstable();
    let q = |p: usize| v[(v.len() * p / 100).min(v.len() - 1)];
    let sum: u64 = v.iter().map(|&x| u64::from(x)).sum();
    format!(
        "n {} mean {:.0} p50 {} p90 {} p99 {} max {} (top5 {:?})",
        v.len(),
        sum as f64 / v.len() as f64,
        q(50),
        q(90),
        q(99),
        v[v.len() - 1],
        &v[v.len().saturating_sub(5)..]
    )
}

pub fn report() -> String {
    let mut g = CENSUS.lock().unwrap();
    let Some(c) = g.as_mut() else {
        return "census: nothing".into();
    };
    let total: u64 = c.ticks.values().sum::<u64>() + c.moving;
    let mut out = format!("census: car-ticks on road {total}, moving {}\n", c.moving);
    let mut rows: Vec<_> = c.ticks.iter().collect();
    rows.sort_by(|a, b| b.1.cmp(a.1));
    for (cause, n) in rows {
        let mut eps = c.episodes.get(cause).cloned().unwrap_or_default();
        out += &format!(
            "  {cause:<55} {n:>9} car-ticks ({:.2}% of on-road) episodes: {}\n",
            100.0 * *n as f64 / total as f64,
            dist(&mut eps)
        );
    }
    let mut with: Vec<u32> = c.turner_waits.iter().filter(|w| w.1).map(|w| w.0).collect();
    let mut without: Vec<u32> = c
        .turner_waits
        .iter()
        .filter(|w| !w.1)
        .map(|w| w.0)
        .collect();
    out += &format!("  behind-left car-ticks by game hour: {:?}\n", c.hours);
    out += &format!(
        "  left-turner waits, someone held behind: {}\n",
        dist(&mut with)
    );
    out += &format!(
        "  left-turner waits, nobody behind:      {}\n",
        dist(&mut without)
    );
    out
}
