//! Social animation table: a port of web/src/render/shared/characters/socials.ts (W0-086).

use std::collections::HashMap;

/// Snapshot animation codes (see `social::ANIMATIONS` in sim-core).
pub mod anim {
    pub const NONE: u32 = 0;
    pub const TALK: u32 = 1;
    pub const LAUGH: u32 = 2;
    pub const FLIRT: u32 = 3;
    pub const ARGUE: u32 = 4;
    pub const FIGHT: u32 = 5;
    pub const HUG: u32 = 6;
    pub const KISS: u32 = 7;
    pub const WAVE: u32 = 8;
}

/// A social's body language (`choose`; the clips in characters/clips/social.ts). `speak`: the one who
/// started it, on their turn (default `talk`); `answer`: the other on theirs (default `talk`); `listen`:
/// either while the other speaks (default the idle, with a nod or a head shake now and then once it's
/// going well or badly). Once the outcome shows (snapshot `outcome`): `good` / `bad`, the other's (and
/// those listening in) for the rest of it when it went well / badly, and `flop`, the starter's when it
/// went badly (a joke nobody laughs at, a flirt turned down). A `good` laugh is shared: the teller
/// laughs along between their turns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gesture {
    pub speak: Option<&'static str>,
    pub answer: Option<&'static str>,
    pub listen: Option<&'static str>,
    pub good: Option<&'static str>,
    pub bad: Option<&'static str>,
    pub flop: Option<&'static str>,
}

impl Gesture {
    /// `{ ...self, ...over }`: the fields `over` has win.
    fn over(self, over: Gesture) -> Gesture {
        Gesture {
            speak: over.speak.or(self.speak),
            answer: over.answer.or(self.answer),
            listen: over.listen.or(self.listen),
            good: over.good.or(self.good),
            bad: over.bad.or(self.bad),
            flop: over.flop.or(self.flop),
        }
    }
}

/// Per animation code, for socials without their own (`GESTURES`; packs'). `ANIM_GESTURES[anim]`.
pub fn anim_gestures(anim: u32) -> Option<Gesture> {
    let g = Gesture::default();
    match anim {
        anim::LAUGH => Some(Gesture {
            good: Some("laugh"),
            bad: Some("foldArms"),
            flop: Some("shrug"),
            ..g
        }),
        anim::FLIRT => Some(Gesture {
            speak: Some("flirt"),
            bad: Some("foldArms"),
            flop: Some("rebuffed"),
            ..g
        }),
        anim::ARGUE => Some(Gesture {
            speak: Some("argue"),
            answer: Some("argue"),
            listen: Some("no"),
            ..g
        }),
        _ => None,
    }
}

/// Per social (content `socials` id), over its animation code's. `GESTURES[social]`.
pub fn gestures(social: &str) -> Option<Gesture> {
    let g = Gesture::default();
    Some(match social {
        "introduce" => Gesture {
            speak: Some("introduce"),
            answer: Some("introduce"),
            ..g
        },
        "joke" => Gesture {
            speak: Some("joke"),
            ..g
        },
        "compliment" => Gesture {
            speak: Some("compliment"),
            bad: Some("foldArms"),
            flop: Some("shrug"),
            ..g
        },
        "deepTalk" => Gesture {
            speak: Some("deepTalk"),
            answer: Some("deepTalk"),
            ..g
        },
        "flirt" => Gesture {
            answer: Some("flirt"),
            ..g
        },
        "sweetTalk" => Gesture {
            speak: Some("sweetTalk"),
            answer: Some("sweetTalk"),
            ..g
        },
        "askPartner" => Gesture {
            speak: Some("askPartner"),
            bad: Some("refuse"),
            flop: Some("rebuffed"),
            ..g
        },
        "breakUp" => Gesture {
            speak: Some("breakUp"),
            answer: Some("argue"),
            listen: Some("no"),
            ..g
        },
        "insult" => Gesture {
            speak: Some("insult"),
            listen: Some("no"),
            ..g
        },
        "prank" => Gesture {
            speak: Some("prank"),
            ..g
        },
        "apologize" => Gesture {
            speak: Some("apologize"),
            bad: Some("foldArms"),
            flop: Some("rebuffed"),
            ..g
        },
        _ => return None,
    })
}

