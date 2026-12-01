//! The household creator (`ui/screens/CreateHousehold.svelte`'s script, U-07F): the household being made, what the
//! player changes in it (`Edit`, done by `Creation::apply` as the TS's handlers do it) and what the screen shows of
//! it in words (`Creation::view`). The dice are the caller's (New game's), so a seeded page makes the same household.

use crate::format::{kin_label, money};
use client_base::content_index::Content;
use client_base::household_types::{FaceChannel, HAIR_LABELS, HairStyle, HouseholdDraft, SimDraft};
use client_base::protocol_ui::Kin;
use client_base::voices::{
    VOICE_RANGE_DEPTH, VOICE_RANGE_PITCH, VOICE_RANGE_SPEED, VoiceChoice, child_voice,
    chosen_preset, presets_for,
};
use client_worldgen::household::{self as hh, Palettes};
use client_worldgen::wealth;

/// The editor's tabs (Bonds only with more than one member).
pub const TABS: [&str; 5] = ["Identity", "Look", "Traits", "Perks", "Bonds"];
const BONDS_TAB: usize = 4;

/// `bondLabels`, in their order.
const BOND_LABELS: [(&str, &str); 8] = [
    ("roommates", "Roommates"),
    ("friends", "Friends"),
    ("bestFriends", "Best friends"),
    ("partners", "Partners"),
    ("rivals", "Rivals"),
    ("parent", "Parent"),
    ("child", "Child"),
    ("siblings", "Sibling"),
];

/// `garmentLabels`; another part is its name after the dot, capitalised.
pub fn garment_label(part: &str) -> String {
    let known = match part {
        "top.tee" => "T-shirt",
        "top.long" => "Long sleeve",
        "top.vneck" => "V-neck",
        "top.polo" => "Polo",
        "top.tank" => "Crop top",
        "top.blouse" => "Blouse",
        "top.shirt" => "Shirt",
        "top.jacket" => "Jacket",
        "top.suit" => "Suit jacket",
        "bottom.trousers" => "Jeans",
        "bottom.shorts" => "Shorts",
        "bottom.capri" => "Leggings",
        "bottom.skirt" => "Skirt",
        "bottom.suit" => "Suit trousers",
        "shoes.sneakers" => "Sneakers",
        "shoes.trainers" => "Trainers",
        "shoes.boots" => "Boots",
        "shoes.dress" => "Dress shoes",
        _ => {
            let rest = part.split_once('.').map_or(part, |(_, r)| r);
            let mut c = rest.chars();
            return c
                .next()
                .map(|f| f.to_uppercase().chain(c).collect())
                .unwrap_or_default();
        }
    };
    known.to_string()
}

/// A colour of the look (`setLook`'s colour keys).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Swatch {
    Body,
    Skin,
    Eyes,
    Hair,
    BottomColor,
    ShoesColor,
}

/// A garment of the look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Garment {
    Top,
    Bottom,
    Shoes,
}

/// What the body of a gender can wear (`previews.wardrobe`): its garments in the set's order, whether it has a beard.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wardrobe {
    pub tops: Vec<String>,
    pub bottoms: Vec<String>,
    pub shoes: Vec<String>,
    pub beard: bool,
}

/// What the player changed (the screen's handlers). Indices are into what the view lists.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// A member picked, a tab, the household's name; the dice for a whole household; a member added or removed; the
    /// member edited made again.
    Pick(usize),
    Tab(usize),
    Family(String),
    Surprise,
    Add,
    Remove(usize),
    Randomize,
    /// Identity: the first name typed or rolled, a life stage, an age typed, a field of work (0: no job), a track, a
    /// position, a gender, an attraction toggled.
    Name(String),
    RandomName,
    Stage(usize),
    Age(f64),
    Field(usize),
    Track(usize),
    Level(usize),
    Gender(usize),
    Attraction(usize),
    /// The voice: a bundled one (None: their own), the sliders (depth as its slider runs: smaller to larger), the
    /// dice, back to the default.
    Voice(Option<String>),
    Pitch(f64),
    Speed(f64),
    Depth(f64),
    RandomVoice,
    ResetVoice,
    /// Look.
    Swatch(Swatch, String),
    Garment(Garment, String),
    Face(FaceChannel, f64),
    RollFace,
    ResetFace,
    Hair(HairStyle),
    Beard(bool),
    Height(f64),
    Build(f64),
    /// Traits, perks, a bond with another member (their uid, the preset as seen from the member edited).
    Trait(String),
    Perk(String),
    Bond(String, String),
}

