//! The town's named places: a port of web/src/game/places.ts (G-02).
//!
//! Its civic places (`CIVIC`) and the other kinds (`zone`), each a lot (`place_lots`), what kind of building each
//! looks like from outside (`Kind`), their hours and the careers working there, their names (`Namer`, `place_name`),
//! and how big a place each area of a town is for them (`area_size`, `draft_area_size`).

use std::collections::HashSet;

use client_base::content_types_b::CareerCategory;
use client_base::protocol_town::{BuildingUse, Hours, PlaceKind, RoofShape, TownPlace, TownSize};
use serde::Serialize;

use crate::place_lots::{PlaceWhat, place_of_template};
use crate::town_types::{NeighbourhoodDraft, SlotKind};
use crate::world::{options_for, place_of, size_by_homes};
use crate::world_options::PartialWorldOptions;

/// What a building is, and how big a kind of it is: along the road (m), deep (m), storeys, roofs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Kind {
    pub use_: BuildingUse,
    pub w: [f64; 2],
    pub d: [f64; 2],
    pub storeys: [f64; 2],
    pub roofs: &'static [RoofShape],
}

const fn k(
    use_: BuildingUse,
    w: [f64; 2],
    d: [f64; 2],
    storeys: [f64; 2],
    roofs: &'static [RoofShape],
) -> Kind {
    Kind {
        use_,
        w,
        d,
        storeys,
        roofs,
    }
}

