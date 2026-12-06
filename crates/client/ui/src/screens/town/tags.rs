//! The town tags' contents (`ui/town/tags.ts`): who and what gets a tag, what it says, where it stands and what a
//! click on it does; which of them are up at a zoom (`places_in_view`, `nearest_few`) and how they rank.

use super::places::{HomeForSale, NameLabel, open_state, open_text};
use client_base::protocol_town::{HouseholdInfo, PlotInfo, TownArea, TownAreaKind, TownPlace};
use client_base::protocol_ui::{RelationshipView, SimView};
use client_logic::format::{friend_label, kin_label, romance_label};
use client_logic::place::{Lots, PlaceHousehold, lot_in_sentence, plot_info, way_text};
use client_logic::town_small::{school_of, workplace_of};
use std::collections::HashMap;
use std::sync::Arc;

/// What a tag is for, also its filter (the tag menu), most important first.
pub const TAG_ORDER: [&str; 5] = ["household", "people", "places", "sale", "names"];

/// Where a tag stands: over a resident (each frame), or at a town point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Anchor {
    Sim(f64),
    At(f64, f64),
}

/// What a click on a tag does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Select(f64),
    Home,
    Person { sim: f64, plot: Option<f64> },
    Place(usize),
    Sale(f64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct TownTag {
    pub key: String,
    /// `TAG_ORDER`'s kind.
    pub kind: &'static str,
    pub title: String,
    pub detail: String,
    pub anchor: Anchor,
    /// Metres over the ground its stem points to.
    pub lift: f64,
    /// mine, person, place, closed, sale, street, area.
    pub tone: &'static str,
    pub action: Option<Action>,
    /// Shown only with the orbit's radius in this range (m).
    pub radius: Option<[f64; 2]>,
    pub area: f64,
    pub ours: bool,
}

/// The game's views as the tags read them (`TagWorld`).
pub struct TagWorld<'a> {
    pub sims: Vec<&'a Arc<SimView>>,
    pub roster_gone: &'a dyn Fn(f64) -> Option<bool>,
    pub gender: &'a dyn Fn(f64) -> Option<String>,
    pub households: &'a [HouseholdInfo],
    pub lots: Lots<'a>,
    pub relationships: &'a [Arc<RelationshipView>],
    pub places: &'a [TownPlace],
    pub minute: f64,
    pub weekday: f64,
    pub time: &'a dyn Fn(f64) -> String,
    pub days: &'a [&'a str],
    pub pupil: &'a dyn Fn(Option<&str>) -> bool,
    pub areas: &'a [TownArea],
}

impl TagWorld<'_> {
    fn place_of_plot(&self, plot: f64) -> Option<usize> {
        // (The last place of a lot, as a `Map` built in order keeps.)
        self.places.iter().rposition(|p| p.plot == plot)
    }

    fn place_households(&self) -> Vec<PlaceHousehold> {
        self.households
            .iter()
            .map(|h| PlaceHousehold {
                name: h.name.clone(),
                plot: h.plot,
            })
            .collect()
    }

    fn home_of(&self, s: &SimView) -> Option<f64> {
        (s.household >= 0.0)
            .then(|| self.households.get(s.household as usize))
            .flatten()
            .and_then(|h| h.plot)
    }
}

/// Where a resident is, as the tags tell it.
pub struct Whereabouts {
    pub place: Option<usize>,
    pub text: String,
}

fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| {
        f.to_lowercase().collect::<String>() + c.as_str()
    })
}

pub fn whereabouts(s: &SimView, w: &TagWorld) -> Whereabouts {
    let home = w.home_of(s);
    let way = way_text(
        &crate::screens::live::sim_way(s),
        home,
        &w.lots,
        &w.place_households(),
        w.time,
    );
    if !way.is_empty() {
        return Whereabouts {
            place: None,
            text: lower_first(&way),
        };
    }
    if let Some(back) = s.away_until {
        let school = s.job.is_none() && (w.pupil)(s.stage.clone().flatten().as_deref());
        let place = if school {
            school_of(s.id, &w.places.iter().map(|p| p.kind).collect::<Vec<_>>())
        } else {
            workplace_of(
                s.id,
                s.job.as_ref().and_then(|j| j.category.as_deref()),
                &w.places.iter().map(|p| p.work.clone()).collect::<Vec<_>>(),
            )
        };
        let mut parts = vec![if school {
            "at school".to_string()
        } else {
            "at work".to_string()
        }];
        if let Some(p) = place {
            parts.push(w.places[p].name.clone());
        }
        parts.push(format!("home {}", (w.time)(back)));
        return Whereabouts {
            place,
            text: parts.join(" · "),
        };
    }
    let at = s.visiting.or(s.plot);
    let place = at.and_then(|a| w.place_of_plot(a));
    if let Some(v) = s.visiting {
        let p = plot_info(&w.lots, Some(v));
        let text = format!(
            "visiting {}",
            p.map_or("friends".into(), |p| lot_in_sentence(
                &p,
                &w.place_households()
            ))
        );
        return Whereabouts { place, text };
    }
    let Some(plot) = s.plot else {
        return Whereabouts {
            place: None,
            text: "out".into(),
        };
    };
    if Some(plot) == home {
        return Whereabouts {
            place: None,
            text: "at home".into(),
        };
    }
    let p = plot_info(&w.lots, Some(plot));
    Whereabouts {
        place,
        text: p.map_or("out".into(), |p| {
            format!("at {}", lot_in_sentence(&p, &w.place_households()))
        }),
    }
}