/// What an edit asks of the stage and the voice beside the draft.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Said {
    /// The stage frames the face (the face being shaped).
    pub face: bool,
    /// A sample in the voice now chosen.
    pub hear: bool,
}

/// The household being made and the screen's own state.
#[derive(Clone, Debug, PartialEq)]
pub struct Creation {
    pub household: HouseholdDraft,
    pub active: usize,
    pub tab: usize,
    /// Next was pressed with problems left: they are said.
    pub problems_shown: bool,
    /// Household names already in town (a new one is named differently).
    pub avoid: Vec<String>,
    /// Grown-ups bring a job and the household its savings (a new game).
    pub work: bool,
}

/// One of the editor's choices: its words, whether it is the one chosen.
pub type Pick = (String, bool);

/// A trait's or perk's card.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Card {
    pub id: String,
    pub label: String,
    pub icon: String,
    /// The description, or why it can't be picked.
    pub desc: String,
    pub cost: Option<f64>,
    pub selected: bool,
    pub disabled: bool,
}

/// A member down the left: their name, job, traits' icons, index into the household (faces are the caller's).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MemberRow {
    pub name: String,
    pub job: String,
    pub icons: Vec<String>,
}

/// Work's three selects and the line under them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Work {
    pub fields: Vec<String>,
    pub field: usize,
    pub tracks: Vec<String>,
    pub track: usize,
    pub levels: Vec<String>,
    pub level: usize,
    pub hint: String,
}

/// A bond with another member.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BondRow {
    pub uid: String,
    pub index: usize,
    pub name: String,
    pub options: Vec<(String, String)>,
    pub chosen: String,
    pub warning: Option<String>,
    pub note: Option<(String, bool)>,
}

/// The creator in words, as the screen shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub eyebrow: String,
    pub back: String,
    pub next: String,
    pub family: String,
    pub problems: Vec<String>,
    pub active: usize,
    pub tab: usize,
    pub bonds_tab: bool,
    pub members: Vec<MemberRow>,
    pub max_members: usize,
    pub savings: Option<String>,
    /// The nameplate: their name, the household's, the chips (icon, label, a perk's), the dice's words.
    pub name: String,
    pub chips: Vec<(String, String, bool)>,
    pub randomize: String,
    // Identity.
    pub first_name: String,
    pub stages: Vec<(String, bool)>,
    pub age: f64,
    pub ages: (f64, f64),
    pub work: Option<Work>,
    pub genders: Vec<Pick>,
    pub adult: bool,
    pub attraction: Vec<(String, String, bool)>,
    pub attraction_hint: String,
    pub voices: Vec<Pick>,
    pub own_voice: (String, bool),
    pub pitch: f64,
    pub speed: f64,
    pub depth: f64,
    pub voice_changed: bool,
    pub baby: bool,
    pub grown_voice: bool,
    pub traits_hint: String,
    // Look.
    pub skin: Vec<Pick>,
    pub eyes: Vec<Pick>,
    pub hair_colour: Vec<Pick>,
    pub body: Vec<Pick>,
    pub bottom_colour: Vec<Pick>,
    pub shoes_colour: Vec<Pick>,
    pub face: Vec<(FaceChannel, f64)>,
    pub face_changed: bool,
    pub hair: Vec<(HairStyle, String, bool)>,
    pub beard: Option<bool>,
    pub tops: Vec<(String, String, bool)>,
    pub bottoms: Vec<(String, String, bool)>,
    pub shoes: Vec<(String, String, bool)>,
    pub skirt_hint: bool,
    pub height: f64,
    pub build: f64,
    // Traits and perks.
    pub traits: Vec<Card>,
    pub trait_count: usize,
    pub max_traits: f64,
    pub min_traits: f64,
    pub perks: Vec<Card>,
    pub perk_points: f64,
    pub spent: f64,
    // Bonds.
    pub bonds_hint: String,
    pub bonds: Vec<BondRow>,
}

/// The draft's own voice, made on first use with a seed of its own (`draftVoice`).
fn draft_voice<'a>(sim: &'a mut SimDraft, rand: &mut dyn FnMut() -> f64) -> &'a mut VoiceChoice {
    sim.appearance.voice.get_or_insert_with(|| VoiceChoice {
        pitch: Some(1.0),
        speed: Some(1.0),
        depth: Some(1.0),
        seed: Some((rand() * 2f64.powi(31)).floor()),
        ..VoiceChoice::default()
    })
}

