//! The shareable world code: a port of web/src/game/worldCode.ts (W0-049).

use client_base::js;
use client_base::protocol_town::{Hills, LandSize, TownSize, Villages, Woods};

/// A place a world is set in (`game/world.ts` `WorldKind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WorldKind {
    Country,
    Farm,
    Seaside,
    Lakeside,
    River,
    Mountain,
    Forest,
    Heath,
    Island,
}

/// The places, in the order step 1 lists them (`game/world.ts` `WORLD_KINDS`).
pub const WORLD_KINDS: [WorldKind; 9] = [
    WorldKind::Country,
    WorldKind::Farm,
    WorldKind::Seaside,
    WorldKind::Lakeside,
    WorldKind::River,
    WorldKind::Mountain,
    WorldKind::Forest,
    WorldKind::Heath,
    WorldKind::Island,
];

impl WorldKind {
    /// The word the code (and the TS) writes for the place.
    pub fn as_str(self) -> &'static str {
        match self {
            WorldKind::Country => "country",
            WorldKind::Farm => "farm",
            WorldKind::Seaside => "seaside",
            WorldKind::Lakeside => "lakeside",
            WorldKind::River => "river",
            WorldKind::Mountain => "mountain",
            WorldKind::Forest => "forest",
            WorldKind::Heath => "heath",
            WorldKind::Island => "island",
        }
    }
}

/// What a world code names (the TS interface `WorldCode`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldCode {
    pub kind: WorldKind,
    pub size: LandSize,
    pub hills: Hills,
    pub woods: Woods,
    /// The land's seed.
    pub seed: f64,
    pub town: Option<TownSize>,
    pub villages: Option<Villages>,
    /// The town's own seed, if not the land's.
    pub town_seed: Option<f64>,
    /// The people's own seed (`people.ts` `peopleStreams`), if not drawn from the town's.
    pub people_seed: Option<f64>,
}

/// What `readCode` gives: a whole code, or (for a bare number) the land's seed alone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ReadCode {
    Code(WorldCode),
    Seed(f64),
}

/// Each flag's letters, in the flags' order.
const SIZES: [(LandSize, char); 3] = [
    (LandSize::Small, 's'),
    (LandSize::Medium, 'm'),
    (LandSize::Large, 'l'),
];
const HILLS: [(Hills, char); 4] = [
    (Hills::Flat, 'f'),
    (Hills::Rolling, 'r'),
    (Hills::Hilly, 'h'),
    (Hills::Mountains, 'm'),
];
const WOODS: [(Woods, char); 3] = [(Woods::Open, 'o'), (Woods::Some, 's'), (Woods::Wooded, 'w')];
const TOWNS: [(TownSize, char); 4] = [
    (TownSize::Hamlet, 'h'),
    (TownSize::Village, 'v'),
    (TownSize::Town, 't'),
    (TownSize::City, 'c'),
];
const VILLAGES: [(Villages, char); 3] = [
    (Villages::None, 'n'),
    (Villages::Few, 'f'),
    (Villages::Many, 'm'),
];
/// A flag left unchosen.
const UNSET: char = '_';
/// The largest seed (seeds are unsigned 32-bit).
const SEED_MOST: f64 = 4294967295.0;

fn letter_of<T: Copy + PartialEq>(table: &[(T, char)], value: T) -> char {
    table
        .iter()
        .find(|(k, _)| *k == value)
        .map(|(_, c)| *c)
        .unwrap_or(UNSET)
}

/// The value a flag's letter stands for in `table`, if any.
fn value_of<T: Copy>(table: &[(T, char)], letter: Option<char>) -> Option<T> {
    table
        .iter()
        .find(|(_, c)| Some(*c) == letter)
        .map(|(k, _)| *k)
}

/// A seed written in base 36; None: not a seed.
fn seed_of(text: &str) -> Option<f64> {
    let n = text.chars().count();
    if !(1..=7).contains(&n)
        || !text
            .chars()
            .all(|c| c.is_ascii_digit() || c.is_ascii_lowercase())
    {
        return None;
    }
    let n = js::parse_int(text, 36);
    if n <= SEED_MOST { Some(n) } else { None }
}

fn written(seed: f64) -> String {
    js::to_radix(js::to_uint32(seed) as u64, 36)
}

/// `code` as one line (see the top of this file).
pub fn write_code(code: &WorldCode) -> String {
    let mut flags = String::new();
    flags.push(letter_of(&SIZES, code.size));
    flags.push(letter_of(&HILLS, code.hills));
    flags.push(letter_of(&WOODS, code.woods));
    flags.push(code.town.map_or(UNSET, |t| letter_of(&TOWNS, t)));
    flags.push(code.villages.map_or(UNSET, |v| letter_of(&VILLAGES, v)));
    let flags = flags.trim_end_matches('_');
    let mut seeds = vec![
        written(code.seed),
        code.town_seed.map_or(String::new(), written),
        code.people_seed.map_or(String::new(), written),
    ];
    while seeds.len() > 1 && seeds[seeds.len() - 1].is_empty() {
        seeds.pop();
    }
    let mut parts = vec![code.kind.as_str().to_string(), flags.to_string()];
    parts.extend(seeds);
    parts.join("-")
}