fn anchor_of(s: &SimView, where_: &Whereabouts, places: &[TownPlace]) -> Option<Anchor> {
    if s.away_until.is_some() && !(s.trip.is_some() || s.taxi.is_some() || s.ride.is_some()) {
        let p = &places[where_.place?];
        return Some(Anchor::At(p.x, p.z));
    }
    Some(Anchor::Sim(s.id))
}

fn closeness(r: &RelationshipView) -> f64 {
    r.friendship
        + r.romance.max(0.0) * 0.5
        + if r.partners { 200.0 } else { 0.0 }
        + if r.kin.is_some() { 100.0 } else { 0.0 }
}

/// One of your people: who they are to the household.
#[derive(Clone, Debug, PartialEq)]
pub struct Person {
    pub sim: f64,
    pub label: String,
    pub closeness: f64,
}

/// Your people: family, partners and friends of the household's members, outside it and still in town; the closest
/// `max`.
pub fn your_people(members: &[f64], w: &TagWorld, max: usize) -> Vec<Person> {
    let mut best: Vec<(f64, &RelationshipView)> = Vec::new();
    let theirs: HashMap<(i64, i64), f64> = w
        .relationships
        .iter()
        .filter(|r| members.contains(&r.b))
        .map(|r| ((r.a as i64, r.b as i64), r.friendship))
        .collect();
    for r in w.relationships {
        if !members.contains(&r.a) || members.contains(&r.b) {
            continue;
        }
        match (w.roster_gone)(r.b) {
            None | Some(true) => continue,
            Some(false) => {}
        }
        if r.kin.is_none() && !r.partners && r.romance < 35.0 && r.friendship < 35.0 {
            continue;
        }
        match best.iter_mut().find(|b| b.0 == r.b) {
            Some(b) if closeness(r) > closeness(b.1) => b.1 = r,
            Some(_) => {}
            None => best.push((r.b, r)),
        }
    }
    let mut out: Vec<Person> = best
        .into_iter()
        .map(|(sim, r)| {
            let gender = (w.gender)(sim);
            let label = kin_label(r.kin, gender.as_deref())
                .or_else(|| romance_label(Some(r)))
                .unwrap_or_else(|| {
                    friend_label(
                        r.friendship,
                        theirs
                            .get(&(r.b as i64, r.a as i64))
                            .copied()
                            .unwrap_or(0.0),
                    )
                })
                .to_string();
            Person {
                sim,
                label,
                closeness: closeness(r),
            }
        })
        .collect();
    out.sort_by(|a, b| {
        (b.closeness - a.closeness)
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(
                (a.sim - b.sim)
                    .partial_cmp(&0.0)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
    });
    out.truncate(max);
    out
}

#[allow(clippy::too_many_arguments)]
fn tag(
    key: String,
    kind: &'static str,
    title: String,
    detail: String,
    anchor: Anchor,
    lift: f64,
    tone: &'static str,
    action: Option<Action>,
) -> TownTag {
    TownTag {
        key,
        kind,
        title,
        detail,
        anchor,
        lift,
        tone,
        action,
        radius: None,
        area: 0.0,
        ours: false,
    }
}

/// The household's members' tags; those away at no place go in the second list (id, name, where).
pub fn household_tags(
    members: &[&Arc<SimView>],
    w: &TagWorld,
) -> (Vec<TownTag>, Vec<(f64, String, String)>) {
    let mut tags = Vec::new();
    let mut away = Vec::new();
    for s in members {
        let where_ = whereabouts(s, w);
        match anchor_of(s, &where_, w.places) {
            None => away.push((s.id, s.name.clone(), where_.text)),
            Some(anchor) => tags.push(tag(
                format!("hh:{}", s.id),
                "household",
                s.name.clone(),
                where_.text,
                anchor,
                2.2,
                "mine",
                Some(Action::Select(s.id)),
            )),
        }
    }
    (tags, away)
}

/// The home's own tag while nobody of the household is in.
pub fn home_tag(
    home: Option<&PlotInfo>,
    members: &[&Arc<SimView>],
    home_id: Option<f64>,
) -> Option<TownTag> {
    let home = home?;
    if members
        .iter()
        .any(|s| s.plot == home_id && s.away_until.is_none())
    {
        return None;
    }
    let [x0, z0, x1, z1] = home
        .house
        .unwrap_or([home.x, home.z, home.x + home.w, home.z + home.d]);
    Some(tag(
        "hh:home".into(),
        "household",
        "Home".into(),
        "nobody in".into(),
        Anchor::At((x0 + x1) / 2.0, (z0 + z1) / 2.0),
        3.0 + 3.0 * home.storeys.unwrap_or(1.0),
        "mine",
        Some(Action::Home),
    ))
}

/// Your people's tags, where they are (not those at your home).
pub fn people_tags(people: &[Person], w: &TagWorld, home_plot: Option<f64>) -> Vec<TownTag> {
    let mut out = Vec::new();
    for p in people {
        let Some(s) = w.sims.iter().find(|x| x.id == p.sim) else {
            continue;
        };
        if home_plot.is_some() && s.plot == home_plot {
            continue;
        }
        let where_ = whereabouts(s, w);
        let Some(anchor) = anchor_of(s, &where_, w.places) else {
            continue;
        };
        let plot = s.plot.or_else(|| w.home_of(s));
        out.push(tag(
            format!("p:{}", s.id),
            "people",
            s.name.clone(),
            format!("{} · {}", p.label, where_.text),
            anchor,
            2.2,
            "person",
            Some(Action::Person { sim: s.id, plot }),
        ));
    }
    out
}

/// The places' tags: name, open or closed, which of `yours` are there, how many are inside.
pub fn place_tags(w: &TagWorld, yours: &[(f64, String)]) -> Vec<TownTag> {
    let mut inside = vec![0usize; w.places.len()];
    let mut there: Vec<Vec<String>> = vec![Vec::new(); w.places.len()];
    for s in &w.sims {
        let Some(place) = whereabouts(s, w).place else {
            continue;
        };
        inside[place] += 1;
        if let Some((_, name)) = yours.iter().find(|y| y.0 == s.id) {
            there[place].push(name.clone());
        }
    }
    w.places
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let state = open_state(p.hours.as_ref(), w.minute, w.weekday);
            let times = w.places.iter().filter(|q| q.name == p.name).count();
            let area = w.areas.get(p.area as usize);
            let hamlet = if p.area > 0.0
                && times > 1
                && area.is_some_and(|a| a.kind == TownAreaKind::Hamlet)
            {
                area.map_or(String::new(), |a| a.name.clone())
            } else {
                String::new()
            };
            let mut parts = vec![hamlet, open_text(state, w.weekday, w.time, w.days)];
            if !there[i].is_empty() {
                let more = if there[i].len() > 3 {
                    format!(" +{}", there[i].len() - 3)
                } else {
                    String::new()
                };
                parts.push(
                    there[i]
                        .iter()
                        .take(3)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ")
                        + &more,
                );
            }
            if inside[i] > 0 {
                parts.push(format!("{} inside", inside[i]));
            }
            let open = matches!(state, super::places::OpenState::Open { .. });
            TownTag {
                area: p.area,
                ours: !there[i].is_empty(),
                ..tag(
                    format!("pl:{i}"),
                    "places",
                    p.name.clone(),
                    parts
                        .into_iter()
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join(" · "),
                    Anchor::At(p.x, p.z),
                    7.0,
                    if open { "place" } else { "closed" },
                    Some(Action::Place(i)),
                )
            }
        })
        .collect()
}

