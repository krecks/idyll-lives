//! The Problems list (steps 2 and 3): what is wrong with the layout or the town as the player has edited it
//! (`ui/townedit/problems.ts`), read by the same checks the sample tool runs over every generated world
//! (`town_check::town_problems`), sorted into what blocks the way on to step 3 and what only warns, in the player's
//! words.

use std::collections::BTreeSet;

use client_base::content_index::Content;
use client_base::protocol_town::TownSize;
use client_base::protocol_town::{RoadKind, RoadPlan};
use client_base::road_kinds::{is_separated, kind_info, oneway_of};
use client_worldgen::build::{PROPOSAL_SEED, areas_for};
pub use client_worldgen::edit::checked::checked_town as checked_town_of;
use client_worldgen::edit::checked::checked_town;
use client_worldgen::edit::ground::entries_of;
use client_worldgen::oneway::{CutOffAsk, end_meets, one_way_cut};
use client_worldgen::roads::{RoadIndex, lengths, point_at};
use client_worldgen::town::homes_on;
use client_worldgen::town_check::town_problems;
use client_worldgen::town_types::{NeighbourhoodDraft, Templates, plot_rect};
use client_worldgen::world::Expected;

use super::glob;
use super::words::{count, upper_first};

/// A problem as the list shows it: what it says, and where it is on the town (if it is somewhere).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Issue {
    pub text: String,
    /// The lot it is about (a slot of the draft checked), if one.
    pub lot: Option<usize>,
    /// Where it is (m), if it is somewhere.
    pub at: Option<(f64, f64)>,
}

impl Issue {
    /// An issue with a text alone.
    pub fn said(text: impl Into<String>) -> Self {
        Issue {
            text: text.into(),
            ..Default::default()
        }
    }
}

/// What `town_issues` finds: `blocking` keeps the player from going on to step 3; `warnings` are worth knowing.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct TownIssues {
    pub blocking: Vec<Issue>,
    pub warnings: Vec<Issue>,
}

/// The checks' lines that keep the player from step 3 (see `problems.ts`'s `BLOCKING`).
const BLOCKING: &[&str] = &[
    "doesn't join a road out of town$",
    "^the roads are # networks",
    "^the way out at * is off the roads$",
    " has no way out$",
    "^no way out of town$",
    "^a way out of town at * not on its edge$",
    "^plot # has # tiles of water$",
    "^road * runs over water$",
    " runs over the water at * with no bridge$",
    "'s deck runs * along it",
    " runs over the water off its deck at ",
    "'s deck is over no water$",
    "'s deck is # m long",
    "'s deck turns ",
    "^plot # off the town$",
    "^plots # and # overlap$",
    "^plot # on a road$",
    "^plot # % m from its road$",
    "^plot # (~) has no way to a road$",
    "^car park # is on plot #$",
    "^car park # is on a road$",
    "^car park # is on the water$",
    "^trail * runs through plot #$",
    "^two roads called ",
    "^road # * has no name$",
    "^fewer than two homes",
];

/// The checks of a town's lots, which step 2's layout (no lots yet) can't keep.
const LAYOUT_LATER: &[&str] = &["^hamlet * has # lots$"];

/// The checks of how the generator fills a town, which an edited town needn't keep.
const GENERATED_ONLY: &[&str] = &[
    "^the centre's open land is ",
    "^the main town has no centre$",
];

fn any(patterns: &[&str], line: &str) -> bool {
    patterns.iter().any(|p| glob::test(p, line))
}

/// Whether a checks' line is a country road's dead end reaching past a court: no taxi turns round in a country road.
/// A street's or a lane's only warns: the sim turns round in any of theirs.
fn long_country_court(line: &str, draft: &NeighbourhoodDraft) -> bool {
    let Some((start, _)) = glob::find(" ends # m past the last road it meets", line) else {
        return false;
    };
    let name: String = line.chars().take(start).collect();
    let road = draft
        .roads
        .iter()
        .find(|r| r.name.as_deref() == Some(name.as_str()))
        .or_else(|| {
            glob::test("^road #$", &name)
                .then(|| name[5..].parse::<usize>().ok())
                .flatten()
                .and_then(|i| draft.roads.get(i))
        });
    road.is_none_or(|r| r.kind == Some(RoadKind::Country))
}

