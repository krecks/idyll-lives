//! Clock, money, labels, relationship words: a port of web/src/ui/format.ts, web/src/ui/relationship.ts (W0-112).

use client_base::js;
use client_base::protocol_ui::{Kin, RelationshipView};

fn pad2(s: String) -> String {
    if s.chars().count() < 2 {
        format!("0{s}")
    } else {
        s
    }
}

/// A minute of the day as a clock: "07:05", or "7:05 AM" with `h24` false.
pub fn clock(minute: f64, h24: bool) -> String {
    let m = minute.floor();
    let hours = (m / 60.0).floor();
    let mins = pad2(js::number_to_string(m % 60.0));
    if h24 {
        return format!("{}:{mins}", pad2(js::number_to_string(hours)));
    }
    let h12 = hours % 12.0;
    let h12 = if h12 == 0.0 || h12.is_nan() {
        12.0
    } else {
        h12
    };
    format!(
        "{}:{mins} {}",
        js::number_to_string(h12),
        if hours < 12.0 { "AM" } else { "PM" }
    )
}

pub fn need_color(value: f64) -> &'static str {
    if value > 0.6 {
        "var(--good)"
    } else if value > 0.3 {
        "var(--warn)"
    } else {
        "var(--bad)"
    }
}

pub fn mood_label(mood: f64) -> &'static str {
    if mood > 0.75 {
        "Happy"
    } else if mood > 0.5 {
        "Fine"
    } else if mood > 0.3 {
        "Uncomfortable"
    } else {
        "Miserable"
    }
}

/// How long ago `timestamp` was (both in ms). None past a day: the interface writes the locale's date then.
pub fn time_ago(now_ms: f64, timestamp: f64) -> Option<String> {
    let s = js::round((now_ms - timestamp) / 1000.0);
    if s < 60.0 {
        Some("just now".into())
    } else if s < 3600.0 {
        Some(format!(
            "{} min ago",
            js::number_to_string((s / 60.0).floor())
        ))
    } else if s < 86400.0 {
        Some(format!(
            "{} h ago",
            js::number_to_string((s / 3600.0).floor())
        ))
    } else {
        None
    }
}

/// Money in the content's currency, e.g. "$1,250" or "-$40". The digits are always en-US.
pub fn money(amount: f64, symbol: &str) -> String {
    format!(
        "{}{symbol}{}",
        if amount < 0.0 { "-" } else { "" },
        js::group_en_us(js::round(amount).abs())
    )
}

pub const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

fn weekday(d: f64) -> String {
    if (0.0..7.0).contains(&d) && d.fract() == 0.0 {
        WEEKDAYS[d as usize].to_string()
    } else {
        "undefined".into()
    }
}

/// "Mon–Fri", "Mon Wed Fri", "Every day".
pub fn day_list(days: &[f64]) -> String {
    if days.len() == 7 {
        return "Every day".into();
    }
    let mut sorted = days.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let contiguous = sorted
        .iter()
        .enumerate()
        .all(|(i, &d)| i == 0 || d == sorted[i - 1] + 1.0);
    if contiguous && sorted.len() > 2 {
        return format!(
            "{}–{}",
            weekday(sorted[0]),
            weekday(sorted[sorted.len() - 1])
        );
    }
    sorted
        .iter()
        .map(|&d| weekday(d))
        .collect::<Vec<_>>()
        .join(" ")
}

/// A school grade's letter (sim-core `SchoolRules::letter`).
pub fn grade_letter(grade: f64) -> &'static str {
    if grade >= 85.0 {
        "A"
    } else if grade >= 70.0 {
        "B"
    } else if grade >= 50.0 {
        "C"
    } else if grade >= 30.0 {
        "D"
    } else {
        "F"
    }
}

/// What a lifespan means, in a line.
pub fn lifespan_hint(lifespan: &str) -> &'static str {
    match lifespan {
        "off" => "Nobody ages.",
        "short" => "A year of age every game day: lives move fast.",
        "long" => "A year of age every four game days.",
        _ => "A year of age every two game days: a whole life in about 130 game days.",
    }
}

/// Relationship labels for the UI. Thresholds mirror `sim-core/src/social.rs`.
pub fn friend_label(f: f64, mutual: f64) -> &'static str {
    if f <= -60.0 {
        "Enemy"
    } else if f <= -25.0 {
        "Disliked"
    } else if f >= 80.0 && mutual >= 80.0 {
        "Best friend"
    } else if f >= 60.0 {
        "Good friend"
    } else if f >= 35.0 {
        "Friend"
    } else {
        "Acquaintance"
    }
}