/// A town's civic place: its card label, its kind (and its kind where a size differs), its place kind, its name,
/// the careers working there, the smallest town that has it, its layout by size, its label by size, whether its
/// gable end faces the road, and what its name looks like (`civic_of`).
pub struct Civic {
    pub label: &'static str,
    pub kind: Kind,
    /// By town size (`[hamlet, village, town, city]`).
    pub kinds: [Option<Kind>; 4],
    pub place: PlaceKind,
    pub name: fn(&mut Namer) -> String,
    pub work: &'static [&'static str],
    pub least: TownSize,
    pub templates: [Option<&'static str>; 4],
    pub labels: [Option<&'static str>; 4],
    pub end_on: bool,
    pub known: fn(&str) -> bool,
}

/// The town sizes, smallest first.
const SIZES: [TownSize; 4] = [
    TownSize::Hamlet,
    TownSize::Village,
    TownSize::Town,
    TownSize::City,
];

use BuildingUse as U;
use RoofShape::{Flat, Gable, Hip, Mansard};

const fn every(id: &'static str) -> [Option<&'static str>; 4] {
    [Some(id); 4]
}
const NONE4: [Option<&'static str>; 4] = [None; 4];

fn ends(s: &str, tail: &str) -> bool {
    s.ends_with(tail)
}
/// `^head.+tail$`.
fn framed(s: &str, head: &str, tail: &str) -> bool {
    s.len() > head.len() + tail.len() && s.starts_with(head) && s.ends_with(tail)
}

macro_rules! civic {
    ($label:expr, $kind:expr, $place:expr, $name:expr, $work:expr, $least:expr, $templates:expr, $known:expr) => {
        Civic {
            label: $label,
            kind: $kind,
            kinds: [None; 4],
            place: $place,
            name: $name,
            work: $work,
            least: $least,
            templates: $templates,
            labels: NONE4,
            end_on: false,
            known: $known,
        }
    };
}

/// The civic places, in the order a main town lays them.
pub static CIVIC: [Civic; 19] = [
    // (A hamlet's hall is its parish's, a village's its own.)
    Civic {
        kinds: [
            Some(k(U::Hall, [12.0, 12.0], [10.0, 10.0], [1.0, 1.0], &[Gable])),
            Some(k(U::Hall, [12.0, 12.0], [10.0, 10.0], [1.0, 1.0], &[Gable])),
            None,
            None,
        ],
        labels: [Some("Parish hall"), Some("Village hall"), None, None],
        ..civic!(
            "Town hall",
            k(
                U::Office,
                [16.0, 20.0],
                [12.0, 14.0],
                [3.0, 3.0],
                &[Hip, Mansard]
            ),
            PlaceKind::Office,
            |n| {
                let what =
                    ["Parish Hall", "Village Hall", "Town Hall", "Town Hall"][n.size as usize];
                format!("{} {what}", n.town)
            },
            &["politics"],
            TownSize::Hamlet,
            [
                Some("parishHall"),
                Some("parishHall"),
                Some("townHall"),
                Some("townHall")
            ],
            |s| ends(s, " Parish Hall") || ends(s, " Village Hall") || ends(s, " Town Hall")
        )
    },
    Civic {
        end_on: true,
        ..civic!(
            "Church",
            k(U::Church, [11.0, 13.0], [22.0, 28.0], [3.0, 3.0], &[Gable]),
            PlaceKind::Church,
            |n| format!("St {}'s Church", n.pick(&SAINTS)),
            &[],
            TownSize::Hamlet,
            every("church"),
            |s| framed(s, "St ", "'s Church")
        )
    },
    civic!(
        "School",
        k(
            U::School,
            [28.0, 36.0],
            [14.0, 18.0],
            [2.0, 2.0],
            &[Hip, Flat]
        ),
        PlaceKind::School,
        |n| format!("{} School", n.town),
        &["education"],
        TownSize::Village,
        every("school"),
        |s| ends(s, " School")
    ),
    civic!(
        "Police station",
        k(
            U::Office,
            [12.0, 16.0],
            [11.0, 13.0],
            [2.0, 3.0],
            &[Flat, Hip]
        ),
        PlaceKind::Office,
        |n| format!("{} Police Station", n.town),
        &["detective"],
        TownSize::Town,
        every("police"),
        |s| ends(s, " Police Station")
    ),
    civic!(
        "Fire station",
        k(U::Workshop, [16.0, 20.0], [14.0, 16.0], [2.0, 2.0], &[Flat]),
        PlaceKind::Workshop,
        |n| format!("{} Fire Station", n.town),
        &["firefighter"],
        TownSize::Town,
        every("fireStation"),
        |s| ends(s, " Fire Station")
    ),
    civic!(
        "Medical centre",
        k(
            U::Office,
            [14.0, 18.0],
            [11.0, 13.0],
            [2.0, 2.0],
            &[Flat, Hip]
        ),
        PlaceKind::Office,
        |n| format!("{} Medical Centre", n.street()),
        &["medicine"],
        TownSize::Town,
        every("medical"),
        |s| ends(s, " Medical Centre")
    ),
    civic!(
        "Leisure centre",
        k(U::Workshop, [22.0, 28.0], [16.0, 20.0], [2.0, 2.0], &[Flat]),
        PlaceKind::Workshop,
        |n| format!("{} Leisure Centre", n.town),
        &["sports"],
        TownSize::Town,
        every("leisure"),
        |s| ends(s, " Leisure Centre")
    ),
    civic!(
        "Bank",
        k(
            U::Office,
            [12.0, 16.0],
            [11.0, 13.0],
            [3.0, 4.0],
            &[Flat, Mansard]
        ),
        PlaceKind::Office,
        |n| format!("{} Bank", n.last()),
        &["finance", "business"],
        TownSize::Town,
        every("bank"),
        |s| ends(s, " Bank")
    ),
    civic!(
        "Newspaper",
        k(U::Office, [12.0, 16.0], [11.0, 13.0], [3.0, 4.0], &[Flat]),
        PlaceKind::Office,
        |n| format!("The {} Gazette", n.town),
        &["journalism", "tv", "influencer"],
        TownSize::Town,
        every("newspaper"),
        |s| framed(s, "The ", " Gazette")
    ),
    civic!(
        "Works",
        k(U::Office, [16.0, 22.0], [12.0, 15.0], [3.0, 5.0], &[Flat]),
        PlaceKind::Office,
        |n| format!("{} Works", n.street()),
        &["it", "science"],
        TownSize::Town,
        every("works"),
        |s| ends(s, " Works")
    ),
    civic!(
        "Solicitors",
        k(
            U::Office,
            [9.0, 12.0],
            [10.0, 12.0],
            [3.0, 3.0],
            &[Mansard, Gable]
        ),
        PlaceKind::Office,
        |n| {
            let a = n.last();
            format!("{a} & {} Solicitors", n.last())
        },
        &["law"],
        TownSize::Town,
        every("solicitors"),
        |s| ends(s, " Solicitors")
    ),
    civic!(
        "Army reserve centre",
        k(U::Office, [12.0, 16.0], [11.0, 13.0], [2.0, 2.0], &[Flat]),
        PlaceKind::Office,
        |_| "Army Reserve Centre".into(),
        &["military"],
        TownSize::Town,
        every("armyReserve"),
        |s| s.starts_with("Army Reserve Centre")
    ),
    civic!(
        "Garage",
        k(
            U::Workshop,
            [14.0, 18.0],
            [12.0, 14.0],
            [1.0, 2.0],
            &[Flat, Gable]
        ),
        PlaceKind::Workshop,
        |n| format!("{}'s Garage", n.last()),
        &["mechanics", "transport"],
        TownSize::Village,
        every("garage"),
        |s| ends(s, "'s Garage")
    ),
    civic!(
        "Builders",
        k(
            U::Workshop,
            [14.0, 18.0],
            [12.0, 14.0],
            [1.0, 2.0],
            &[Gable]
        ),
        PlaceKind::Workshop,
        |n| format!("{} Builders", n.last()),
        &["trades"],
        TownSize::Village,
        every("builders"),
        |s| ends(s, " Builders")
    ),
    civic!(
        "Studios",
        k(
            U::Workshop,
            [10.0, 14.0],
            [10.0, 12.0],
            [2.0, 2.0],
            &[Gable]
        ),
        PlaceKind::Workshop,
        |n| format!("{} Studios", n.street()),
        &["arts"],
        TownSize::Village,
        every("studios"),
        |s| ends(s, " Studios")
    ),
    civic!(
        "Inn",
        k(
            U::Restaurant,
            [12.0, 16.0],
            [12.0, 14.0],
            [2.0, 3.0],
            &[Gable, Hip]
        ),
        PlaceKind::Restaurant,
        |n| n.inn(),
        &["culinary", "hospitality", "music"],
        TownSize::Hamlet,
        every("inn"),
        // `/^The \S+ \S+$/`.
        |s| s.strip_prefix("The ").is_some_and(|r| {
            let parts: Vec<&str> = r.split(char::is_whitespace).collect();
            parts.len() == 2 && parts.iter().all(|p| !p.is_empty()) && r.split(' ').count() == 2
        })
    ),
    civic!(
        "Hotel",
        k(
            U::Restaurant,
            [16.0, 22.0],
            [12.0, 14.0],
            [3.0, 4.0],
            &[Mansard, Hip]
        ),
        PlaceKind::Restaurant,
        |n| format!("The {} Hotel", n.town),
        &["hospitality"],
        TownSize::Town,
        every("hotel"),
        |s| ends(s, " Hotel")
    ),
    Civic {
        labels: [Some("Village shop"), None, None, None],
        ..civic!(
            "Boutique",
            k(
                U::Shop,
                [8.0, 10.0],
                [10.0, 12.0],
                [2.0, 3.0],
                &[Gable, Mansard]
            ),
            PlaceKind::Shop,
            |n| {
                let hamlet = n.size == TownSize::Hamlet;
                let last = n.last();
                if hamlet {
                    format!("{last}'s Village Shop")
                } else {
                    format!("{last}'s Boutique")
                }
            },
            &["fashion", "retail"],
            TownSize::Hamlet,
            [
                Some("villageShop"),
                Some("boutique"),
                Some("boutique"),
                Some("boutique")
            ],
            |s| ends(s, "'s Village Shop") || ends(s, "'s Boutique")
        )
    },
    civic!(
        "Garden centre",
        k(
            U::Shop,
            [14.0, 20.0],
            [12.0, 16.0],
            [1.0, 1.0],
            &[Flat, Gable]
        ),
        PlaceKind::Shop,
        |n| format!("{} Garden Centre", n.town),
        &["nature", "retail"],
        TownSize::Village,
        every("gardenCentre"),
        |s| ends(s, " Garden Centre")
    ),
];

/// What a named place of the other kinds is (one that is no civic one).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ZoneKind {
    Shop,
    Cafe,
    Restaurant,
    Office,
    Workshop,
    Farm,
}

/// The kinds, in the TS's key order (`Object.keys(ZONE)`).
pub const ZONE_KINDS: [ZoneKind; 6] = [
    ZoneKind::Shop,
    ZoneKind::Cafe,
    ZoneKind::Restaurant,
    ZoneKind::Office,
    ZoneKind::Workshop,
    ZoneKind::Farm,
];

/// A kind of named place as lots: its layouts, its compact layouts, how it looks, how many a main town of each size has (`lots`) and every other area (`around`).
pub struct Zone {
    pub templates: &'static [&'static str],
    pub compact: &'static [&'static str],
    pub kind: Kind,
    pub lots: [[f64; 2]; 4],
    pub around: [f64; 2],
}

