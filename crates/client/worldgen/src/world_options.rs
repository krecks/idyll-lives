//! World option rows and the bench flag parser: a port of web/src/game/worldOptions.ts (W0-048).

use client_base::js::number_to_string;
use client_base::protocol_town::{Hills, LandSize, TownSize, Villages, Woods, WorldOptions};

/// `Partial<WorldOptions>`: every option may be missing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PartialWorldOptions {
    pub town: Option<TownSize>,
    pub villages: Option<Villages>,
    pub hills: Option<Hills>,
    pub woods: Option<Woods>,
    pub size: Option<LandSize>,
}

impl From<&WorldOptions> for PartialWorldOptions {
    fn from(o: &WorldOptions) -> Self {
        Self {
            town: Some(o.town),
            villages: Some(o.villages),
            hills: Some(o.hills),
            woods: Some(o.woods),
            size: o.size,
        }
    }
}

/// The options step 1 offers as a row of choices (the land's size is not among them: some of its choices may be ruled out, `world.ts` `townFits`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChoiceKey {
    Town,
    Villages,
    Hills,
    Woods,
}

impl ChoiceKey {
    /// The option's name as the tools write it.
    pub fn name(self) -> &'static str {
        match self {
            ChoiceKey::Town => "town",
            ChoiceKey::Villages => "villages",
            ChoiceKey::Hills => "hills",
            ChoiceKey::Woods => "woods",
        }
    }
}

/// One choice of an option: its value (as written in the options list) and its label.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    pub value: &'static str,
    pub label: &'static str,
}

const fn c(value: &'static str, label: &'static str) -> Choice {
    Choice { value, label }
}

/// One option: what step 1 calls it, and its choices in order, each with its label.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OptionField {
    pub key: ChoiceKey,
    pub label: &'static str,
    pub choices: &'static [Choice],
}

/// The options, in the order step 1 shows them.
pub const OPTION_FIELDS: [OptionField; 4] = [
    OptionField {
        key: ChoiceKey::Town,
        label: "Town",
        choices: &[
            c("hamlet", "Hamlet"),
            c("village", "Village"),
            c("town", "Town"),
            c("city", "City"),
        ],
    },
    OptionField {
        key: ChoiceKey::Villages,
        label: "Villages",
        choices: &[c("none", "None"), c("few", "Few"), c("many", "Many")],
    },
    OptionField {
        key: ChoiceKey::Hills,
        label: "Hills",
        choices: &[
            c("flat", "Flat"),
            c("rolling", "Rolling"),
            c("hilly", "Hilly"),
            c("mountains", "Mountains"),
        ],
    },
    OptionField {
        key: ChoiceKey::Woods,
        label: "Woods",
        choices: &[c("open", "Open"), c("some", "Some"), c("wooded", "Wooded")],
    },
];

/// The land's size field: its key is always `size`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SizeField {
    pub key: &'static str,
    pub label: &'static str,
    pub choices: &'static [Choice],
}

/// The land's size as step 1 offers it, apart from the rows of choices (`world.ts` `LAND_SIZE`: a
/// town and villages too big for a size rule it out, `townFits`).
pub const SIZE_FIELD: SizeField = SizeField {
    key: "size",
    label: "Size",
    choices: &[
        c("small", "Small"),
        c("medium", "Medium"),
        c("large", "Large"),
    ],
};