/// The creator's dice for the voice (`randomVoice`).
fn random_voice(sim: &mut SimDraft, rand: &mut dyn FnMut() -> f64) {
    let fits = presets_for(Some(&sim.gender));
    let roll = |[lo, hi]: [f64; 2], rand: &mut dyn FnMut() -> f64| {
        client_base::js::round((lo + rand() * (hi - lo)) * 100.0) / 100.0
    };
    let pick = (rand() * (fits.len() + 1) as f64).floor() as usize;
    let seed = (pick == fits.len()).then(|| (rand() * 2f64.powi(31)).floor());
    let (pitch, speed, depth) = (
        roll(VOICE_RANGE_PITCH, rand),
        roll(VOICE_RANGE_SPEED, rand),
        roll(VOICE_RANGE_DEPTH, rand),
    );
    let voice = draft_voice(sim, rand);
    match seed {
        Some(seed) => {
            voice.preset = None;
            voice.seed = Some(seed);
        }
        None => voice.preset = Some(fits[pick].to_string()),
    }
    (voice.pitch, voice.speed, voice.depth) = (Some(pitch), Some(speed), Some(depth));
    voice.expressive = None;
}

impl Creation {
    /// The creator opened on `draft` (None: a random household of two, named unlike `avoid`).
    pub fn new(
        content: &Content,
        palettes: &Palettes,
        draft: Option<HouseholdDraft>,
        avoid: Vec<String>,
        work: bool,
        rand: &mut dyn FnMut() -> f64,
    ) -> Creation {
        let mut household = draft.unwrap_or_else(|| {
            hh::random_household(content, palettes, Some(2), &avoid, false, rand)
        });
        for m in &mut household.members {
            hh::ensure_outfit(m, rand);
            hh::ensure_face(m, rand);
        }
        Creation {
            household,
            active: 0,
            tab: 0,
            problems_shown: false,
            avoid,
            work,
        }
    }

    fn at(&self) -> usize {
        self.active
            .min(self.household.members.len().saturating_sub(1))
    }

    /// The member being edited.
    pub fn sim(&self) -> &SimDraft {
        &self.household.members[self.at()]
    }