/// The middle of a road (m).
fn middle_of(r: &RoadPlan) -> (f64, f64) {
    let ls = lengths(&r.points);
    let [x, z] = point_at(&r.points, ls[ls.len() - 1] / 2.0, &ls).p;
    (x, z)
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The first `\b(a|b) (\d+)\b` in `text`: its char span, which word, and the number.
fn word_number(text: &[char], words: &[&str]) -> Option<(usize, usize, usize, usize)> {
    for p in 0..text.len() {
        if p > 0 && is_word(text[p - 1]) {
            continue;
        }
        for (w, word) in words.iter().enumerate() {
            let lit: Vec<char> = word.chars().chain(std::iter::once(' ')).collect();
            if text[p..].starts_with(&lit) {
                let d0 = p + lit.len();
                let n = text[d0..].iter().take_while(|c| c.is_ascii_digit()).count();
                let d1 = d0 + n;
                if n > 0 && text.get(d1).is_none_or(|&c| !is_word(c)) {
                    let num: String = text[d0..d1].iter().collect();
                    return Some((p, d1, w, num.parse().unwrap_or(0)));
                }
            }
        }
    }
    None
}

/// `-?[\d.]+` at `p`: where it ends.
fn number_at(text: &[char], p: usize) -> Option<usize> {
    let mut q = p;
    if text.get(q) == Some(&'-') {
        q += 1;
    }
    let n = text[q.min(text.len())..]
        .iter()
        .take_while(|c| c.is_ascii_digit() || **c == '.')
        .count();
    (n > 0).then_some(q + n)
}

/// The first ` (at|by) x, z` in `text`: its char span and the point.
fn at_point(text: &[char]) -> Option<(usize, usize, f64, f64)> {
    for p in 0..text.len() {
        for lead in [" at ", " by "] {
            let lit: Vec<char> = lead.chars().collect();
            if !text[p..].starts_with(&lit) {
                continue;
            }
            let a = p + lit.len();
            let Some(a1) = number_at(text, a) else {
                continue;
            };
            if !text[a1..].starts_with(&[',', ' ']) {
                continue;
            }
            let Some(b1) = number_at(text, a1 + 2) else {
                continue;
            };
            let num = |s: usize, e: usize| {
                text[s..e]
                    .iter()
                    .collect::<String>()
                    .parse()
                    .unwrap_or(f64::NAN)
            };
            return Some((p, b1, num(a, a1), num(a1 + 2, b1)));
        }
    }
    None
}

fn replaced(text: &[char], from: usize, to: usize, with: &str) -> Vec<char> {
    text[..from]
        .iter()
        .copied()
        .chain(with.chars())
        .chain(text[to..].iter().copied())
        .collect()
}

/// A checks' line in the player's words, and where it is: lots by their names, a position taken out of the text and
/// kept.
pub fn issue_of(line: &str, draft: &NeighbourhoodDraft, t: &Templates) -> Issue {
    let slots = &draft.slots;
    let lot_name = |i: usize| {
        slots
            .get(i)
            .map_or_else(|| "a lot".to_string(), |s| s.name.clone())
    };
    let mut lot: Option<usize> = None;
    let mut at: Option<(f64, f64)> = None;
    let mut park_at: Option<(f64, f64)> = None;
    let open = draft.open.as_ref();
    let mut text: Vec<char> = line.chars().collect();
    // (A car park or a bay by where it is: the town file numbers them, the player sees them.)
    if let Some((s, e, w, i)) = word_number(&text, &["car park", "parking bay"]) {
        let p = if w == 0 {
            open.and_then(|o| o.car_parks.as_ref())
                .and_then(|c| c.get(i))
        } else {
            None
        };
        let b = if w == 1 {
            open.and_then(|o| o.parking.get(i))
        } else {
            None
        };
        if let Some(p) = p.filter(|p| !p.poly.is_empty()) {
            let n = p.poly.len() as f64;
            park_at = Some((
                p.poly.iter().map(|q| q[0]).sum::<f64>() / n,
                p.poly.iter().map(|q| q[1]).sum::<f64>() / n,
            ));
        } else if let Some(b) = b {
            park_at = Some((b.x, b.z));
        }
        text = replaced(
            &text,
            s,
            e,
            &format!("a {}", ["car park", "parking bay"][w]),
        );
    }
    let tail = " has no way to a road";
    let s: String = text.iter().collect();
    if let Some((a, _)) =
        glob::find(" (~)$", &s).filter(|_| glob::test(" (~) has no way to a road$", &s))
    {
        let cut = s.chars().take(a).collect::<String>();
        text = format!("{cut}{tail}").chars().collect();
    }
    // `\bplots (\d+) and (\d+)\b`
    {
        let s: String = text.iter().collect();
        if let Some((a, b)) = glob::find("plots # and #", &s) {
            let chars: Vec<char> = s.chars().collect();
            let before_ok = a == 0 || !is_word(chars[a - 1]);
            let after_ok = chars.get(b).is_none_or(|&c| !is_word(c));
            if before_ok && after_ok {
                let nums: Vec<usize> = chars[a + 6..b]
                    .iter()
                    .collect::<String>()
                    .split(" and ")
                    .map(|n| n.parse().unwrap_or(0))
                    .collect();
                lot = Some(nums[0]);
                text = replaced(
                    &chars,
                    a,
                    b,
                    &format!("{} and {}", lot_name(nums[0]), lot_name(nums[1])),
                );
            }
        }
    }
    if let Some((s, e, w, i)) = word_number(&text, &["outdoor place", "plot"]) {
        if lot.is_none() {
            lot = Some(i);
        }
        let with = if w == 1 {
            lot_name(i)
        } else {
            format!("the outdoor place {}", lot_name(i))
        };
        text = replaced(&text, s, e, &with);
    }
    if let Some((s, e, x, z)) = at_point(&text) {
        at = Some((x, z));
        text = replaced(&text, s, e, "");
    }
    if let Some(slot) = lot.and_then(|l| slots.get(l)) {
        let r = plot_rect(t, slot);
        at = Some((r.x + r.w / 2.0, r.z + r.d / 2.0));
    }
    if park_at.is_some() {
        at = park_at;
    }
    let mut text: String = text.iter().collect();
    // (Else a road or an area it names.)
    if at.is_none() {
        let road = draft.roads.iter().find(|r| {
            r.name
                .as_deref()
                .is_some_and(|n| !n.is_empty() && text.contains(n))
        });
        let area = open.and_then(|o| {
            o.areas
                .iter()
                .find(|a| !a.name.is_empty() && text.contains(a.name.as_str()))
        });
        if let Some(road) = road {
            at = Some(middle_of(road));
        } else if let Some(a) = area {
            at = Some((a.x + a.w / 2.0, a.z + a.d / 2.0));
        }
    }
    // `^road (\d+) \((\w+)\) has no name$` -> `a $2 has no name`
    if glob::test("^road # (~) has no name$", &text) {
        let kind: String = text
            .split_once('(')
            .and_then(|(_, r)| r.split_once(')'))
            .map(|(k, _)| k.to_string())
            .unwrap_or_default();
        text = format!("a {kind} has no name");
    }
    // (A village no road reaches: one placed or moved where none could be routed, for the player to draw.)
    if let Some(name) = text.strip_suffix(" has no way out")
        && open.is_some_and(|o| {
            o.areas
                .iter()
                .enumerate()
                .any(|(k, a)| k > 0 && a.name == name)
        })
    {
        text = format!("no road to {name}");
    }
    text = upper_first(&text);
    Issue {
        text,
        lot: lot.filter(|&l| slots.get(l).is_some()),
        at,
    }
}

/// What is wrong with `plan` (see the top of this file). `base`: the town as it was laid (its problems, if any, are
/// the generator's: they warn rather than block, the player having made none of them).
pub fn town_issues(
    plan: &NeighbourhoodDraft,
    t: &Templates,
    content: &Content,
    base: Option<&TownIssues>,
) -> TownIssues {
    // (Step 2's layout has no lots yet: its homes are zones, and the way on counts them itself. Its roads are judged
    // as Build will have them: a street drawn by hand only gets its area, and its village's limits, at Build.)
    let layout = plan.slots.is_empty() && plan.open.as_ref().is_some_and(|o| o.uses.is_some());
    let laid;
    let draft = if layout {
        laid = areas_for(plan, content, PROPOSAL_SEED, None, None).0;
        &laid
    } else {
        plan
    };
    let careers: Vec<String> = content
        .career_categories
        .iter()
        .map(|c| c.id.clone())
        .collect();
    let size = draft
        .world
        .as_ref()
        .and_then(|w| w.options.as_ref())
        .map(|o| o.town);
    // (Only the main town's careers are expected, in a town or a city; nothing about how filled it is.)
    let expect = Expected {
        built: 0.0,
        empty: None,
        meadow: false,
        quarters: 0.0,
        homes: 0.0,
        careers: !layout && matches!(size, Some(TownSize::Town) | Some(TownSize::City)),
        exits: None,
    };
    let found = town_problems(
        &checked_town(draft, t),
        Some(&expect),
        false,
        &careers,
        false,
    );
    let homes: f64 = draft.slots.iter().map(|s| homes_on(s, true)).sum();
    let mut lines = found.hard;
    if homes < 2.0 && !layout {
        lines.push(format!(
            "fewer than two homes ({})",
            client_base::js::number_to_string(homes)
        ));
    }
    let had: BTreeSet<&str> = base
        .map(|b| b.blocking.iter().map(|i| i.text.as_str()).collect())
        .unwrap_or_default();
    let mut out = TownIssues::default();
    for line in &lines {
        if any(GENERATED_ONLY, line) || (layout && any(LAYOUT_LATER, line)) {
            continue;
        }
        let issue = issue_of(line, draft, t);
        if (any(BLOCKING, line) || long_country_court(line, draft))
            && !had.contains(issue.text.as_str())
        {
            out.blocking.push(issue);
        } else {
            out.warnings.push(issue);
        }
    }
    for issue in road_way_issues(draft, t) {
        if !had.contains(issue.text.as_str()) {
            out.blocking.push(issue);
        }
    }
    // (A layout's villages have no lots yet: their zones are built at Build.)
    for line in &found.soft {
        if !(layout && any(LAYOUT_LATER, line)) {
            out.warnings.push(issue_of(line, draft, t));
        }
    }
    out.warnings.extend(country_dead_ends(draft));
    out
}

/// The country roads that end out in the country (a dead end): what a village moved or removed leaves of the road
/// that led to it where homes stand on it. A note, for the player to draw it on to somewhere or remove it; a long one
/// blocks besides (a country road's court, above).
fn country_dead_ends(draft: &NeighbourhoodDraft) -> Vec<Issue> {
    use client_base::protocol_town::RoadEnd;
    let mut out = Vec::new();
    for r in &draft.roads {
        if r.kind != Some(RoadKind::Country) || r.points.is_empty() {
            continue;
        }
        for (k, e) in r.ends.iter().enumerate() {
            if *e != RoadEnd::Dead {
                continue;
            }
            let [x, z] = if k == 1 {
                r.points[r.points.len() - 1]
            } else {
                r.points[0]
            };
            out.push(Issue {
                text: format!(
                    "{} comes to a dead end out in the country",
                    r.name.as_deref().unwrap_or("A country road")
                ),
                lot: None,
                at: Some((x, z)),
            });
        }
    }
    out
}

/// What the one-way roads and the motorway's junction leave wrong (blocking): homes (on a layout, streets) a car can't
/// get to and back from for one-way roads, and a ramp whose end off the motorway meets no road (its street removed).
pub fn road_way_issues(draft: &NeighbourhoodDraft, t: &Templates) -> Vec<Issue> {
    let mut out = Vec::new();
    let roads = &draft.roads;
    // (One index of the roads for both.)
    let index = RoadIndex::new(roads);
    if roads.iter().any(|r| oneway_of(r.kind, r.oneway) != 0) {
        // (A ramp left leading nowhere is the junction's problem, below.)
        let cut: Vec<usize> = one_way_cut(
            roads,
            CutOffAsk {
                within: false,
                index: Some(&index),
            },
        )
        .into_iter()
        .filter(|&i| !is_separated(roads[i].kind))
        .collect();
        // (A `Set` in the order met.)
        let mut seen = BTreeSet::new();
        let cut: Vec<usize> = cut.into_iter().filter(|i| seen.insert(*i)).collect();
        if let Some(&first) = cut.first() {
            let spots = if draft.slots.is_empty() {
                Vec::new()
            } else {
                entries_of(draft, t)
            };
            let homes: usize = draft
                .slots
                .iter()
                .enumerate()
                .map(|(i, s)| match spots.get(i) {
                    Some(sp) if sp.road >= 0 && cut.contains(&(sp.road as usize)) => {
                        homes_on(s, true) as usize
                    }
                    _ => 0,
                })
                .sum();
            let what = if homes > 0 {
                count(homes, "home", None)
            } else {
                count(cut.len(), "street", None)
            };
            out.push(Issue {
                text: format!("One-way streets leave {what} unreachable"),
                lot: None,
                at: Some(middle_of(&roads[first])),
            });
        }
    }
    let ramps: Vec<usize> = roads
        .iter()
        .enumerate()
        .filter(|(_, r)| r.kind == Some(RoadKind::Ramp) && r.points.len() >= 2)
        .map(|(i, _)| i)
        .collect();
    if !ramps.is_empty() {
        use client_base::protocol_town::RoadEnd;
        let widest = roads.iter().fold(0.0f64, |a, r| a.max(r.width));
        for i in ramps {
            let r = &roads[i];
            let lost = r.ends.iter().enumerate().any(|(k, e)| {
                *e != RoadEnd::Merge
                    && *e != RoadEnd::Out
                    && !end_meets(roads, &index, i, k, widest / 2.0 + 1.0)
                        .iter()
                        .any(|(j, _)| {
                            !is_separated(roads[*j].kind)
                                && kind_info(roads[*j].kind).lanes_each_way > 0.0
                        })
            });
            if lost {
                out.push(Issue {
                    text: "The motorway junction lost its road".into(),
                    lot: None,
                    at: Some(middle_of(r)),
                });
                break;
            }
        }
    }
    out
}
