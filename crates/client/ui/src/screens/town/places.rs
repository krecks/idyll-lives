//! What the town tags know of the town itself (`ui/town/places.ts`): its places (the town file's, else made from the
//! public lots), whether a place is open, the homes for sale and what they cost (`game/price.ts`'s `landAndBuilt`,
//! `roundPrice`, `flatLandShare`), and the streets' and areas' names.

use client_base::content_types_b::HomePrice;
use client_base::js;
use client_base::pmath;
use client_base::protocol_town::{
    FlatInfo, Hours, PlaceKind, PlotInfo, PlotKind, TownArea, TownPlace, WorldMeta,
};

/// A public lot's kind, from its name.
fn kind_from_name(name: &str, outdoor: bool) -> PlaceKind {
    let n = name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
    if has(&["cafe", "café", "coffee", "tea room"]) {
        PlaceKind::Cafe
    } else if has(&[
        "bakery",
        "grocer",
        "shop",
        "store",
        "market hall",
        "butcher",
    ]) {
        PlaceKind::Shop
    } else if has(&["restaurant", "bistro", "diner", "pub"])
        || n.split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .any(|w| w.ends_with("inn"))
    {
        PlaceKind::Restaurant
    } else if outdoor {
        PlaceKind::Outdoor
    } else {
        PlaceKind::Park
    }
}

/// The index of the area round a point, else 0 (the main town).
pub fn area_at(x: f64, z: f64, areas: &[TownArea]) -> usize {
    areas
        .iter()
        .position(|a| x >= a.x && x <= a.x + a.w && z >= a.z && z <= a.z + a.d)
        .unwrap_or(0)
}

/// The town's places: the town file's own, else one for every public lot (its kind from its name, its tag at its
/// entrance, open always, a café's or shop's workers there).
pub fn town_places(meta: Option<&WorldMeta>, plots: &[PlotInfo]) -> Vec<TownPlace> {
    if let Some(places) = meta
        .and_then(|m| m.places.as_ref())
        .filter(|p| !p.is_empty())
    {
        return places.clone();
    }
    let areas = meta.and_then(|m| m.areas.as_deref()).unwrap_or(&[]);
    let outdoor: Vec<u32> = meta
        .and_then(|m| m.pads.as_ref())
        .map(|p| p.keys().copied().collect())
        .unwrap_or_default();
    plots
        .iter()
        .filter(|p| p.public)
        .map(|p| {
            let kind = kind_from_name(&p.name, outdoor.contains(&(p.id as u32)));
            let [x, z] = p.entry.unwrap_or([p.x + p.w / 2.0, p.z + p.d / 2.0]);
            let work = match kind {
                PlaceKind::Cafe | PlaceKind::Restaurant => {
                    Some(vec!["culinary".to_string(), "hospitality".to_string()])
                }
                PlaceKind::Shop => Some(vec!["retail".to_string()]),
                _ => None,
            };
            TownPlace {
                name: p.name.clone(),
                kind,
                x,
                z,
                plot: p.id,
                hours: None,
                work,
                area: area_at(p.x + p.w / 2.0, p.z + p.d / 2.0, areas) as f64,
            }
        })
        .collect()
}

/// Whether a place is open now and till when, or when it opens next (days from today, minute).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OpenState {
    Open { until: Option<f64> },
    Closed { opens: Option<(f64, f64)> },
}

/// Is a place with these `hours` open now (hours past midnight when `close` isn't after `open`)? None: always.
pub fn open_state(hours: Option<&Hours>, minute: f64, weekday: f64) -> OpenState {
    let Some(h) = hours else {
        return OpenState::Open { until: None };
    };
    let on = |d: f64| ((h.days as i64) >> (((d as i64 % 7) + 7) % 7)) & 1 == 1;
    let late = h.close <= h.open;
    if !late && on(weekday) && minute >= h.open && minute < h.close {
        return OpenState::Open {
            until: Some(h.close),
        };
    }
    if late && on(weekday) && minute >= h.open {
        return OpenState::Open {
            until: Some(h.close),
        };
    }
    if late && on(weekday - 1.0) && minute < h.close {
        return OpenState::Open {
            until: Some(h.close),
        };
    }
    for k in 0..=7 {
        let k = f64::from(k);
        if !on(weekday + k) || (k == 0.0 && minute >= h.open) {
            continue;
        }
        return OpenState::Closed {
            opens: Some((k, h.open)),
        };
    }
    OpenState::Closed { opens: None }
}