    fn others(&self) -> Vec<String> {
        let at = self.at();
        self.household
            .members
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != at)
            .map(|(_, m)| m.name.clone())
            .collect()
    }

    /// What is wrong with the household (`householdProblems`).
    pub fn problems(&self, content: &Content) -> Vec<String> {
        hh::household_problems(content, &self.household)
    }

    /// Next pressed: whether the household may go on (else its problems are said).
    pub fn next(&mut self, content: &Content) -> bool {
        let ok = self.problems(content).is_empty();
        self.problems_shown |= !ok;
        ok
    }

    /// The bond with `other` as seen from the member edited (`bondFor`).
    fn bond_for(&self, other: &str) -> String {
        let uid = &self.sim().uid;
        match hh::bond_between(&self.household, uid, other) {
            None => "roommates".into(),
            Some(b) if &b.a == uid => b.preset.clone(),
            Some(b) => match b.preset.as_str() {
                "parent" => "child".into(),
                "child" => "parent".into(),
                p => p.into(),
            },
        }
    }

    /// `edit` done, as the TS's handler does it (then its `$effect`: a position the age no longer allows comes down).
    pub fn apply(
        &mut self,
        edit: Edit,
        content: &Content,
        palettes: &Palettes,
        rand: &mut dyn FnMut() -> f64,
    ) -> Said {
        let mut said = Said::default();
        let rules = &content.rules;
        match edit {
            Edit::Pick(i) => self.active = i.min(self.household.members.len() - 1),
            Edit::Tab(i) => self.tab = i.min(TABS.len() - 1),
            Edit::Family(name) => self.household.name = name.chars().take(24).collect(),
            Edit::Surprise => {
                self.household =
                    hh::random_household(content, palettes, None, &self.avoid, false, rand);
                self.active = 0;
            }
            Edit::Add => {
                if (self.household.members.len() as f64) < rules.max_household {
                    let taken: Vec<String> = self
                        .household
                        .members
                        .iter()
                        .map(|m| m.name.clone())
                        .collect();
                    let m = hh::random_sim(content, palettes, &taken, rand);
                    self.household.members.push(m);
                    self.active = self.household.members.len() - 1;
                }
            }
            Edit::Remove(i) => {
                if self.household.members.len() > 1 && i < self.household.members.len() {
                    self.household.members.remove(i);
                    if i < self.active {
                        self.active -= 1;
                    }
                    self.active = self.active.min(self.household.members.len() - 1);
                }
            }
            Edit::Bond(other, preset) => {
                let uid = self.sim().uid.clone();
                hh::set_bond(&mut self.household, &uid, &other, &preset, "roommates");
            }
            edit => said = self.edit_sim(edit, content, palettes, rand),
        }
        // (A position their age no longer allows comes down with it; a child has no job.)
        for m in &mut self.household.members {
            let most = wealth::top_level_at(content, m.age);
            if most < 0.0 {
                m.job = None;
            } else if let Some(j) = &mut m.job
                && j.level > most
            {
                j.level = most;
            }
        }
        if self.tab == BONDS_TAB && self.household.members.len() < 2 {
            self.tab = 0;
        }
        said
    }

    /// An edit of the member being edited.
    fn edit_sim(
        &mut self,
        edit: Edit,
        content: &Content,
        palettes: &Palettes,
        rand: &mut dyn FnMut() -> f64,
    ) -> Said {
        let mut said = Said::default();
        let rules = &content.rules;
        let at = self.at();
        let others = self.others();
        let top = wealth::top_level_at(content, self.sim().age);
        let sim = &mut self.household.members[at];
        match edit {
            Edit::Randomize => {
                let uid = sim.uid.clone();
                *sim = hh::random_sim(content, palettes, &others, rand);
                sim.uid = uid;
            }
            Edit::Name(name) => sim.name = name.chars().take(16).collect(),
            Edit::RandomName => {
                let mut taken = others;
                taken.push(sim.name.clone());
                sim.name = hh::random_first_name(content, &sim.gender, &taken, rand);
            }
            Edit::Stage(i) => {
                if let Some(s) = content.life_stages.get(i) {
                    let id = s.id.clone();
                    sim.age = hh::random_age(content, Some(&id), rand);
                }
            }
            Edit::Age(n) => {
                if n.is_finite() {
                    sim.age = n.round();
                }
            }
            Edit::Field(i) => match i
                .checked_sub(1)
                .and_then(|i| content.career_categories.get(i))
            {
                Some(category) if !category.tracks.is_empty() => {
                    let now = sim
                        .job
                        .as_ref()
                        .and_then(|j| wealth::career_track(content, &j.career))
                        .map(|(c, _)| c.id.as_str());
                    if now != Some(category.id.as_str()) {
                        let level = sim.job.as_ref().map_or(0.0, |j| j.level).min(top.max(0.0));
                        sim.job = Some(client_base::household_types::Job {
                            career: category.tracks[0].id.clone(),
                            level,
                        });
                    }
                }
                _ => sim.job = None,
            },
            Edit::Track(i) => {
                let track = sim
                    .job
                    .as_ref()
                    .and_then(|j| wealth::career_track(content, &j.career))
                    .and_then(|(c, _)| c.tracks.get(i));
                if let Some(t) = track {
                    let level = sim
                        .job
                        .as_ref()
                        .map_or(0.0, |j| j.level)
                        .min(t.titles.len() as f64 - 1.0)
                        .min(top.max(0.0));
                    sim.job = Some(client_base::household_types::Job {
                        career: t.id.clone(),
                        level,
                    });
                }
            }
            Edit::Level(i) => {
                if let Some(j) = &mut sim.job {
                    j.level = i as f64;
                }
            }
            Edit::Gender(i) => {
                if let Some(g) = content.genders.get(i)
                    && g.id != sim.gender
                {
                    let from = std::mem::replace(&mut sim.gender, g.id.clone());
                    hh::regender(content, sim, &from, &others, rand);
                }
            }
            Edit::Attraction(i) => {
                if let Some(g) = content.genders.get(i) {
                    match sim.attracted_to.iter().position(|a| *a == g.id) {
                        Some(k) => {
                            sim.attracted_to.remove(k);
                        }
                        None => sim.attracted_to.push(g.id.clone()),
                    }
                }
            }
            Edit::Voice(name) => {
                draft_voice(sim, rand).preset = name;
                // (Heard at once: a child's choice is for later, they still sound like a child.)
                said.hear = !child_voice(voice_stage(content, sim.age).as_deref());
            }
            Edit::Pitch(v) => draft_voice(sim, rand).pitch = Some(v),
            Edit::Speed(v) => draft_voice(sim, rand).speed = Some(v),
            Edit::Depth(v) => {
                draft_voice(sim, rand).depth =
                    Some(client_base::js::round((2.0 - v) * 100.0) / 100.0)
            }
            Edit::RandomVoice => random_voice(sim, rand),
            Edit::ResetVoice => {
                if let Some(v) = &mut sim.appearance.voice {
                    (v.pitch, v.speed, v.depth) = (Some(1.0), Some(1.0), Some(1.0));
                    (v.expressive, v.preset, v.base) = (None, None, None);
                }
            }
            Edit::Swatch(key, colour) => {
                let a = &mut sim.appearance;
                match key {
                    Swatch::Body => a.body = colour,
                    Swatch::Skin => a.skin = colour,
                    Swatch::Hair => a.hair = colour,
                    Swatch::Eyes => a.eyes = Some(colour),
                    Swatch::BottomColor => a.bottom_color = Some(colour),
                    Swatch::ShoesColor => a.shoes_color = Some(colour),
                }
            }
            Edit::Garment(key, part) => {
                let a = &mut sim.appearance;
                *match key {
                    Garment::Top => &mut a.top,
                    Garment::Bottom => &mut a.bottom,
                    Garment::Shoes => &mut a.shoes,
                } = Some(part);
            }
            Edit::Face(channel, v) => {
                sim.appearance
                    .face
                    .get_or_insert_with(Default::default)
                    .set(channel.name(), v);
                said.face = true;
            }
            Edit::RollFace => {
                sim.appearance.face = Some(hh::random_face(rand));
                said.face = true;
            }
            Edit::ResetFace => {
                sim.appearance.face = Some(Default::default());
                said.face = true;
            }
            Edit::Hair(style) => sim.appearance.hair_style = style,
            Edit::Beard(on) => sim.appearance.beard = Some(on),
            Edit::Height(v) => sim.appearance.height = v,
            Edit::Build(v) => sim.appearance.build = Some(v),
            Edit::Trait(id) => match sim.traits.iter().position(|t| *t == id) {
                Some(i) => {
                    sim.traits.remove(i);
                }
                None => {
                    if content.trait_blocker(&sim.traits, &id).is_none() {
                        sim.traits.push(id);
                    }
                }
            },
            Edit::Perk(id) => match sim.perks.iter().position(|p| *p == id) {
                Some(i) => {
                    sim.perks.remove(i);
                }
                None => {
                    let cost = content.perk(&id).map_or(0.0, |p| p.cost);
                    if content.perk_cost(&sim.perks) + cost <= rules.perk_points {
                        sim.perks.push(id);
                    }
                }
            },
            Edit::Pick(_)
            | Edit::Tab(_)
            | Edit::Family(_)
            | Edit::Surprise
            | Edit::Add
            | Edit::Remove(_)
            | Edit::Bond(..) => {}
        }
        said
    }

    /// The creator in words. `eyebrow`, `back`, `next`: the caller's (step 4 of a new game by default).
    pub fn view(
        &self,
        content: &Content,
        palettes: &Palettes,
        wardrobe: Option<&Wardrobe>,
        [bottoms, shoes]: [&[String]; 2],
        currency: &str,
    ) -> View {
        let h = &self.household;
        let sim = self.sim();
        let a = &sim.appearance;
        let rules = &content.rules;
        let called = |m: &SimDraft| {
            if m.name.trim().is_empty() {
                "Unnamed".to_string()
            } else {
                m.name.clone()
            }
        };
        let this = if sim.name.is_empty() {
            "this resident".to_string()
        } else {
            sim.name.clone()
        };
        let swatches = |list: &[String], now: Option<&str>| -> Vec<Pick> {
            list.iter()
                .map(|c| (c.clone(), Some(c.as_str()) == now))
                .collect()
        };
        let garments = |list: Option<&Vec<String>>, now: Option<&str>| {
            list.into_iter()
                .flatten()
                .map(|p| (p.clone(), garment_label(p), Some(p.as_str()) == now))
                .collect()
        };
        let top = wealth::top_level_at(content, sim.age);
        let career = sim
            .job
            .as_ref()
            .and_then(|j| wealth::career_track(content, &j.career));
        let work = (self.work && top >= 0.0 && !content.career_categories.is_empty()).then(|| {
            let mut w = Work {
                fields: std::iter::once("No job".to_string())
                    .chain(content.career_categories.iter().map(|c| c.label.clone()))
                    .collect(),
                field: career
                    .and_then(|(c, _)| content.career_categories.iter().position(|k| k.id == c.id))
                    .map_or(0, |i| i + 1),
                ..Work::default()
            };
            if let (Some(job), Some((c, t))) = (&sim.job, career) {
                w.tracks = c.tracks.iter().map(|t| t.label.clone()).collect();
                w.track = c.tracks.iter().position(|k| k.id == t.id).unwrap_or(0);
                w.levels = t
                    .titles
                    .iter()
                    .take((top + 1.0).max(0.0) as usize)
                    .enumerate()
                    .map(|(i, title)| {
                        let grade = content
                            .career_grades
                            .get(i)
                            .map_or("", |g| g.label.as_str());
                        format!("{title} · {grade}")
                    })
                    .collect();
                w.level = job.level as usize;
            }
            w.hint = match &sim.job {
                Some(j) => format!(
                    "{} {} a week. The older a resident, the higher up they may have climbed.",
                    if sim.age >= content.retire_at {
                        "Retired, with a pension from a job that paid"
                    } else {
                        "Pays"
                    },
                    money(wealth::weekly_pay(content, &j.career, j.level), currency)
                ),
                None => format!(
                    "{} is between jobs: they can look for one in the game.",
                    if sim.name.is_empty() {
                        "This resident"
                    } else {
                        &sim.name
                    }
                ),
            };
            w
        });
        let stage = content.stage_of(sim.age).map(|s| s.id.clone());
        let baby = content
            .stage_of(sim.age)
            .is_some_and(|s| s.baby == Some(true));
        let grown_voice = !child_voice(voice_stage(content, sim.age).as_deref());
        let voice = a.voice.as_ref();
        let chosen = chosen_preset(voice);
        let spent = content.perk_cost(&sim.perks);
        let face = a.face.clone().unwrap_or_default();
        let bonds = h
            .members
            .iter()
            .enumerate()
            .filter(|(_, m)| m.uid != sim.uid)
            .map(|(index, other)| {
                let adults = content.is_adult(sim.age) && content.is_adult(other.age);
                let chosen = self.bond_for(&other.uid);
                BondRow {
                    uid: other.uid.clone(),
                    index,
                    name: called(other),
                    options: BOND_LABELS
                        .iter()
                        .filter(|(k, _)| content.bond_presets.iter().any(|p| p == k))
                        .filter(|(k, _)| *k != "partners" || adults)
                        .map(|(k, l)| (k.to_string(), l.to_string()))
                        .collect(),
                    warning: self.bond_warning(content, other, &chosen),
                    note: self.family_note(other, &chosen),
                    chosen,
                }
            })
            .collect();
        let card = |id: &str, label: &str, icon: &str, desc: String, selected, disabled| Card {
            id: id.into(),
            label: label.into(),
            icon: icon.into(),
            desc,
            cost: None,
            selected,
            disabled,
        };
        View {
            eyebrow: crate::new_game::step_label(4),
            back: "Households".into(),
            next: "Choose a home →".into(),
            family: h.name.clone(),
            problems: if self.problems_shown {
                self.problems(content)
            } else {
                Vec::new()
            },
            active: self.at(),
            tab: self.tab,
            bonds_tab: h.members.len() > 1,
            members: h
                .members
                .iter()
                .map(|m| MemberRow {
                    name: called(m),
                    job: m
                        .job
                        .as_ref()
                        .filter(|_| self.work)
                        .map(|j| wealth::job_title(content, j))
                        .unwrap_or_default(),
                    icons: m
                        .traits
                        .iter()
                        .map(|t| {
                            content
                                .trait_(t)
                                .map(|t| t.icon.clone())
                                .unwrap_or_default()
                        })
                        .collect(),
                })
                .collect(),
            max_members: rules.max_household as usize,
            savings: (self.work && content.economy.savings.is_some()).then(|| {
                let members: Vec<wealth::Member> = h
                    .members
                    .iter()
                    .map(|m| wealth::Member {
                        age: m.age,
                        job: m.job.as_ref(),
                    })
                    .collect();
                money(wealth::savings_of(content, &members), currency)
            }),
            name: called(sim),
            chips: sim
                .traits
                .iter()
                .filter_map(|t| {
                    content
                        .trait_(t)
                        .map(|t| (t.icon.clone(), t.label.clone(), false))
                })
                .chain(sim.perks.iter().filter_map(|p| {
                    content
                        .perk(p)
                        .map(|p| (p.icon.clone(), p.label.clone(), true))
                }))
                .collect(),
            randomize: format!(
                "Randomize {}",
                if sim.name.is_empty() {
                    "member"
                } else {
                    &sim.name
                }
            ),
            first_name: sim.name.clone(),
            stages: content
                .life_stages
                .iter()
                .map(|s| (s.label.clone(), Some(&s.id) == stage.as_ref()))
                .collect(),
            age: sim.age,
            ages: (
                content.life_stages.first().map_or(0.0, |s| s.from),
                content
                    .life_stages
                    .last()
                    .map_or(100.0, |s| content.stage_ages(&s.id).1),
            ),
            work,
            genders: content
                .genders
                .iter()
                .map(|g| (g.label.clone(), g.id == sim.gender))
                .collect(),
            adult: content.is_adult(sim.age),
            attraction: content
                .genders
                .iter()
                .map(|g| {
                    let label = match g.label.as_str() {
                        "Female" => "Women".to_string(),
                        "Male" => "Men".to_string(),
                        l => l.to_string(),
                    };
                    (
                        format!("icon.gender.{}", g.id),
                        label,
                        sim.attracted_to.contains(&g.id),
                    )
                })
                .collect(),
            attraction_hint: if sim.attracted_to.is_empty() {
                format!(
                    "{} isn't interested in romance.",
                    if sim.name.is_empty() {
                        "This resident"
                    } else {
                        &sim.name
                    }
                )
            } else {
                "Romantic interactions only happen between residents attracted to each other."
                    .into()
            },
            voices: presets_for(Some(&sim.gender))
                .into_iter()
                .map(|n| (n.to_string(), chosen == Some(n)))
                .collect(),
            own_voice: (
                format!(
                    "A voice that is {} alone",
                    if sim.name.trim().is_empty() {
                        "theirs"
                    } else {
                        sim.name.trim()
                    }
                ),
                chosen.is_none(),
            ),
            pitch: voice.and_then(|v| v.pitch).unwrap_or(1.0),
            speed: voice.and_then(|v| v.speed).unwrap_or(1.0),
            depth: 2.0 - voice.and_then(|v| v.depth).unwrap_or(1.0),
            voice_changed: voice.and_then(|v| v.pitch).unwrap_or(1.0) != 1.0
                || voice.and_then(|v| v.speed).unwrap_or(1.0) != 1.0
                || voice.and_then(|v| v.depth).unwrap_or(1.0) != 1.0
                || chosen.is_some(),
            baby,
            grown_voice,
            traits_hint: format!(
                "Traits shape what {this} enjoys and how quickly their needs change. Perks are small advantages bought with {} points.",
                rules.perk_points
            ),
            skin: swatches(&palettes.skin, Some(&a.skin)),
            eyes: swatches(&palettes.eyes, a.eyes.as_deref()),
            hair_colour: swatches(&palettes.hair, Some(&a.hair)),
            body: swatches(&palettes.outfit, Some(&a.body)),
            bottom_colour: swatches(bottoms, a.bottom_color.as_deref()),
            shoes_colour: swatches(shoes, a.shoes_color.as_deref()),
            face: client_base::household_types::FACE_CHANNELS
                .iter()
                .map(|c| (*c, face.get(c.name()).copied().unwrap_or(0.0)))
                .collect(),
            face_changed: face.entries().any(|(_, v)| *v != 0.0),
            hair: HAIR_LABELS
                .iter()
                .map(|(s, l)| (*s, l.to_string(), a.hair_style == *s))
                .collect(),
            beard: wardrobe.filter(|w| w.beard).map(|_| a.beard == Some(true)),
            tops: garments(wardrobe.map(|w| &w.tops), a.top.as_deref()),
            bottoms: garments(wardrobe.map(|w| &w.bottoms), a.bottom.as_deref()),
            shoes: garments(wardrobe.map(|w| &w.shoes), a.shoes.as_deref()),
            skirt_hint: baby && a.bottom.as_deref() == Some("bottom.skirt"),
            height: a.height,
            build: a.build.unwrap_or(1.0),
            traits: content
                .traits
                .iter()
                .map(|t| {
                    let selected = sim.traits.contains(&t.id);
                    let blocker = if selected {
                        None
                    } else {
                        content.trait_blocker(&sim.traits, &t.id)
                    };
                    let disabled = blocker.is_some();
                    card(
                        &t.id,
                        &t.label,
                        &t.icon,
                        blocker.unwrap_or_else(|| t.description.clone()),
                        selected,
                        disabled,
                    )
                })
                .collect(),
            trait_count: sim.traits.len(),
            max_traits: rules.max_traits,
            min_traits: rules.min_traits,
            perks: content
                .perks
                .iter()
                .map(|p| {
                    let selected = sim.perks.contains(&p.id);
                    let affordable = selected || spent + p.cost <= rules.perk_points;
                    Card {
                        cost: Some(p.cost),
                        ..card(
                            &p.id,
                            &p.label,
                            &p.icon,
                            p.description.clone(),
                            selected,
                            !affordable,
                        )
                    }
                })
                .collect(),
            perk_points: rules.perk_points,
            spent,
            bonds_hint: format!(
                "How {this} starts out with the rest of the household. Relationships keep changing in play."
            ),
            bonds,
        }
    }

    /// A family bond in words ("Leo is Finn's father"), with a heads-up when the ages don't fit (`familyNote`).
    fn family_note(&self, other: &SimDraft, preset: &str) -> Option<(String, bool)> {
        let sim = self.sim();
        let kin = match preset {
            "parent" => Kin::Parent,
            "child" => Kin::Child,
            "siblings" => Kin::Sibling,
            _ => return None,
        };
        let text = format!(
            "{} is {}'s {}",
            if other.name.is_empty() {
                "Unnamed"
            } else {
                &other.name
            },
            if sim.name.is_empty() {
                "this resident"
            } else {
                &sim.name
            },
            kin_label(Some(kin), Some(&other.gender))
                .unwrap_or_default()
                .to_lowercase()
        );
        let gap = match kin {
            Kin::Parent => other.age - sim.age,
            Kin::Child => sim.age - other.age,
            Kin::Sibling => 0.0,
        };
        let warn = gap != 0.0 && gap < 16.0;
        Some(if warn {
            (format!("{text}, though only {gap} years apart"), true)
        } else {
            (text, false)
        })
    }

    /// Partners not attracted to each other's gender: allowed, but worth a heads-up (`bondWarning`).
    fn bond_warning(&self, content: &Content, other: &SimDraft, preset: &str) -> Option<String> {
        let sim = self.sim();
        if preset != "partners" {
            return None;
        }
        let label = |g: &str| {
            content
                .gender(g)
                .map(|g| g.label.to_lowercase())
                .unwrap_or_else(|| "undefined".into())
        };
        if !sim.attracted_to.contains(&other.gender) {
            return Some(format!(
                "{} isn't attracted to {} residents",
                sim.name,
                label(&other.gender)
            ));
        }
        if !other.attracted_to.contains(&sim.gender) {
            return Some(format!(
                "{} isn't attracted to {} residents",
                other.name,
                label(&sim.gender)
            ));
        }
        None
    }
}