/// Sets option `key` to `value` if `value` is one of its choices; false if the option or the choice is unknown.
fn set_named(out: &mut PartialWorldOptions, key: &str, value: &str) -> bool {
    match key {
        "town" => {
            let v = match value {
                "hamlet" => TownSize::Hamlet,
                "village" => TownSize::Village,
                "town" => TownSize::Town,
                "city" => TownSize::City,
                _ => return false,
            };
            out.town = Some(v);
        }
        "villages" => {
            let v = match value {
                "none" => Villages::None,
                "few" => Villages::Few,
                "many" => Villages::Many,
                _ => return false,
            };
            out.villages = Some(v);
        }
        "hills" => {
            let v = match value {
                "flat" => Hills::Flat,
                "rolling" => Hills::Rolling,
                "hilly" => Hills::Hilly,
                "mountains" => Hills::Mountains,
                _ => return false,
            };
            out.hills = Some(v);
        }
        "woods" => {
            let v = match value {
                "open" => Woods::Open,
                "some" => Woods::Some,
                "wooded" => Woods::Wooded,
                _ => return false,
            };
            out.woods = Some(v);
        }
        "size" => {
            let v = match value {
                "small" => LandSize::Small,
                "medium" => LandSize::Medium,
                "large" => LandSize::Large,
                _ => return false,
            };
            out.size = Some(v);
        }
        _ => return false,
    }
    true
}

/// Options from a list such as `town:city,villages:many,size:large` (or `town=city`, as the bench
/// tools take them). An entry that names no option or no choice of it is left out, and told to `bad` if given.
pub fn parse_options(
    text: Option<&str>,
    mut bad: Option<&mut dyn FnMut(&str)>,
) -> PartialWorldOptions {
    let mut out = PartialWorldOptions::default();
    for entry in text
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let mut parts = entry.split([':', '=']).map(str::trim);
        let key = parts.next().unwrap_or("");
        let ok = match parts.next() {
            Some(value) => set_named(&mut out, key, value),
            None => false,
        };
        if !ok
            && let Some(f) = bad.as_mut() {
                f(entry);
            }
    }
    out
}

/// The same options, the land's size among them (missing ones only equal missing ones).
pub fn same_options(a: Option<&PartialWorldOptions>, b: Option<&PartialWorldOptions>) -> bool {
    let d = PartialWorldOptions::default();
    a.unwrap_or(&d) == b.unwrap_or(&d)
}

fn town_name(t: TownSize) -> &'static str {
    match t {
        TownSize::Hamlet => "a hamlet",
        TownSize::Village => "a village",
        TownSize::Town => "a town",
        TownSize::City => "a city",
    }
}

/// What `worldLine` reads: a world's homes, villages, land size, main town and neighbour cap.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldLineInput {
    pub homes: f64,
    pub villages: f64,
    pub width: f64,
    pub depth: f64,
    pub town: Option<TownSize>,
    pub cap: f64,
}