/// The code `text` writes (`write_code`; any case, spaces round it ignored). A bare number (in
/// decimal, as the older seed field took it) is the land's seed alone: the rest stays as the player
/// has it. None: not a code.
pub fn read_code(text: &str) -> Option<ReadCode> {
    let line = text.trim().to_lowercase();
    if !line.is_empty() && line.chars().all(|c| c.is_ascii_digit()) {
        let seed = js::to_number(&line);
        return if seed <= SEED_MOST {
            Some(ReadCode::Seed(seed))
        } else {
            None
        };
    }
    let parts: Vec<&str> = line.split('-').collect();
    if parts.len() < 3 || parts.len() > 5 {
        return None;
    }
    let kind = parts[0];
    let flags: Vec<char> = parts[1].chars().collect();
    let seed_texts = &parts[2..];
    let kind = WORLD_KINDS.iter().find(|k| k.as_str() == kind).copied()?;
    if flags.len() < 3 || flags.len() > 5 {
        return None;
    }
    let size = value_of(&SIZES, Some(flags[0]))?;
    let hills = value_of(&HILLS, Some(flags[1]))?;
    let woods = value_of(&WOODS, Some(flags[2]))?;
    let town = match flags.get(3) {
        None | Some('_') => None,
        Some(c) => Some(value_of(&TOWNS, Some(*c))?),
    };
    let villages = match flags.get(4) {
        None | Some('_') => None,
        Some(c) => Some(value_of(&VILLAGES, Some(*c))?),
    };
    // (A town's seed left out between the land's and the people's is an empty part; the last never is.)
    let seed = seed_of(seed_texts[0])?;
    if seed_texts[seed_texts.len() - 1].is_empty() {
        return None;
    }
    let part = |i: usize| -> Result<Option<f64>, ()> {
        match seed_texts.get(i) {
            Some(t) if !t.is_empty() => seed_of(t).map(Some).ok_or(()),
            _ => Ok(None),
        }
    };
    let town_seed = part(1).ok()?;
    let people_seed = part(2).ok()?;
    Some(ReadCode::Code(WorldCode {
        kind,
        size,
        hills,
        woods,
        seed,
        town,
        villages,
        town_seed,
        people_seed,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[allow(clippy::too_many_arguments)]
    fn wc(
        kind: WorldKind,
        size: LandSize,
        hills: Hills,
        woods: Woods,
        seed: f64,
        town: Option<TownSize>,
        villages: Option<Villages>,
        town_seed: Option<f64>,
        people_seed: Option<f64>,
    ) -> WorldCode {
        WorldCode {
            kind,
            size,
            hills,
            woods,
            seed,
            town,
            villages,
            town_seed,
            people_seed,
        }
    }

    fn codes() -> Vec<WorldCode> {
        use WorldKind::*;
        vec![
            wc(
                River,
                LandSize::Medium,
                Hills::Hilly,
                Woods::Some,
                123456.0,
                None,
                None,
                None,
                None,
            ),
            wc(
                Island,
                LandSize::Large,
                Hills::Flat,
                Woods::Wooded,
                4294967295.0,
                Some(TownSize::City),
                Some(Villages::Many),
                Some(47.0),
                Some(7.0),
            ),
            wc(
                Country,
                LandSize::Small,
                Hills::Mountains,
                Woods::Open,
                0.0,
                None,
                Some(Villages::Few),
                None,
                None,
            ),
            wc(
                Heath,
                LandSize::Small,
                Hills::Rolling,
                Woods::Some,
                99.0,
                Some(TownSize::Hamlet),
                None,
                None,
                None,
            ),
            wc(
                Farm,
                LandSize::Medium,
                Hills::Flat,
                Woods::Open,
                5.0,
                None,
                None,
                None,
                Some(12.0),
            ),
            wc(
                Lakeside,
                LandSize::Large,
                Hills::Hilly,
                Woods::Wooded,
                5.0,
                None,
                None,
                Some(6.0),
                None,
            ),
        ]
    }

    #[test]
    fn written_and_read_back_the_same() {
        for code in codes() {
            assert_eq!(read_code(&write_code(&code)), Some(ReadCode::Code(code)));
        }
    }

    #[test]
    fn written_short() {
        let c = codes();
        assert_eq!(
            write_code(&c[0]),
            format!("river-mhs-{}", js::to_radix(123456, 36))
        );
        assert_eq!(write_code(&c[1]), "island-lfwcm-1z141z3-1b-7");
        assert_eq!(write_code(&c[2]), "country-smo_f-0");
        assert_eq!(write_code(&c[4]), "farm-mfo-5--c");
    }

    #[test]
    fn any_case_spaces_round_it() {
        assert_eq!(
            read_code("  ISLAND-LFWCM-1Z141Z3-1B-7 "),
            Some(ReadCode::Code(codes()[1]))
        );
    }

    #[test]
    fn a_bare_number_is_the_seed_alone() {
        assert_eq!(read_code("4242"), Some(ReadCode::Seed(4242.0)));
        assert_eq!(read_code(" 0 "), Some(ReadCode::Seed(0.0)));
        assert_eq!(read_code("4294967296"), None);
    }

    #[test]
    fn not_a_code() {
        for text in [
            "",
            "river",
            "river-mhs",
            "moon-mhs-1",
            "river-xhs-1",
            "river-mh-1",
            "river-mhsq-1",
            "river-mhs_x-1",
            "river-mhs-1-",
            "river-mhs-!",
            "river-mhs-1-2-3-4",
            "river-mhs-zzzzzzzz",
        ] {
            assert_eq!(read_code(text), None, "{text}");
        }
    }

    // not ported: worldCode.test.ts "land sizes" (sizeFor, townFits) need world.ts (not in W0-049)
}