/// The life stage whose voice someone `age` years old speaks with (a baby's: the child's they'll be; `voiceStage`).
pub fn voice_stage(content: &Content, age: f64) -> Option<String> {
    let stage = content.stage_of(age)?;
    if stage.baby == Some(true) {
        content
            .life_stages
            .iter()
            .find(|s| s.baby != Some(true))
            .map(|s| s.id.clone())
    } else {
        Some(stage.id.clone())
    }
}

/// The note under the voice's buttons (`voiceNote`): the voice's state (`loading` with its progress, `error` with
/// why, `ready`), whether residents' voices are on, the download's size, whether the voice chosen is heard now.
pub fn voice_note(
    state: &str,
    progress: f64,
    error: &str,
    voices_on: bool,
    download_mb: f64,
    grown: bool,
) -> String {
    match state {
        "error" => return format!("Couldn't load the voice: {error}"),
        "loading" if progress > 0.0 && progress < 1.0 => {
            return format!("Downloading the voice… {} %", (progress * 100.0).floor());
        }
        "loading" => return "Getting the voice ready…".into(),
        _ => {}
    }
    if !voices_on {
        return if state == "ready" {
            "Resident voices are off in Settings → Audio: turn them on to hear residents in the game.".into()
        } else {
            format!(
                "Resident voices are off in Settings → Audio. Hearing a sample downloads the voice once (about {} MB).",
                download_mb.round()
            )
        };
    }
    if grown {
        "Voices change as residents grow up; this choice goes along.".into()
    } else {
        "Children have a child’s voice: the voice chosen above is theirs from their teens. Pitch, speed and depth apply now."
            .into()
    }
}

#[cfg(test)]
mod tests;