/// A world in a line (step 1's hint): its homes, what its main town is and how many villages lie
/// round it, how big its land is, and the neighbours it can have at most (`cap`), said only when
/// its homes, all but the player's, could hold that many.
pub fn world_line(w: &WorldLineInput) -> String {
    let homes = format!(
        "{} {} in {}",
        number_to_string(w.homes),
        if w.homes == 1.0 { "home" } else { "homes" },
        town_name(w.town.unwrap_or(TownSize::Town))
    );
    // (Its villages round it: "more" after a village, so it doesn't read as "a village and 2 villages".)
    let more = if w.town == Some(TownSize::Village) {
        "more "
    } else {
        ""
    };
    let villages = if w.villages != 0.0 && !w.villages.is_nan() {
        format!(
            " and {} {}{} round it",
            number_to_string(w.villages),
            more,
            if w.villages == 1.0 {
                "village"
            } else {
                "villages"
            }
        )
    } else {
        String::new()
    };
    let room = if w.homes - 1.0 >= w.cap {
        format!(" · up to {}\u{a0}neighbours", number_to_string(w.cap))
    } else {
        String::new()
    };
    // (The land's size kept on one line.)
    format!(
        "{homes}{villages} · {}\u{a0}×\u{a0}{}\u{a0}m{room}",
        number_to_string(w.width),
        number_to_string(w.depth)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn po(
        town: Option<TownSize>,
        villages: Option<Villages>,
        hills: Option<Hills>,
        woods: Option<Woods>,
    ) -> PartialWorldOptions {
        PartialWorldOptions {
            town,
            villages,
            hills,
            woods,
            size: None,
        }
    }

    #[test]
    fn read_from_a_list_with_colon_or_equals() {
        assert_eq!(
            parse_options(Some("town:city,villages:many"), None),
            po(Some(TownSize::City), Some(Villages::Many), None, None)
        );
        assert_eq!(
            parse_options(Some(" town=hamlet , hills=mountains,woods:wooded "), None),
            po(
                Some(TownSize::Hamlet),
                None,
                Some(Hills::Mountains),
                Some(Woods::Wooded)
            )
        );
        assert_eq!(
            parse_options(Some(""), None),
            PartialWorldOptions::default()
        );
        assert_eq!(parse_options(None, None), PartialWorldOptions::default());
    }

    #[test]
    fn an_unknown_option_or_choice_is_left_out_and_told() {
        let mut bad: Vec<String> = Vec::new();
        let mut f = |e: &str| bad.push(e.to_string());
        let got = parse_options(
            Some("town:metropolis,size:big,villages:few,hills"),
            Some(&mut f),
        );
        assert_eq!(got, po(None, Some(Villages::Few), None, None));
        assert_eq!(bad, vec!["town:metropolis", "size:big", "hills"]);
    }

    #[test]
    fn every_choice_of_every_option_reads_back() {
        for f in OPTION_FIELDS.iter() {
            for ch in f.choices {
                let got = parse_options(Some(&format!("{}:{}", f.key.name(), ch.value)), None);
                let mut want = PartialWorldOptions::default();
                assert!(set_named(&mut want, f.key.name(), ch.value));
                assert_eq!(got, want);
                assert_ne!(got, PartialWorldOptions::default());
            }
        }
        for ch in SIZE_FIELD.choices {
            assert_ne!(
                parse_options(Some(&format!("size:{}", ch.value)), None).size,
                None
            );
        }
    }

    #[test]
    fn the_same_options_whatever_their_order() {
        let full = po(
            Some(TownSize::Town),
            Some(Villages::Few),
            Some(Hills::Flat),
            Some(Woods::Open),
        );
        assert!(same_options(Some(&full), Some(&full)));
        let town = po(Some(TownSize::Town), None, None, None);
        let city = po(Some(TownSize::City), None, None, None);
        assert!(!same_options(Some(&town), Some(&city)));
        assert!(same_options(None, None));
        assert!(!same_options(None, Some(&town)));
    }

    fn line(
        homes: f64,
        villages: f64,
        width: f64,
        depth: f64,
        town: Option<TownSize>,
        cap: f64,
    ) -> String {
        world_line(&WorldLineInput {
            homes,
            villages,
            width,
            depth,
            town,
            cap,
        })
        .replace('\u{a0}', " ")
    }

    #[test]
    fn a_hamlet_alone_too_few_homes_for_the_cap() {
        assert_eq!(
            line(24.0, 0.0, 640.0, 640.0, Some(TownSize::Hamlet), 220.0),
            "24 homes in a hamlet · 640 × 640 m"
        );
    }

    #[test]
    fn a_town_with_villages_and_room_for_the_cap() {
        assert_eq!(
            line(344.0, 6.0, 960.0, 960.0, Some(TownSize::Town), 220.0),
            "344 homes in a town and 6 villages round it · 960 × 960 m · up to 220 neighbours"
        );
        assert_eq!(
            line(221.0, 1.0, 896.0, 832.0, Some(TownSize::City), 220.0),
            "221 homes in a city and 1 village round it · 896 × 832 m · up to 220 neighbours"
        );
        assert_eq!(
            line(129.0, 2.0, 768.0, 768.0, Some(TownSize::Village), 220.0),
            "129 homes in a village and 2 more villages round it · 768 × 768 m"
        );
        assert_eq!(
            line(220.0, 0.0, 896.0, 832.0, Some(TownSize::City), 220.0),
            "220 homes in a city · 896 × 832 m"
        );
    }

    #[test]
    fn a_world_from_before_options_is_a_town() {
        assert_eq!(
            line(1.0, 0.0, 576.0, 576.0, None, 220.0),
            "1 home in a town · 576 × 576 m"
        );
    }
}