/// A social's gestures (`GESTURES`) over its animation code's (`ANIM_GESTURES`), per code then social id, merged once.
#[derive(Debug, Default)]
pub struct MergedGestures(HashMap<u32, HashMap<String, Gesture>>);

impl MergedGestures {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn gestures_of(&mut self, anim: u32, social: &str) -> Gesture {
        *self
            .0
            .entry(anim)
            .or_default()
            .entry(social.to_string())
            .or_insert_with(|| {
                anim_gestures(anim)
                    .unwrap_or_default()
                    .over(gestures(social).unwrap_or_default())
            })
    }
}

/// A refused hug or kiss (`Anim.Hug`, `Anim.Kiss`, snapshot `outcome` 2, shown from the start): the one asked
/// leans away with a hand up (`refuse`) and steps back `back` m; the one who asked stays where they stood,
/// the shoulders dropped (`rebuffed`).
pub struct Refused {
    pub back: f64,
}
pub const REFUSED: Refused = Refused { back: 0.14 };

/// A kiss between two of any heights (`Anim.Kiss`), per metre the one is taller than the other (rad):
/// `bend`, the taller's back bent over; `nod`, their head bowed; `lift`, the shorter's face lifted (the neck,
/// the head and the upper back); each at most `most`. `lean`: how far both lean in. The arms: the taller's
/// raised `waist` round the other's waist (elbows `waist_wrap`), the shorter's raised `neck` up round the
/// other's shoulders (elbows `neck_wrap`, `hugArms`).
pub struct KissFit {
    pub bend: f64,
    pub nod: f64,
    pub lift: f64,
    pub most: f64,
    pub lean: f64,
    pub waist: f64,
    pub waist_wrap: f64,
    pub neck: f64,
    pub neck_wrap: f64,
}
pub const KISS_FIT: KissFit = KissFit {
    bend: 0.7,
    nod: 1.3,
    lift: 1.8,
    most: 0.45,
    lean: 0.06,
    waist: 0.75,
    waist_wrap: 1.35,
    neck: 1.4,
    neck_wrap: 1.25,
};

/// Punches aimed at the other's head at any two heights (`Anim.Fight`, the attacker): the fist goes `head` of
/// the difference in height lower (the clips aim at one's own face, at about that share of the height), at
/// `reach` m (body scale 1); of that angle (at most `most` rad), `bend` is bent down at the back over a
/// shorter one and `straighten` straightened up to a taller one, the arms doing the rest.
pub struct Aim {
    pub head: f64,
    pub reach: f64,
    pub most: f64,
    pub bend: f64,
    pub straighten: f64,
}
pub const AIM: Aim = Aim {
    head: 0.85,
    reach: 0.55,
    most: 0.7,
    bend: 0.45,
    straighten: 0.3,
};

/// Hugs and kisses (`Anim.Hug`, `Anim.Kiss`): the two step in from where sim-core stands them (about 0.55 m
/// apart, middle to middle) until their fronts meet. `chest`: how far the chest stands out in front of the
/// body's middle, as a share of its height (grown-ups' bodies: 0.13 m of 1.77 m; times its build); `kiss`: the
/// gap a kiss keeps between the chests (m; the faces meet, the bodies lean in); `most`: the furthest one steps
/// (m). `shoulder`: the shoulders' height, as a share of the body's; `lower`: how much (rad) a hugger lowers the
/// arms for each metre the other's shoulders are below theirs (a grown-up's round a child), down to `low`, and
/// `bend`: how far (rad) they bend down over them per metre. `wrap`: the elbows' bend round the other's back
/// (rad; `wrap_small` more per metre lower, round a child's), with the hands behind it, not out past it;
/// `aside`: how far (rad) each leans the head to their own right, past the other's.
pub struct Embrace {
    pub chest: f64,
    pub kiss: f64,
    pub most: f64,
    pub shoulder: f64,
    pub lower: f64,
    pub low: f64,
    pub bend: f64,
    pub wrap: f64,
    pub wrap_small: f64,
    pub aside: f64,
}
pub const EMBRACE: Embrace = Embrace {
    chest: 0.074,
    kiss: 0.03,
    most: 0.45,
    shoulder: 0.79,
    lower: 1.4,
    low: 0.35,
    bend: 0.9,
    wrap: 1.45,
    wrap_small: 1.2,
    aside: 0.1,
};