/// "open till 18:00", "closed · opens 09:00", "closed · opens Mon 09:00"; "" for a place always open.
pub fn open_text(
    state: OpenState,
    weekday: f64,
    time: &dyn Fn(f64) -> String,
    days: &[&str],
) -> String {
    match state {
        OpenState::Open { until: None } => String::new(),
        OpenState::Open { until: Some(u) } => format!("open till {}", time(u)),
        OpenState::Closed { opens: None } => "closed".into(),
        OpenState::Closed {
            opens: Some((in_days, minute)),
        } => {
            let day = if in_days == 0.0 {
                String::new()
            } else if in_days == 1.0 {
                "tomorrow ".into()
            } else {
                format!("{} ", days[((weekday + in_days) % 7.0) as usize])
            };
            format!("closed · opens {day}{}", time(minute))
        }
    }
}

/// The hours lot `plot` keeps: the simulation's, else those of the place on it.
pub fn lot_hours<'a>(
    plot: Option<f64>,
    plots: &'a [PlotInfo],
    places: &'a [TownPlace],
) -> Option<&'a Hours> {
    let plot = plot?;
    plots
        .get(plot as usize)
        .and_then(|p| p.hours.as_ref())
        .or_else(|| {
            places
                .iter()
                .find(|p| p.plot == plot)
                .and_then(|p| p.hours.as_ref())
        })
}

/// Why nobody can visit a place with `hours` now ("Closed · opens 08:00"); None while it's open.
pub fn closed_why(
    hours: Option<&Hours>,
    minute: f64,
    weekday: f64,
    time: &dyn Fn(f64) -> String,
    days: &[&str],
) -> Option<String> {
    let state = open_state(hours, minute, weekday);
    if matches!(state, OpenState::Open { .. }) {
        return None;
    }
    let text = open_text(state, weekday, time, days);
    let mut chars = text.chars();
    Some(chars.next().map_or(String::new(), |c| {
        c.to_uppercase().collect::<String>() + chars.as_str()
    }))
}

/// A home for sale: its lot (or flat), what it costs and how big it is.
#[derive(Clone, Debug, PartialEq)]
pub struct HomeForSale {
    pub plot: f64,
    pub flat: bool,
    pub price: f64,
    /// Floor (m², every storey), 0 for an empty lot.
    pub floor: f64,
    pub storeys: f64,
    pub w: f64,
    pub d: f64,
}

/// A flat's floor costs this share of a house's a tile (`game/price.ts`).
pub const FLAT_FLOOR: f64 = 0.25;