static ZONES: [Zone; 6] = [
    Zone {
        templates: &["shopSmall", "shopGoods"],
        compact: &["shopTiny"],
        kind: k(
            U::Shop,
            [10.0, 12.0],
            [10.0, 12.0],
            [2.0, 3.0],
            &[Gable, Flat, Mansard],
        ),
        lots: [[8.0, 12.0], [10.0, 14.0], [8.0, 13.0], [10.0, 14.0]],
        around: [0.0, 2.0],
    },
    Zone {
        templates: &["cafeSmall"],
        compact: &["cafeTiny"],
        kind: k(
            U::Cafe,
            [10.0, 12.0],
            [10.0, 12.0],
            [2.0, 3.0],
            &[Gable, Mansard],
        ),
        lots: [[3.0, 5.0], [4.0, 6.0], [4.0, 6.0], [5.0, 7.0]],
        around: [0.0, 2.0],
    },
    Zone {
        templates: &["restaurant"],
        compact: &["restaurantSmall"],
        kind: k(
            U::Restaurant,
            [13.0, 15.0],
            [12.0, 14.0],
            [2.0, 3.0],
            &[Gable, Hip],
        ),
        lots: [[1.0, 2.0], [1.0, 2.0], [1.0, 2.0], [2.0, 3.0]],
        around: [0.0, 0.0],
    },
    Zone {
        templates: &["officeSuite"],
        compact: &["officeSmall"],
        kind: k(
            U::Office,
            [15.0, 17.0],
            [12.0, 14.0],
            [2.0, 4.0],
            &[Flat, Mansard, Hip],
        ),
        lots: [[1.0, 3.0], [3.0, 5.0], [2.0, 4.0], [3.0, 5.0]],
        around: [0.0, 0.0],
    },
    Zone {
        templates: &["workshopUnit"],
        compact: &["workshopSmall"],
        kind: k(
            U::Workshop,
            [15.0, 17.0],
            [12.0, 14.0],
            [1.0, 2.0],
            &[Gable, Flat],
        ),
        lots: [[0.0, 2.0], [2.0, 4.0], [2.0, 4.0], [3.0, 5.0]],
        around: [0.0, 2.0],
    },
    Zone {
        templates: &["farmShop"],
        compact: &[],
        kind: k(U::Farm, [9.0, 11.0], [9.0, 11.0], [1.0, 2.0], &[Gable]),
        lots: [[0.0, 0.0]; 4],
        around: [0.0, 0.0],
    },
];

/// `ZONE[kind]`.
pub fn zone(kind: ZoneKind) -> &'static Zone {
    &ZONES[kind as usize]
}

impl ZoneKind {
    /// The place kind a named place of this kind is.
    pub fn place(self) -> PlaceKind {
        match self {
            ZoneKind::Shop => PlaceKind::Shop,
            ZoneKind::Cafe => PlaceKind::Cafe,
            ZoneKind::Restaurant => PlaceKind::Restaurant,
            ZoneKind::Office => PlaceKind::Office,
            ZoneKind::Workshop => PlaceKind::Workshop,
            ZoneKind::Farm => PlaceKind::Farm,
        }
    }
}