pub fn romance_label(r: Option<&RelationshipView>) -> Option<&'static str> {
    let r = r?;
    if r.partners {
        Some("Partner")
    } else if r.romance >= 60.0 {
        Some("In love")
    } else if r.romance >= 35.0 {
        Some("Crush")
    } else {
        None
    }
}

pub fn chemistry_label(c: f64) -> &'static str {
    if c > 0.45 {
        "Sparks fly"
    } else if c > 0.15 {
        "Good chemistry"
    } else if c < -0.3 {
        "Clashing"
    } else {
        "Neutral"
    }
}

/// The tone of a `chance_label`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Good,
    Warn,
    Bad,
}

/// `{ text, tone }` of `chanceLabel`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChanceLabel {
    pub text: &'static str,
    pub tone: Tone,
}

pub fn chance_label(p: f64) -> ChanceLabel {
    let (text, tone) = if p >= 0.7 {
        ("Likely", Tone::Good)
    } else if p >= 0.4 {
        ("Maybe", Tone::Warn)
    } else if p > 0.0 {
        ("Unlikely", Tone::Bad)
    } else {
        ("Not interested", Tone::Bad)
    };
    ChanceLabel { text, tone }
}

/// What someone of `gender` is to the other in the family ("Mother", "Brother").
pub fn kin_label(kin: Option<Kin>, gender: Option<&str>) -> Option<&'static str> {
    let kin = kin?;
    let female = gender == Some("female");
    let male = gender == Some("male");
    Some(match kin {
        Kin::Parent => {
            if female {
                "Mother"
            } else if male {
                "Father"
            } else {
                "Parent"
            }
        }
        Kin::Child => {
            if female {
                "Daughter"
            } else if male {
                "Son"
            } else {
                "Child"
            }
        }
        Kin::Sibling => {
            if female {
                "Sister"
            } else if male {
                "Brother"
            } else {
                "Sibling"
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // No TS tests exist; expected values follow the TS by hand.
    #[test]
    fn clock_and_money() {
        assert_eq!(clock(425.0, true), "07:05");
        assert_eq!(clock(425.0, false), "7:05 AM");
        assert_eq!(clock(0.0, false), "12:00 AM");
        assert_eq!(clock(780.5, false), "1:00 PM");
        assert_eq!(money(1250.0, "$"), "$1,250");
        assert_eq!(money(-40.0, "$"), "-$40");
        assert_eq!(money(0.5, "$"), "$1");
    }

    #[test]
    fn labels() {
        assert_eq!(time_ago(100_000.0, 99_000.0).as_deref(), Some("just now"));
        assert_eq!(
            time_ago(1_000_000.0, 1_000_000.0 - 5.0 * 60_000.0).as_deref(),
            Some("5 min ago")
        );
        assert_eq!(
            time_ago(10_000_000.0, 10_000_000.0 - 2.0 * 3_600_000.0).as_deref(),
            Some("2 h ago")
        );
        assert_eq!(time_ago(1e9, 0.0), None);
        assert_eq!(day_list(&[0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0]), "Every day");
        assert_eq!(day_list(&[4.0, 0.0, 2.0, 1.0, 3.0]), "Mon–Fri");
        assert_eq!(day_list(&[4.0, 0.0, 2.0]), "Mon Wed Fri");
        assert_eq!(grade_letter(70.0), "B");
        assert_eq!(mood_label(0.5), "Uncomfortable");
        assert_eq!(need_color(0.3), "var(--bad)");
        assert_eq!(friend_label(80.0, 79.0), "Good friend");
        assert_eq!(
            chance_label(0.0),
            ChanceLabel {
                text: "Not interested",
                tone: Tone::Bad
            }
        );
        assert_eq!(kin_label(Some(Kin::Child), Some("male")), Some("Son"));
        assert_eq!(kin_label(None, None), None);
        assert_eq!(chemistry_label(-0.4), "Clashing");
    }

    fn rel(partners: bool, romance: f64) -> RelationshipView {
        RelationshipView {
            a: 1.0,
            b: 2.0,
            friendship: 0.0,
            romance,
            partners,
            chemistry: 0.0,
            kin: None,
        }
    }

    /// Goldens from `bun -e` over web/src/ui/format.ts and relationship.ts (not money, not timeAgo past a day).
    #[test]
    #[rustfmt::skip]
    fn bun_goldens() {
        assert_eq!(clock(0.0, true), "00:00");
        assert_eq!(clock(0.0, false), "12:00 AM");
        assert_eq!(clock(0.9, true), "00:00");
        assert_eq!(clock(0.9, false), "12:00 AM");
        assert_eq!(clock(59.0, true), "00:59");
        assert_eq!(clock(59.0, false), "12:59 AM");
        assert_eq!(clock(60.0, true), "01:00");
        assert_eq!(clock(60.0, false), "1:00 AM");
        assert_eq!(clock(425.0, true), "07:05");
        assert_eq!(clock(425.0, false), "7:05 AM");
        assert_eq!(clock(719.99, true), "11:59");
        assert_eq!(clock(719.99, false), "11:59 AM");
        assert_eq!(clock(720.0, true), "12:00");
        assert_eq!(clock(720.0, false), "12:00 PM");
        assert_eq!(clock(780.5, true), "13:00");
        assert_eq!(clock(780.5, false), "1:00 PM");
        assert_eq!(clock(1439.0, true), "23:59");
        assert_eq!(clock(1439.0, false), "11:59 PM");
        assert_eq!(clock(1440.0, true), "24:00");
        assert_eq!(clock(1440.0, false), "12:00 PM");
        assert_eq!(clock(1500.0, true), "25:00");
        assert_eq!(clock(1500.0, false), "1:00 PM");
        assert_eq!(clock(3000.0, true), "50:00");
        assert_eq!(clock(3000.0, false), "2:00 PM");
        assert_eq!(need_color(0.0), "var(--bad)");
        assert_eq!(need_color(0.3), "var(--bad)");
        assert_eq!(need_color(0.31), "var(--warn)");
        assert_eq!(need_color(0.6), "var(--warn)");
        assert_eq!(need_color(0.61), "var(--good)");
        assert_eq!(need_color(1.0), "var(--good)");
        assert_eq!(mood_label(0.0), "Miserable");
        assert_eq!(mood_label(0.3), "Miserable");
        assert_eq!(mood_label(0.31), "Uncomfortable");
        assert_eq!(mood_label(0.5), "Uncomfortable");
        assert_eq!(mood_label(0.51), "Fine");
        assert_eq!(mood_label(0.75), "Fine");
        assert_eq!(mood_label(0.76), "Happy");
        assert_eq!(mood_label(1.0), "Happy");
        assert_eq!(time_ago(1000000000.0, 1000000000.0).as_deref(), Some("just now"));
        assert_eq!(time_ago(1000000000.0, 999970501.0).as_deref(), Some("just now"));
        assert_eq!(time_ago(1000000000.0, 999970500.0).as_deref(), Some("just now"));
        assert_eq!(time_ago(1000000000.0, 999940501.0).as_deref(), Some("just now"));
        assert_eq!(time_ago(1000000000.0, 999940500.0).as_deref(), Some("1 min ago"));
        assert_eq!(time_ago(1000000000.0, 999940000.0).as_deref(), Some("1 min ago"));
        assert_eq!(time_ago(1000000000.0, 999880001.0).as_deref(), Some("2 min ago"));
        assert_eq!(time_ago(1000000000.0, 996400501.0).as_deref(), Some("59 min ago"));
        assert_eq!(time_ago(1000000000.0, 996400500.0).as_deref(), Some("1 h ago"));
        assert_eq!(time_ago(1000000000.0, 992800000.0).as_deref(), Some("2 h ago"));
        assert_eq!(time_ago(1000000000.0, 913600501.0).as_deref(), Some("23 h ago"));
        assert_eq!(day_list(&[]), "");
        assert_eq!(day_list(&[3.0]), "Thu");
        assert_eq!(day_list(&[1.0, 2.0]), "Tue Wed");
        assert_eq!(day_list(&[0.0, 1.0, 2.0]), "Mon–Wed");
        assert_eq!(day_list(&[4.0, 0.0, 2.0, 1.0, 3.0]), "Mon–Fri");
        assert_eq!(day_list(&[5.0, 6.0, 0.0]), "Mon Sat Sun");
        assert_eq!(day_list(&[0.0, 2.0, 4.0]), "Mon Wed Fri");
        assert_eq!(day_list(&[6.0, 5.0]), "Sat Sun");
        assert_eq!(day_list(&[0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0]), "Every day");
        assert_eq!(grade_letter(0.0), "F");
        assert_eq!(grade_letter(29.9), "F");
        assert_eq!(grade_letter(30.0), "D");
        assert_eq!(grade_letter(49.9), "D");
        assert_eq!(grade_letter(50.0), "C");
        assert_eq!(grade_letter(69.9), "C");
        assert_eq!(grade_letter(70.0), "B");
        assert_eq!(grade_letter(84.9), "B");
        assert_eq!(grade_letter(85.0), "A");
        assert_eq!(grade_letter(100.0), "A");
        assert_eq!(lifespan_hint("off"), "Nobody ages.");
        assert_eq!(lifespan_hint("short"), "A year of age every game day: lives move fast.");
        assert_eq!(lifespan_hint("normal"), "A year of age every two game days: a whole life in about 130 game days.");
        assert_eq!(lifespan_hint("long"), "A year of age every four game days.");
        assert_eq!(lifespan_hint(""), "A year of age every two game days: a whole life in about 130 game days.");
        assert_eq!(friend_label(-60.0, 0.0), "Enemy");
        assert_eq!(friend_label(-59.0, 0.0), "Disliked");
        assert_eq!(friend_label(-25.0, 0.0), "Disliked");
        assert_eq!(friend_label(-24.0, 0.0), "Acquaintance");
        assert_eq!(friend_label(0.0, 0.0), "Acquaintance");
        assert_eq!(friend_label(35.0, 0.0), "Friend");
        assert_eq!(friend_label(59.0, 0.0), "Friend");
        assert_eq!(friend_label(60.0, 0.0), "Good friend");
        assert_eq!(friend_label(80.0, 79.0), "Good friend");
        assert_eq!(friend_label(80.0, 80.0), "Best friend");
        assert_eq!(friend_label(100.0, 100.0), "Best friend");
        assert_eq!(romance_label(Some(&rel(false, 0.0))), None);
        assert_eq!(romance_label(Some(&rel(false, 34.0))), None);
        assert_eq!(romance_label(Some(&rel(false, 35.0))), Some("Crush"));
        assert_eq!(romance_label(Some(&rel(false, 59.0))), Some("Crush"));
        assert_eq!(romance_label(Some(&rel(false, 60.0))), Some("In love"));
        assert_eq!(romance_label(Some(&rel(true, 0.0))), Some("Partner"));
        assert_eq!(romance_label(None), None);
        assert_eq!(chemistry_label(-1.0), "Clashing");
        assert_eq!(chemistry_label(-0.31), "Clashing");
        assert_eq!(chemistry_label(-0.3), "Neutral");
        assert_eq!(chemistry_label(0.0), "Neutral");
        assert_eq!(chemistry_label(0.15), "Neutral");
        assert_eq!(chemistry_label(0.16), "Good chemistry");
        assert_eq!(chemistry_label(0.45), "Good chemistry");
        assert_eq!(chemistry_label(0.46), "Sparks fly");
        assert_eq!(chemistry_label(1.0), "Sparks fly");
        assert_eq!(chance_label(-1.0), ChanceLabel { text: "Not interested", tone: Tone::Bad });
        assert_eq!(chance_label(0.0), ChanceLabel { text: "Not interested", tone: Tone::Bad });
        assert_eq!(chance_label(0.01), ChanceLabel { text: "Unlikely", tone: Tone::Bad });
        assert_eq!(chance_label(0.39), ChanceLabel { text: "Unlikely", tone: Tone::Bad });
        assert_eq!(chance_label(0.4), ChanceLabel { text: "Maybe", tone: Tone::Warn });
        assert_eq!(chance_label(0.69), ChanceLabel { text: "Maybe", tone: Tone::Warn });
        assert_eq!(chance_label(0.7), ChanceLabel { text: "Likely", tone: Tone::Good });
        assert_eq!(chance_label(1.0), ChanceLabel { text: "Likely", tone: Tone::Good });
        assert_eq!(kin_label(None, None), None);
        assert_eq!(kin_label(None, Some("female")), None);
        assert_eq!(kin_label(None, Some("male")), None);
        assert_eq!(kin_label(None, Some("other")), None);
        assert_eq!(kin_label(Some(Kin::Parent), None), Some("Parent"));
        assert_eq!(kin_label(Some(Kin::Parent), Some("female")), Some("Mother"));
        assert_eq!(kin_label(Some(Kin::Parent), Some("male")), Some("Father"));
        assert_eq!(kin_label(Some(Kin::Parent), Some("other")), Some("Parent"));
        assert_eq!(kin_label(Some(Kin::Child), None), Some("Child"));
        assert_eq!(kin_label(Some(Kin::Child), Some("female")), Some("Daughter"));
        assert_eq!(kin_label(Some(Kin::Child), Some("male")), Some("Son"));
        assert_eq!(kin_label(Some(Kin::Child), Some("other")), Some("Child"));
        assert_eq!(kin_label(Some(Kin::Sibling), None), Some("Sibling"));
        assert_eq!(kin_label(Some(Kin::Sibling), Some("female")), Some("Sister"));
        assert_eq!(kin_label(Some(Kin::Sibling), Some("male")), Some("Brother"));
        assert_eq!(kin_label(Some(Kin::Sibling), Some("other")), Some("Sibling"));
    }
}