/// A tag's rank on screen: the household's own first, then your people, the places one of yours is at, the areas'
/// names, the other places, the homes for sale, the streets' names.
pub fn tag_rank(t: &TownTag) -> f64 {
    match t.kind {
        "household" => 0.0,
        "people" => 1.0,
        "places" if t.ours => 2.0,
        "places" => 4.0,
        "sale" => 5.0,
        _ if t.tone == "area" => 3.0,
        _ => 6.0,
    }
}

/// How many places' tags are up with the camera `radius` m out.
pub fn most_places(radius: f64) -> usize {
    client_base::js::round(5400.0 / radius.max(1.0)).max(6.0) as usize
}

/// How far (m) round a hamlet the camera may look and still be looking into it.
pub const HAMLET_REACH: f64 = 40.0;

/// The places whose tags are up with the camera looking at `look` from `radius` m out.
pub fn places_in_view(
    tags: &[TownTag],
    areas: &[TownArea],
    look: [f64; 2],
    radius: f64,
) -> Vec<String> {
    let into = |i: f64| {
        areas.get(i as usize).is_some_and(|a| {
            look[0] >= a.x - HAMLET_REACH
                && look[0] <= a.x + a.w + HAMLET_REACH
                && look[1] >= a.z - HAMLET_REACH
                && look[1] <= a.z + a.d + HAMLET_REACH
        })
    };
    let mut out = Vec::new();
    let mut rest = Vec::new();
    for t in tags {
        let (true, Anchor::At(x, z)) = (t.kind == "places", t.anchor) else {
            continue;
        };
        if t.ours {
            out.push(t.key.clone());
        } else if t.area == 0.0 || into(t.area) {
            rest.push((t.key.clone(), (x - look[0]).hypot(z - look[1])));
        }
    }
    for key in nearest_few(&rest, most_places(radius)) {
        if !out.contains(&key) {
            out.push(key);
        }
    }
    out
}