const SAINTS: [&str; 12] = [
    "Mary",
    "John",
    "Peter",
    "Michael",
    "Andrew",
    "James",
    "Anne",
    "Catherine",
    "Luke",
    "Margaret",
    "Martin",
    "Nicholas",
];
const SHOPS: [&str; 20] = [
    "Bakery",
    "Butcher",
    "Greengrocer",
    "Bookshop",
    "Hardware",
    "Chemist",
    "Florist",
    "Newsagent",
    "Toy Shop",
    "Deli",
    "Tailor",
    "Cobbler",
    "Fishmonger",
    "Gift Shop",
    "Bike Shop",
    "Record Shop",
    "Sweet Shop",
    "Wool Shop",
    "Antiques",
    "Opticians",
];
const CAFES: [&str; 6] = [
    "Tea Rooms",
    "Coffee House",
    "Café",
    "Kitchen",
    "Espresso Bar",
    "Tea Shop",
];
const INN_A: [&str; 10] = [
    "Red", "Golden", "Black", "White", "Green", "Old", "Royal", "Blue", "Silver", "Merry",
];
const INN_B: [&str; 12] = [
    "Lion", "Hart", "Swan", "Bell", "Crown", "Anchor", "Plough", "Fox", "Stag", "Oak", "Boar",
    "Hound",
];
const OFFICES: [&str; 4] = ["House", "Chambers", "Court", "Buildings"];
const WORKSHOPS: [&str; 8] = [
    "Joinery",
    "Pottery",
    "Forge",
    "Printworks",
    "Upholstery",
    "Glassworks",
    "Bike Repairs",
    "Smithy",
];

const fn hours(open: f64, close: f64, days: f64) -> Hours {
    Hours { open, close, days }
}

/// What a kind of place is open (minutes of the day, [open, close)) and on which days (bit 0 Monday); none for a park or the outdoors (`HOURS`).
pub fn kind_hours(kind: PlaceKind) -> Option<Hours> {
    Some(match kind {
        PlaceKind::Shop => hours(9.0 * 60.0, 18.0 * 60.0, 0b0111111 as f64),
        PlaceKind::Cafe => hours(7.0 * 60.0 + 30.0, 18.0 * 60.0, 0b1111111 as f64),
        PlaceKind::Restaurant => hours(12.0 * 60.0, 23.0 * 60.0, 0b1111111 as f64),
        PlaceKind::Office => hours(8.0 * 60.0, 18.0 * 60.0, 0b0011111 as f64),
        PlaceKind::School => hours(8.0 * 60.0, 16.0 * 60.0, 0b0011111 as f64),
        PlaceKind::Church => hours(8.0 * 60.0, 20.0 * 60.0, 0b1111111 as f64),
        PlaceKind::Workshop => hours(7.0 * 60.0 + 30.0, 17.0 * 60.0, 0b0111111 as f64),
        PlaceKind::Farm => hours(6.0 * 60.0, 20.0 * 60.0, 0b1111111 as f64),
        PlaceKind::Park | PlaceKind::Outdoor => return None,
    })
}
/// The sim's own shops: open as long as an outing may go there (`LOT_HOURS`).
pub const LOT_HOURS: Hours = hours(7.0 * 60.0, 23.0 * 60.0, 0b1111111 as f64);
/// The careers working at the sim's public places, by template (`LOT_WORK`).
pub fn lot_work(template: &str) -> &'static [&'static str] {
    match template {
        "cafe" => &["culinary", "hospitality"],
        "grocer" => &["retail"],
        "bakery" => &["culinary", "retail"],
        "market" => &["retail", "nature"],
        _ => &[],
    }
}
/// The careers working at a named place of a kind besides the civic ones (`KIND_WORK`).
pub fn kind_work(kind: PlaceKind) -> &'static [&'static str] {
    match kind {
        PlaceKind::Shop => &["retail"],
        PlaceKind::Cafe | PlaceKind::Restaurant => &["culinary", "hospitality"],
        PlaceKind::Office => &["business"],
        PlaceKind::Workshop => &["trades"],
        PlaceKind::Farm => &["nature"],
        _ => &[],
    }
}
/// The kinds of named place a building may be (not a park or the outdoors).
pub const PLACE_KINDS: [PlaceKind; 8] = [
    PlaceKind::Shop,
    PlaceKind::Cafe,
    PlaceKind::Restaurant,
    PlaceKind::Office,
    PlaceKind::School,
    PlaceKind::Church,
    PlaceKind::Workshop,
    PlaceKind::Farm,
];

/// Opening hours for a place where `work`'s careers work: `base`, widened to every shift of theirs.
pub fn hours_for<S: AsRef<str>>(base: &Hours, work: &[S], categories: &[CareerCategory]) -> Hours {
    let (mut open, mut close, mut days) = (base.open, base.close, base.days as i64);
    for id in work {
        let c = categories.iter().find(|k| k.id == id.as_ref());
        let shifts = c.and_then(|c| c.shift.as_ref()).into_iter().chain(
            c.into_iter()
                .flat_map(|c| c.tracks.iter().filter_map(|t| t.shift.as_ref())),
        );
        for shift in shifts {
            open = f64::min(open, client_base::js::round(shift.start * 60.0));
            close = f64::max(
                close,
                f64::min(
                    24.0 * 60.0,
                    client_base::js::round((shift.start + shift.hours) * 60.0),
                ),
            );
            for d in &shift.days {
                days |= 1i64 << ((*d as i64) & 31);
            }
        }
    }
    Hours {
        open,
        close,
        days: days as f64,
    }
}

/// Names for places, none twice (`namerFor`).
pub struct Namer<'a> {
    pub rand: &'a mut dyn FnMut() -> f64,
    /// The area's name.
    pub town: String,
    /// How big the main town is (a hamlet's area: as its main town).
    pub size: TownSize,
    last_names: &'a [String],
    streets: &'a [String],
    /// The names in use; `unique` adds to them.
    pub taken: &'a mut HashSet<String>,
}

/// The names for places in `town`, drawn from `rand`, none in `taken`.
pub fn namer_for<'a>(
    rand: &'a mut dyn FnMut() -> f64,
    town: &str,
    size: TownSize,
    last_names: &'a [String],
    streets: &'a [String],
    taken: &'a mut HashSet<String>,
) -> Namer<'a> {
    Namer {
        rand,
        town: town.into(),
        size,
        last_names,
        streets,
        taken,
    }
}