#[cfg(test)]
mod tests {
    use super::*;

    // no TS tests for socials.ts; these check the merge as the TS spread does it.
    #[test]
    fn merge_social_over_anim() {
        let mut m = MergedGestures::new();
        let g = m.gestures_of(anim::FLIRT, "flirt");
        assert_eq!(g.speak, Some("flirt"));
        assert_eq!(g.answer, Some("flirt"));
        assert_eq!(g.bad, Some("foldArms"));
        let g = m.gestures_of(anim::TALK, "nope");
        assert_eq!(g, Gesture::default());
        let g = m.gestures_of(anim::ARGUE, "insult");
        assert_eq!(
            (g.speak, g.answer, g.listen),
            (Some("insult"), Some("argue"), Some("no"))
        );
    }

    /// Bun goldens: `gesturesOf(anim, social)` for every code and social (and one without its own), then the
    /// fitting constants in file order (`-`: no gesture).
    const GOLDEN: &str = "0 introduce introduce introduce - - - -
0 joke joke - - - - -
0 compliment compliment - - - foldArms shrug
0 deepTalk deepTalk deepTalk - - - -
0 flirt - flirt - - - -
0 sweetTalk sweetTalk sweetTalk - - - -
0 askPartner askPartner - - - refuse rebuffed
0 breakUp breakUp argue no - - -
0 insult insult - no - - -
0 prank prank - - - - -
0 apologize apologize - - - foldArms rebuffed
0 nope - - - - - -
1 introduce introduce introduce - - - -
1 joke joke - - - - -
1 compliment compliment - - - foldArms shrug
1 deepTalk deepTalk deepTalk - - - -
1 flirt - flirt - - - -
1 sweetTalk sweetTalk sweetTalk - - - -
1 askPartner askPartner - - - refuse rebuffed
1 breakUp breakUp argue no - - -
1 insult insult - no - - -
1 prank prank - - - - -
1 apologize apologize - - - foldArms rebuffed
1 nope - - - - - -
2 introduce introduce introduce - laugh foldArms shrug
2 joke joke - - laugh foldArms shrug
2 compliment compliment - - laugh foldArms shrug
2 deepTalk deepTalk deepTalk - laugh foldArms shrug
2 flirt - flirt - laugh foldArms shrug
2 sweetTalk sweetTalk sweetTalk - laugh foldArms shrug
2 askPartner askPartner - - laugh refuse rebuffed
2 breakUp breakUp argue no laugh foldArms shrug
2 insult insult - no laugh foldArms shrug
2 prank prank - - laugh foldArms shrug
2 apologize apologize - - laugh foldArms rebuffed
2 nope - - - laugh foldArms shrug
3 introduce introduce introduce - - foldArms rebuffed
3 joke joke - - - foldArms rebuffed
3 compliment compliment - - - foldArms shrug
3 deepTalk deepTalk deepTalk - - foldArms rebuffed
3 flirt flirt flirt - - foldArms rebuffed
3 sweetTalk sweetTalk sweetTalk - - foldArms rebuffed
3 askPartner askPartner - - - refuse rebuffed
3 breakUp breakUp argue no - foldArms rebuffed
3 insult insult - no - foldArms rebuffed
3 prank prank - - - foldArms rebuffed
3 apologize apologize - - - foldArms rebuffed
3 nope flirt - - - foldArms rebuffed
4 introduce introduce introduce no - - -
4 joke joke argue no - - -
4 compliment compliment argue no - foldArms shrug
4 deepTalk deepTalk deepTalk no - - -
4 flirt argue flirt no - - -
4 sweetTalk sweetTalk sweetTalk no - - -
4 askPartner askPartner argue no - refuse rebuffed
4 breakUp breakUp argue no - - -
4 insult insult argue no - - -
4 prank prank argue no - - -
4 apologize apologize argue no - foldArms rebuffed
4 nope argue argue no - - -
5 introduce introduce introduce - - - -
5 joke joke - - - - -
5 compliment compliment - - - foldArms shrug
5 deepTalk deepTalk deepTalk - - - -
5 flirt - flirt - - - -
5 sweetTalk sweetTalk sweetTalk - - - -
5 askPartner askPartner - - - refuse rebuffed
5 breakUp breakUp argue no - - -
5 insult insult - no - - -
5 prank prank - - - - -
5 apologize apologize - - - foldArms rebuffed
5 nope - - - - - -
6 introduce introduce introduce - - - -
6 joke joke - - - - -
6 compliment compliment - - - foldArms shrug
6 deepTalk deepTalk deepTalk - - - -
6 flirt - flirt - - - -
6 sweetTalk sweetTalk sweetTalk - - - -
6 askPartner askPartner - - - refuse rebuffed
6 breakUp breakUp argue no - - -
6 insult insult - no - - -
6 prank prank - - - - -
6 apologize apologize - - - foldArms rebuffed
6 nope - - - - - -
7 introduce introduce introduce - - - -
7 joke joke - - - - -
7 compliment compliment - - - foldArms shrug
7 deepTalk deepTalk deepTalk - - - -
7 flirt - flirt - - - -
7 sweetTalk sweetTalk sweetTalk - - - -
7 askPartner askPartner - - - refuse rebuffed
7 breakUp breakUp argue no - - -
7 insult insult - no - - -
7 prank prank - - - - -
7 apologize apologize - - - foldArms rebuffed
7 nope - - - - - -
8 introduce introduce introduce - - - -
8 joke joke - - - - -
8 compliment compliment - - - foldArms shrug
8 deepTalk deepTalk deepTalk - - - -
8 flirt - flirt - - - -
8 sweetTalk sweetTalk sweetTalk - - - -
8 askPartner askPartner - - - refuse rebuffed
8 breakUp breakUp argue no - - -
8 insult insult - no - - -
8 prank prank - - - - -
8 apologize apologize - - - foldArms rebuffed
8 nope - - - - - -";
    const GOLDEN_FITS: &str = "0.14 0.7 1.3 1.8 0.45 0.06 0.75 1.35 1.4 1.25 0.85 0.55 0.7 0.45 0.3 0.074 0.03 0.45 0.79 1.4 0.35 0.9 1.45 1.2 0.1";

    #[test]
    fn every_merge_and_fit_as_the_ts_has_it() {
        let mut m = MergedGestures::new();
        for line in GOLDEN.lines() {
            let w: Vec<&str> = line.split(' ').collect();
            let g = m.gestures_of(w[0].parse().unwrap(), w[1]);
            let have =
                [g.speak, g.answer, g.listen, g.good, g.bad, g.flop].map(|x| x.unwrap_or("-"));
            assert_eq!(have.to_vec(), w[2..].to_vec(), "{line}");
        }
        let (k, a, e) = (KISS_FIT, AIM, EMBRACE);
        let have = [
            REFUSED.back,
            k.bend,
            k.nod,
            k.lift,
            k.most,
            k.lean,
            k.waist,
            k.waist_wrap,
            k.neck,
            k.neck_wrap,
            a.head,
            a.reach,
            a.most,
            a.bend,
            a.straighten,
            e.chest,
            e.kiss,
            e.most,
            e.shoulder,
            e.lower,
            e.low,
            e.bend,
            e.wrap,
            e.wrap_small,
            e.aside,
        ];
        let want: Vec<f64> = GOLDEN_FITS.split(' ').map(|x| x.parse().unwrap()).collect();
        assert_eq!(have.to_vec(), want);
    }
}