/// Homes for sale show up to this far out (m of orbit radius), at most `SALE_MOST` at once.
pub const SALE_REACH: f64 = 480.0;
pub const SALE_MOST: usize = 12;

pub fn most_sales(radius: f64) -> usize {
    (client_base::js::round(2400.0 / radius.max(1.0)) as usize).min(SALE_MOST)
}

/// The `most` keys nearest, the first by key among equals.
pub fn nearest_few(tags: &[(String, f64)], most: usize) -> Vec<String> {
    if tags.len() <= most {
        return tags.iter().map(|t| t.0.clone()).collect();
    }
    let mut order: Vec<_> = tags.iter().collect();
    order.sort_by(|a, b| {
        a.1.partial_cmp(&b.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.0.encode_utf16().cmp(b.0.encode_utf16()))
    });
    order.into_iter().take(most).map(|t| t.0.clone()).collect()
}

/// The homes for sale's tags (`money` None: a Creative game, no price).
pub fn sale_tags(
    homes: &[HomeForSale],
    lots: &Lots,
    money: Option<&dyn Fn(f64) -> String>,
) -> Vec<TownTag> {
    homes
        .iter()
        .filter_map(|h| {
            let p = plot_info(lots, Some(h.plot))?;
            let r = |v: f64| client_base::js::number_to_string(client_base::js::round(v));
            let size = if h.flat {
                format!("flat · {} m²", r(h.floor))
            } else if h.floor != 0.0 {
                format!(
                    "{}{} m²",
                    if h.storeys > 1.0 {
                        format!("{} floors · ", client_base::js::number_to_string(h.storeys))
                    } else {
                        String::new()
                    },
                    r(h.floor)
                )
            } else {
                format!(
                    "empty lot · {} × {} m",
                    client_base::js::number_to_string(h.w),
                    client_base::js::number_to_string(h.d)
                )
            };
            let title = match money {
                Some(m) if h.price != 0.0 => format!("{}+", m(h.price)),
                _ => "For sale".into(),
            };
            Some(TownTag {
                radius: Some([0.0, SALE_REACH]),
                ..tag(
                    format!("s:{}", client_base::js::number_to_string(h.plot)),
                    "sale",
                    title,
                    size,
                    Anchor::At(p.x + p.w / 2.0, p.z + p.d / 2.0),
                    6.0,
                    "sale",
                    Some(Action::Sale(h.plot)),
                )
            })
        })
        .collect()
}

/// Street names close in (up to 520 m out), area names farther out (from 200 m).
pub fn name_tags(names: &[NameLabel]) -> Vec<TownTag> {
    names
        .iter()
        .map(|n| TownTag {
            radius: Some(if n.area {
                [200.0, f64::INFINITY]
            } else {
                [0.0, 520.0]
            }),
            ..tag(
                n.key.clone(),
                "names",
                n.text.clone(),
                String::new(),
                Anchor::At(n.x, n.z),
                0.5,
                if n.area { "area" } else { "street" },
                None,
            )
        })
        .collect()
}