/// The homes nobody lives in, priced from what the views carry (`homesForSale`).
pub fn homes_for_sale(
    plots: &[PlotInfo],
    households: &[Option<f64>],
    rates: Option<&HomePrice>,
    flats: &[FlatInfo],
) -> Vec<HomeForSale> {
    let priced = |tiles: f64, floor: f64, share: f64| {
        let Some(r) = rates else { return 0.0 };
        let land = r.per_tile * tiles;
        let built = share
            * r.per_floor_tile
            * floor
            * pmath::pow(
                floor / r.size_ref.unwrap_or(100.0),
                r.size_premium.unwrap_or(0.0),
            );
        let step = r.round.max(1.0);
        js::round((land + built) / step) * step
    };
    let taken = |id: f64| households.contains(&Some(id));
    let flats_of = |lot: f64| flats.iter().filter(|f| f.of == lot).count();
    let mut out = Vec::new();
    for p in plots {
        if p.public || p.kind == Some(PlotKind::Flats) || flats_of(p.id) > 0 || taken(p.id) {
            continue;
        }
        let storeys = if p.house.is_some() {
            p.storeys.unwrap_or(1.0)
        } else {
            0.0
        };
        let floor = p
            .house
            .map_or(0.0, |h| (h[2] - h[0]) * (h[3] - h[1]) * storeys);
        out.push(HomeForSale {
            plot: p.id,
            flat: false,
            price: priced(p.w * p.d, floor, 1.0),
            floor,
            storeys,
            w: p.w,
            d: p.d,
        });
    }
    for f in flats {
        let Some(lot) = (f.of >= 0.0).then(|| plots.get(f.of as usize)).flatten() else {
            continue;
        };
        if taken(f.id) {
            continue;
        }
        let floor = f.w * f.d;
        let share =
            lot.w * lot.d / (flats_of(f.of).max(1) as f64 + if lot.public { 1.0 } else { 0.0 });
        out.push(HomeForSale {
            plot: f.id,
            flat: true,
            price: priced(share, floor, FLAT_FLOOR),
            floor,
            storeys: 1.0,
            w: f.w,
            d: f.d,
        });
    }
    out
}

/// A name for the map and the tags: a street's (at its middle) or an area's.
#[derive(Clone, Debug, PartialEq)]
pub struct NameLabel {
    pub key: String,
    pub text: String,
    pub x: f64,
    pub z: f64,
    pub area: bool,
}

fn poly_length(points: &[[f64; 2]]) -> f64 {
    points
        .windows(2)
        .map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]))
        .sum()
}

fn midway(points: &[[f64; 2]]) -> Option<[f64; 2]> {
    let first = points.first()?;
    let mut left = poly_length(points) / 2.0;
    for w in points.windows(2) {
        let ([ax, az], [bx, bz]) = (w[0], w[1]);
        let len = (bx - ax).hypot(bz - az);
        if len >= left && len > 0.0 {
            return Some([ax + (bx - ax) * left / len, az + (bz - az) * left / len]);
        }
        left -= len;
    }
    Some(*points.last().unwrap_or(first))
}

/// Each named street once (its longest stretch, halfway along), each hamlet's name and the main town's.
pub fn name_labels(meta: Option<&WorldMeta>) -> Vec<NameLabel> {
    let mut out = Vec::new();
    let Some(meta) = meta else { return out };
    let mut longest: Vec<(&str, &[[f64; 2]])> = Vec::new();
    for r in meta.roads.iter().flatten() {
        let Some(name) = r.name.as_deref() else {
            continue;
        };
        if r.kind == Some(client_base::protocol_town::RoadKind::Trail) {
            continue;
        }
        match longest.iter_mut().find(|l| l.0 == name) {
            Some(l) if poly_length(&r.points) > poly_length(l.1) => l.1 = &r.points,
            Some(_) => {}
            None => longest.push((name, &r.points)),
        }
    }
    for (name, points) in longest {
        if let Some([x, z]) = midway(points) {
            out.push(NameLabel {
                key: format!("street:{name}"),
                text: name.to_string(),
                x,
                z,
                area: false,
            });
        }
    }
    for (i, a) in meta.areas.iter().flatten().enumerate() {
        if a.kind != client_base::protocol_town::TownAreaKind::Hamlet && i != 0 {
            continue;
        }
        let centre = meta.centre.iter().flatten().find(|c| c.area == i as f64);
        let [x, z] = match centre {
            Some(c) if !c.poly.is_empty() => {
                let n = c.poly.len() as f64;
                [
                    c.poly.iter().map(|p| p[0]).sum::<f64>() / n,
                    c.poly.iter().map(|p| p[1]).sum::<f64>() / n,
                ]
            }
            _ => [a.x + a.w / 2.0, a.z + a.d / 2.0],
        };
        out.push(NameLabel {
            key: format!("area:{i}"),
            text: a.name.clone(),
            x,
            z,
            area: true,
        });
    }
    out
}