/// A street's last word that is its kind (" Lane" of "Mill Lane").
const STREET_WAYS: [&str; 21] = [
    "Street", "Road", "Lane", "Way", "Avenue", "Row", "Close", "Drive", "Hill", "Walk", "Crescent",
    "Place", "Gardens", "Terrace", "Parade", "Square", "Rise", "Green", "End", "Mews", "Court",
];

impl Namer<'_> {
    /// One of `list`, drawn from the namer's stream.
    pub fn pick<'l>(&mut self, list: &'l [&'l str]) -> &'l str {
        list[((self.rand)() * list.len() as f64).floor() as usize]
    }
    fn pick_owned(&mut self, list: &[String]) -> String {
        list[((self.rand)() * list.len() as f64).floor() as usize].clone()
    }
    /// A family name.
    pub fn last(&mut self) -> String {
        let l = self.last_names;
        self.pick_owned(l)
    }
    /// A street's own word ("Mill" of "Mill Lane, Ashby"), else the town's name.
    pub fn street(&mut self) -> String {
        if self.streets.is_empty() {
            return self.town.clone();
        }
        let s = self.streets;
        let name = self.pick_owned(s);
        let head = name.split(',').next().unwrap_or("");
        for w in STREET_WAYS {
            if let Some(rest) = head.strip_suffix(w).and_then(|r| r.strip_suffix(' ')) {
                return rest.into();
            }
        }
        head.into()
    }
    /// An inn's name.
    pub fn inn(&mut self) -> String {
        let a = self.pick(&INN_A);
        format!("The {a} {}", self.pick(&INN_B))
    }
    /// A name `draw` gives that no place has yet (drawn again a few times, then numbered); then taken.
    pub fn unique(&mut self, draw: &mut dyn FnMut(&mut Self) -> String) -> String {
        let mut name = draw(self);
        let mut k = 0;
        while k < 8 && self.taken.contains(&name) {
            name = draw(self);
            k += 1;
        }
        let mut out = name.clone();
        let mut k = 2;
        while self.taken.contains(&out) {
            out = format!("{name} {k}");
            k += 1;
        }
        self.taken.insert(out.clone());
        out
    }
}

/// What a card calls civic place `c` in a place of `size`.
pub fn civic_label(c: &Civic, size: TownSize) -> &'static str {
    c.labels[size as usize].unwrap_or(c.label)
}

/// How big area `area` of a town whose main town is `main` is: the main town its own size; any other area a village, no bigger than its main town.
pub fn area_size(main: TownSize, area: f64) -> TownSize {
    if area == 0.0 {
        main
    } else {
        SIZES[usize::min(main as usize, TownSize::Village as usize)]
    }
}

/// How big area `area` of `draft` is, for the civic places it is offered by hand and their names.
pub fn draft_area_size(draft: &NeighbourhoodDraft, area: f64) -> TownSize {
    let main = draft_size(draft);
    if area != 0.0 {
        return area_size(main, area);
    }
    let homes = draft
        .slots
        .iter()
        .filter(|s| s.kind == SlotKind::House && s.area.unwrap_or(0.0) == 0.0)
        .count();
    let grown = size_by_homes(homes as f64);
    if grown as usize > main as usize {
        grown
    } else {
        main
    }
}

/// Whether civic place `c` is for a bigger place than one of `size`.
pub fn civic_too_big(c: &Civic, size: TownSize) -> bool {
    c.least as usize > size as usize
}

/// The civic places `options` (indices into `CIVIC`) in the order they are offered to an area whose places employ `employed`.
pub fn by_need(options: &[usize], employed: &HashSet<String>) -> Vec<usize> {
    let need = |i: usize| {
        let work = CIVIC[i].work;
        let free = work.iter().filter(|w| !employed.contains(**w)).count();
        if free != 0 && free == work.len() {
            0
        } else if free != 0 {
            1
        } else {
            2
        }
    };
    let mut out = options.to_vec();
    out.sort_by_key(|&i| need(i));
    out
}

/// Which civic place `place` is (an index into `CIVIC`), or -1.
pub fn civic_of(place: Option<&TownPlace>) -> i32 {
    let Some(place) = place else { return -1 };
    CIVIC
        .iter()
        .position(|c| {
            c.place == place.kind
                && c.work.iter().enumerate().all(|(i, w)| {
                    place
                        .work
                        .as_ref()
                        .and_then(|v| v.get(i))
                        .is_some_and(|p| p == w)
                })
                && (c.known)(&place.name)
        })
        .map_or(-1, |i| i as i32)
}

/// One of `civic_choices`: its index into `CIVIC`, its card name, how big its building may be.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CivicChoice {
    pub index: usize,
    pub name: &'static str,
    pub w: [f64; 2],
    pub d: [f64; 2],
}

/// The civic places area `area` of `draft` does not have yet, of its size, for step 2's Lot tool, by need.
pub fn civic_choices(draft: &NeighbourhoodDraft, area: f64) -> Vec<CivicChoice> {
    let places: Vec<&TownPlace> = draft
        .open
        .as_ref()
        .and_then(|o| o.places.as_ref())
        .into_iter()
        .flatten()
        .filter(|p| p.area == area)
        .collect();
    let mut has: HashSet<i32> = places.iter().map(|p| civic_of(Some(p))).collect();
    for s in &draft.slots {
        if s.area.unwrap_or(0.0) == area
            && s.kind == SlotKind::Shop
            && let Some(PlaceWhat::Civic(c)) = place_of_template(&s.template)
        {
            has.insert(c as i32);
        }
    }
    let size = draft_area_size(draft, area);
    let open: Vec<usize> = (0..CIVIC.len())
        .filter(|&i| !has.contains(&(i as i32)) && !civic_too_big(&CIVIC[i], size))
        .collect();
    let employed: HashSet<String> = places
        .iter()
        .flat_map(|p| p.work.iter().flatten().cloned())
        .collect();
    by_need(&open, &employed)
        .into_iter()
        .map(|index| {
            let c = &CIVIC[index];
            CivicChoice {
                index,
                name: civic_label(c, size),
                w: c.kind.w,
                d: c.kind.d,
            }
        })
        .collect()
}

/// How big `draft`'s main town is (its place's and options' `civic`: the options' town).
pub fn draft_size(draft: &NeighbourhoodDraft) -> TownSize {
    let kind = place_of(draft.world.as_ref().map_or("country", |w| w.kind.as_str()));
    let options = draft
        .world
        .as_ref()
        .and_then(|w| w.options.as_ref())
        .map(PartialWorldOptions::from)
        .unwrap_or_default();
    options_for(kind, &options).town
}

/// A named place's name (not a civic one's).
pub fn place_name(kind: PlaceKind, n: &mut Namer) -> String {
    match kind {
        PlaceKind::Shop => {
            if (n.rand)() < 0.5 {
                let a = n.last();
                format!("{a}'s {}", n.pick(&SHOPS))
            } else {
                let a = n.street();
                format!("{a} {}", n.pick(&SHOPS))
            }
        }
        PlaceKind::Cafe => {
            if (n.rand)() < 0.5 {
                let a = n.last();
                format!("{a}'s {}", n.pick(&CAFES))
            } else {
                let a = n.street();
                format!("The {a} {}", n.pick(&CAFES))
            }
        }
        PlaceKind::Restaurant => n.inn(),
        PlaceKind::Office => {
            let a = n.street();
            format!("{a} {}", n.pick(&OFFICES))
        }
        PlaceKind::Workshop => {
            let a = n.last();
            format!("{a}'s {}", n.pick(&WORKSHOPS))
        }
        PlaceKind::School => format!("{} School", n.town),
        PlaceKind::Church => format!("St {}'s Church", n.pick(&SAINTS)),
        _ => format!("{} Farm", n.town),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::open_draft::OpenWorldDraft;
    use crate::place_lots::{lot_name, lot_place_kind, place_template, place_unit, slot_place};
    use crate::town_types::{PlotSlot, Templates, WorldInfo};
    use crate::world::tests::{content, rng, same};
    use client_base::protocol_town::TownArea;
    use serde_json::Value;
    use std::collections::BTreeMap;

    fn goldens() -> Value {
        serde_json::from_str(include_str!("../goldens/places.json")).unwrap()
    }
    fn from<T: serde::de::DeserializeOwned>(v: &Value) -> T {
        serde_json::from_value(v.clone()).unwrap()
    }
    pub(crate) fn templates() -> Templates {
        serde_json::from_str(&client_base::testing::public_file("content/houses.json")).unwrap()
    }
    fn what(v: &Value) -> PlaceWhat {
        match v.get("civic") {
            Some(c) => PlaceWhat::Civic(c.as_u64().unwrap() as usize),
            None => PlaceWhat::Zone(from(&v["zone"])),
        }
    }
    fn strings(v: &Value) -> Vec<String> {
        from(v)
    }

    /// A draft of `d`'s name, slots, world, areas and places (the rest of the draft as none).
    fn draft(d: &Value) -> NeighbourhoodDraft {
        NeighbourhoodDraft {
            name: from(&d["name"]),
            size: None,
            width: 0.0,
            depth: 0.0,
            slots: from(&d["slots"]),
            roads: vec![],
            greens: vec![],
            households: vec![],
            shells: None,
            residents_most: None,
            seed: None,
            world: Some(from::<WorldInfo>(&d["world"])),
            open: Some(OpenWorldDraft {
                areas: from(&d["areas"]),
                zones: vec![],
                water: vec![],
                pads: BTreeMap::new(),
                parking: vec![],
                car_parks: None,
                places: Some(from(&d["places"])),
                centre: None,
                high_streets: None,
                squares: None,
                relief: None,
                heights: None,
                land: None,
                plan: None,
                site: None,
                gentle: None,
                uses: None,
            }),
            diagnostics: None,
        }
    }

    // placeLots.test.ts "every civic place and every other kind has its layouts, each a named place's on a lot of its own".
    #[test]
    fn every_civic_place_and_every_other_kind_has_its_layouts() {
        let t = templates();
        let layouts: Vec<&str> = t
            .parks
            .iter()
            .filter(|p| p.kind == Some(crate::town_types::PublicKind::Place))
            .map(|p| p.id.as_str())
            .collect();
        assert!(layouts.len() >= 28);
        let mut used = HashSet::new();
        for (i, c) in CIVIC.iter().enumerate() {
            for size in SIZES {
                let id = place_template(PlaceWhat::Civic(i), size, &mut rng(1.0), false);
                assert!(layouts.contains(&id.as_str()), "{} in a {size:?}", c.label);
                assert_eq!(place_of_template(&id), Some(PlaceWhat::Civic(i)));
                used.insert(id);
            }
        }
        for k in ZONE_KINDS {
            for id in zone(k).templates.iter().chain(zone(k).compact) {
                assert!(layouts.contains(id), "{k:?}");
                assert_eq!(place_of_template(id), Some(PlaceWhat::Zone(k)));
                used.insert(id.to_string());
            }
        }
        assert_eq!(layouts.iter().filter(|p| !used.contains(**p)).count(), 0);
        for p in t
            .parks
            .iter()
            .filter(|p| p.kind == Some(crate::town_types::PublicKind::Place))
        {
            assert!(p.lot.is_some(), "{}", p.id);
        }
        // A hamlet's hall is the parish hall, a town's the town hall; a hamlet's shop the village shop.
        assert_eq!(
            place_template(PlaceWhat::Civic(0), TownSize::Hamlet, &mut rng(1.0), false),
            "parishHall"
        );
        assert_eq!(
            place_template(PlaceWhat::Civic(0), TownSize::City, &mut rng(1.0), false),
            "townHall"
        );
        let boutique = CIVIC.iter().position(|c| c.label == "Boutique").unwrap();
        assert_eq!(
            place_template(
                PlaceWhat::Civic(boutique),
                TownSize::Hamlet,
                &mut rng(1.0),
                false
            ),
            "villageShop"
        );
        for id in ["park", "market", "cafe", "grocer", "picnicMeadow"] {
            assert_eq!(place_of_template(id), None);
        }
    }

    // placeLots.test.ts "a lot made for a place is its layout's size, a shop, dressed as its kind and as tall as its real storeys, the same from the same draws".
    #[test]
    fn a_lot_made_for_a_place_is_its_layouts_size() {
        let t = templates();
        let all = (0..CIVIC.len())
            .map(PlaceWhat::Civic)
            .chain(ZONE_KINDS.map(PlaceWhat::Zone));
        for w in all {
            let u = place_unit(&t, w, TownSize::Town, &mut rng(7.0), false).unwrap();
            let p = t.parks.iter().find(|q| q.id == u.template).unwrap();
            let kind = match w {
                PlaceWhat::Zone(z) => zone(z).kind,
                PlaceWhat::Civic(c) => CIVIC[c].kind,
            };
            assert_eq!(u.kind, SlotKind::Shop);
            assert_eq!(
                [u.w.unwrap(), u.d.unwrap()],
                [p.lot.unwrap().width, p.lot.unwrap().depth]
            );
            let dress = u.dress.as_ref().unwrap();
            assert_eq!(dress.use_, kind.use_);
            assert_eq!(dress.storeys, if p.upper.is_some() { 2.0 } else { 1.0 });
            assert!(kind.roofs.contains(&dress.roof));
            assert_eq!(
                place_unit(&t, w, TownSize::Town, &mut rng(7.0), false).unwrap(),
                u
            );
        }
    }

    // placeLots.test.ts "a lot is named as its place, none twice".
    #[test]
    fn a_lot_is_named_as_its_place_none_twice() {
        let mut taken = HashSet::new();
        let (last, streets) = (
            vec!["Smith".to_string(), "Jones".into()],
            vec!["Mill Lane, Ashby".to_string()],
        );
        let mut rand = rng(3.0);
        let mut namer = namer_for(
            &mut rand,
            "Ashby",
            TownSize::Town,
            &last,
            &streets,
            &mut taken,
        );
        let school = CIVIC.iter().position(|c| c.label == "School").unwrap();
        let id = place_template(
            PlaceWhat::Civic(school),
            TownSize::Town,
            &mut rng(1.0),
            false,
        );
        assert_eq!(lot_name(&id, &mut namer).as_deref(), Some("Ashby School"));
        assert_eq!(
            lot_name("school", &mut namer).as_deref(),
            Some("Ashby School 2")
        );
        assert!(lot_name("shopSmall", &mut namer).is_some());
        assert_eq!(lot_name("grocer", &mut namer), None);
        assert!(taken.contains("Ashby School"));
    }

    // placeLots.test.ts "a public lot's place is the one the generator gives it, called as its lot is" and "a civic
    // place's lot keeps its kind's hours, widened to its careers' shifts", on the TS's own generated hamlet (and a
    // farmland village) from `goldens/places.json`.
    #[test]
    fn a_public_lots_place_is_the_one_the_generator_gives_it() {
        let g = goldens();
        let t = templates();
        let c = content();
        for d in g["drafts"].as_array().unwrap() {
            let slots: Vec<PlotSlot> = from(&d["slots"]);
            let areas: Vec<TownArea> = from(&d["areas"]);
            let places: Vec<TownPlace> = from(&d["places"]);
            let name = d["name"].as_str().unwrap();
            let lots: Vec<&PlotSlot> = slots
                .iter()
                .filter(|s| s.kind != SlotKind::House && s.kind != SlotKind::Flats)
                .collect();
            assert!(!lots.is_empty());
            let office = places
                .iter()
                .position(|p| p.area == 0.0 && p.kind == PlaceKind::Office);
            for (i, s) in lots.iter().enumerate() {
                let made = slot_place(name, &areas, &t, &c.career_categories, s, None);
                same(&format!("made {i}"), &made, &d["made"][i]);
                same("kind", &lot_place_kind(s.kind, &s.template), &d["kinds"][i]);
                let had = places.iter().position(|p| p.plot == s.index).unwrap();
                if Some(had) == office {
                    let mw = made.work.clone().unwrap_or_default();
                    assert_eq!(&places[had].work.clone().unwrap()[..mw.len()], &mw[..]);
                    assert!(
                        places[had].hours.as_ref().unwrap().open
                            <= made.hours.as_ref().unwrap().open
                    );
                } else {
                    assert_eq!(
                        made,
                        TownPlace {
                            name: s.name.clone(),
                            ..places[had].clone()
                        }
                    );
                }
                assert_eq!(lot_place_kind(s.kind, &s.template), places[had].kind);
                // With a namer, a name another place has is made the area's (and numbered past that).
                let area_name = areas
                    .get(s.area.unwrap_or(0.0) as usize)
                    .map_or(name, |a| a.name.as_str());
                let mut taken: HashSet<String> = [
                    s.name.clone(),
                    format!(
                        "{area_name} {}",
                        s.name.strip_prefix("The ").unwrap_or(&s.name)
                    ),
                ]
                .into();
                let smith = vec!["Smith".to_string()];
                let mut rand = rng(1.0);
                let mut namer = namer_for(
                    &mut rand,
                    "Ashby",
                    TownSize::Hamlet,
                    &smith,
                    &[],
                    &mut taken,
                );
                same(
                    "named",
                    &slot_place(name, &areas, &t, &c.career_categories, s, Some(&mut namer)),
                    &d["named"][i],
                );
            }
            let dr = draft(d);
            for a in [0, 1] {
                same(
                    &format!("choices {a}"),
                    &civic_choices(&dr, a as f64),
                    &d["choices"][a],
                );
            }
            for a in [0, 1, 2] {
                same(
                    "areaSize",
                    &draft_area_size(&dr, a as f64),
                    &d["areaSizes"][a],
                );
            }
            for (i, p) in places.iter().enumerate() {
                assert_eq!(
                    civic_of(Some(p)) as i64,
                    d["civicOf"][i].as_i64().unwrap(),
                    "{}",
                    p.name
                );
            }
            same("size", &draft_size(&dr), &d["size"]);
        }
        // A school's hours: its kind's, widened to its careers' shifts, not the sim's own shops'.
        let hours = hours_for(
            &kind_hours(PlaceKind::School).unwrap(),
            &["education"],
            &c.career_categories,
        );
        assert_ne!(
            hours,
            hours_for(&LOT_HOURS, &["education"], &c.career_categories)
        );
    }

    // not ported: placeLots.test.ts "a layout's storey above goes on the town's next rows, with stairs up to it, and the
    // town file has the looks and the hours" needs `town.ts` `layoutTown`, `assembleTown`, `vacantSlots` (G-06).
    // not ported: placeLots.slow.test.ts needs `generateWorld` (`macro.ts`, G-07); its draws are checked on the TS's
    // generated drafts above.

    /// Layouts, units, names, hours, `by_need`, `area_size` against `goldens/places.json` (`goldens/g02.ts`).
    #[test]
    fn places_match_the_goldens() {
        let g = goldens();
        let t = templates();
        let c = content();
        for e in g["templates"].as_array().unwrap() {
            let size: TownSize = from(&e["size"]);
            let id = match e.get("civic") {
                Some(i) => place_template(
                    PlaceWhat::Civic(i.as_u64().unwrap() as usize),
                    size,
                    &mut rng(i.as_f64().unwrap()),
                    false,
                ),
                None => {
                    let z: ZoneKind = from(&e["zone"]);
                    let compact = e["compact"].as_bool().unwrap();
                    place_template(
                        PlaceWhat::Zone(z),
                        size,
                        &mut rng(z as usize as f64 + 3.0),
                        compact,
                    )
                }
            };
            assert_eq!(id, e["id"], "{e}");
        }
        for e in g["ofTemplate"].as_array().unwrap() {
            same(
                &e[0].to_string(),
                &place_of_template(e[0].as_str().unwrap()),
                &e[1],
            );
        }
        for e in g["units"].as_array().unwrap() {
            let size: TownSize = from(&e["size"]);
            let w = what(e);
            let (seed, compact) = match w {
                PlaceWhat::Civic(i) => (i as f64 + 11.0, false),
                PlaceWhat::Zone(_) => (9.0, e["compact"].as_bool().unwrap()),
            };
            same(
                &format!("unit {e}"),
                &place_unit(&t, w, size, &mut rng(seed), compact).unwrap(),
                &e["unit"],
            );
        }
        for e in g["lotNames"].as_array().unwrap() {
            let size: TownSize = from(&e["size"]);
            let mut taken: HashSet<String> = ["Ashby School".to_string()].into();
            let last = strings(&serde_json::json!(["Smith", "Jones", "Patel"]));
            let streets = strings(&serde_json::json!([
                "Mill Lane, Ashby",
                "Orchard Way",
                "Kiln Close"
            ]));
            let mut rand = rng(size as usize as f64 + 21.0);
            let mut namer = namer_for(&mut rand, "Ashby", size, &last, &streets, &mut taken);
            for n in e["names"].as_array().unwrap() {
                same(
                    &format!("{size:?} {n}"),
                    &lot_name(n[0].as_str().unwrap(), &mut namer),
                    &n[1],
                );
            }
            for (k, n) in PLACE_KINDS.iter().zip(e["kinds"].as_array().unwrap()) {
                assert_eq!(place_name(*k, &mut namer), n[1], "{k:?}");
            }
            let mut want: Vec<String> = strings(&e["taken"]);
            let mut got: Vec<String> = taken.into_iter().collect();
            want.sort();
            got.sort();
            assert_eq!(got, want);
        }
        for e in g["hours"].as_array().unwrap() {
            let w: Vec<String> = strings(&e["work"]);
            same(
                "shop",
                &hours_for(
                    &kind_hours(PlaceKind::Shop).unwrap(),
                    &w,
                    &c.career_categories,
                ),
                &e["shop"],
            );
            let both = [w[0].clone(), "law".into()];
            same(
                "office",
                &hours_for(
                    &kind_hours(PlaceKind::Office).unwrap(),
                    &both,
                    &c.career_categories,
                ),
                &e["office"],
            );
        }
        let employed: HashSet<String> =
            ["politics", "finance", "culinary"].map(String::from).into();
        same(
            "need",
            &by_need(&[0, 1, 2, 3, 7, 8, 15, 18], &employed),
            &g["need"],
        );
        for e in g["areaSize"].as_array().unwrap() {
            same(
                "areaSize",
                &area_size(from(&e[0]), e[1].as_f64().unwrap()),
                &e[2],
            );
        }
    }
}
