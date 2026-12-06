//! Everything the game knows about a resident's moment, in words for the prompt (`web/src/talk/context.ts`): who
//! they are (life stage, personality, job), when and where they are, how they feel, what is on their mind, what is
//! around them and who they talk to, and what just happened. Read from the game's state (`TalkWorld`), the content
//! and the snapshot; details (needs, feelings, plans) exist only for the player's household and the inspected
//! resident, the only ones who speak anyway.

use crate::feed::Frame;
use client_base::content_index::Content;
use client_base::protocol_build::{ObjectPlacement, SimInfo};
use client_base::protocol_town::HouseholdInfo;
use client_base::protocol_ui::{GoalView, Kin, RelationshipView, RoomView, SimView};
use client_base::storeys::object_centre;
use client_media::talk_prompt::{
    LineEvent, Partner, Persona, Situation, SocialPhase, TalkText, when_text,
};
use client_media::voice_lines::{LineKind, LineRequest, Phase, thought_id};
use std::rc::Rc;

/// Things within this many tiles (on the same storey) are "nearby".
const NEAR: f64 = 3.5;
const MAX_NEARBY: usize = 3;
/// Needs below this are mentioned ("hungry").
const LOW_NEED: f64 = 0.3;

/// The game's state the moment is read from (`game` of `ui/state.svelte.ts`, and the lot in view).
pub trait TalkWorld {
    fn roster(&self) -> &[SimInfo];
    fn everyone(&self) -> &[SimInfo];
    /// The resident's view (`game.sims`), if the HUD has one.
    fn sim(&self, id: f64) -> Option<&SimView>;
    fn households(&self) -> &[HouseholdInfo];
    fn relationship(&self, a: f64, b: f64) -> Option<&RelationshipView>;
    fn room(&self, id: f64) -> Option<&RoomView>;
    fn objects(&self) -> &[Rc<ObjectPlacement>];
    fn weekday(&self) -> f64;
    fn minute(&self) -> f64;
    /// The room id at a tile point of the lot in view (None: no lot, or outside it).
    fn room_at(&self, x: f64, z: f64) -> Option<f64>;
    /// A public place's name for a plot (`plotInfo(game, plot)` when `public`).
    fn public_place(&self, plot: f64) -> Option<String>;
    /// `ui/story.ts` `goalText`.
    fn goal_text(&self, g: &GoalView) -> String;
    /// `goalText(def)` for a thought's goal index.
    fn goal_text_of(&self, goal: f64) -> String;
    /// `ui/relationship.ts` `friendLabel`.
    fn friend_label(&self, friendship: f64, back: f64) -> &'static str;
}

/// A line's moment in words.
#[derive(Clone, Debug)]
pub struct Moment {
    pub persona: Persona,
    pub situation: Situation,
    pub event: LineEvent,
    /// The speaker's first name, and the other names the line may mention.
    pub me: String,
    pub names: Vec<String>,
}

/// The first word of a resident's name (everyone known first, then the household's).
pub fn first_name(w: &dyn TalkWorld, id: f64) -> String {
    let name = w
        .everyone()
        .iter()
        .find(|s| s.id == id)
        .or_else(|| w.roster().iter().find(|s| s.id == id))
        .map_or("", |s| s.name.as_str());
    name.split(' ').next().unwrap_or("").to_string()
}

/// Keeps names in capitals ("TV"); lowers a capital followed by lower case.
fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    match (c.next(), c.next()) {
        (Some(a), Some(b)) if a.is_ascii_uppercase() && b.is_ascii_lowercase() => {
            format!("{}{}", a.to_ascii_lowercase(), &s[1..])
        }
        _ => s.to_string(),
    }
}

fn row_at(f: &Frame, row: f64, field: f64) -> f64 {
    let l = f.layout;
    let i = (l.header_len + row * l.sim_stride + field) as usize;
    f.curr.get(i).map_or(f64::NAN, |v| f64::from(*v))
}

/// The moment of a line request, or None if it cannot be told (babies, unknown residents, nothing to say).
pub fn gather_moment(
    text: &TalkText,
    content: &Content,
    w: &dyn TalkWorld,
    req: &LineRequest,
    f: &Frame,
) -> Option<Moment> {
    let info = w.roster().iter().find(|s| s.id == req.speaker)?;
    let view = w.sim(req.speaker);
    let stage = view
        .and_then(|v| v.stage.clone().flatten())
        .or_else(|| info.stage.clone())
        .unwrap_or_else(|| "adult".into());
    if stage == "baby" {
        return None;
    }
    let me = first_name(w, req.speaker);
    let people = text.people.get(&stage).or_else(|| text.people.get("adult"));
    let job = view.and_then(|v| v.job.as_ref()).map(|j| {
        if !j.career_label.is_empty() && j.career_label != j.title {
            format!("{} ({})", j.title, j.career_label)
        } else {
            j.title.clone()
        }
    });
    let personality = info
        .traits
        .iter()
        .filter_map(|t| {
            text.traits
                .get(t)
                .cloned()
                .or_else(|| content.trait_(t).map(|d| d.label.to_lowercase()))
                .filter(|s| !s.is_empty())
        })
        .chain(
            info.perks
                .iter()
                .filter_map(|p| text.perks.get(p).cloned().filter(|s| !s.is_empty())),
        )
        .collect();
    let persona = Persona {
        first: me.clone(),
        person: people
            .and_then(|p| p.get(&info.gender).or_else(|| p.get("")))
            .cloned()
            .unwrap_or_default(),
        school: Some(view.is_none_or(|v| v.job.is_none()) && (stage == "child" || stage == "teen")),
        job,
        personality,
    };

    let k = &f.layout.sim;
    let x = row_at(f, req.row, k.x);
    let z = row_at(f, req.row, k.z);

    let mut feeling: Vec<String> = Vec::new();
    if let Some(e) = content.emotion(view.and_then(|v| v.emotion.as_deref())) {
        feeling.push(e.label.to_lowercase());
    }
    if let Some(v) = view {
        let mut feelings: Vec<_> = v.feelings.iter().collect();
        feelings.sort_by(|a, b| b.mood.abs().total_cmp(&a.mood.abs()));
        feeling.extend(feelings.iter().take(2).map(|f| f.label.to_lowercase()));
        for (i, n) in content.needs.iter().enumerate() {
            if let (Some(v), Some(words)) = (v.needs.get(i), text.needs.get(&n.id))
                && *v < LOW_NEED
                && !words.is_empty()
            {
                feeling.push(words.clone());
            }
        }
    }

    let mut mind: Vec<String> = Vec::new();
    if let Some(plan) = view.and_then(|v| v.plan.as_ref()) {
        if let Some(g) = plan.goals.first() {
            mind.push(lower_first(&w.goal_text(g)));
        }
        if let Some(a) = plan.wishes.first().and_then(|(id, _)| content.activity(id)) {
            mind.push(format!("a place to {}", a.label.to_lowercase()));
        }
    }

    let using = row_at(f, req.row, k.object);
    // Things in the same room (walls between: not nearby), where the lot in view tells rooms.
    let here = w.room_at(x, z);
    let mut near: Vec<(String, f64)> = w
        .objects()
        .iter()
        .filter(|o| o.id != using)
        .filter_map(|o| {
            let (cx, cz) = object_centre(o.x, o.z, o.w, o.d, o.offset);
            if here.is_some() && w.room_at(cx, cz) != here {
                return None;
            }
            let name = content
                .object(&o.def)
                .map(|d| d.name.clone())
                .filter(|n| !n.is_empty())?;
            let d = (cx - x).hypot(cz - z);
            (d <= NEAR).then_some((name, d))
        })
        .collect();
    near.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut nearby: Vec<String> = Vec::new();
    for (name, _) in near {
        let n = lower_first(&name);
        if !nearby.contains(&n) {
            nearby.push(n);
        }
    }
    nearby.truncate(MAX_NEARBY);

    let held = k.held.map_or(0, |h| row_at(f, req.row, h) as i64);
    let holding = (held > 0)
        .then(|| f.layout.items.as_ref()?.get(held as usize - 1))
        .flatten()
        .and_then(|id| content.item(id))
        .map(|i| i.label.to_lowercase());

    let mut situation = Situation {
        when: when_text(text, w.weekday(), w.minute()),
        place: place_of(
            text,
            content,
            w,
            view.and_then(|v| v.plot),
            info.household,
            x,
            z,
        ),
        weather: None,
        feeling: feeling.into_iter().take(4).collect(),
        mind,
        nearby,
        holding,
        partner: None,
    };
    let mut names = Vec::new();
    if req.partner >= 0.0 {
        let name = first_name(w, req.partner);
        if !name.is_empty() {
            names.push(name.clone());
            situation.partner = Some(Partner {
                name,
                relation: relation_of(text, w, req.speaker, req.partner),
            });
        }
    }
    let other = situation.partner.as_ref().map_or("", |p| p.name.as_str());
    let event = event_of(content, w, req, f, other)?;
    Some(Moment {
        persona,
        situation,
        event,
        me,
        names,
    })
}

/// What happened, in words.
fn event_of(
    content: &Content,
    w: &dyn TalkWorld,
    req: &LineRequest,
    f: &Frame,
    other: &str,
) -> Option<LineEvent> {
    let some = |s: &Option<String>| s.clone().filter(|s| !s.is_empty());
    match req.kind {
        LineKind::Social => Some(LineEvent::Social {
            social: some(&req.social)?,
            phase: match req.phase? {
                Phase::Start => SocialPhase::Start,
                Phase::Good => SocialPhase::Good,
                Phase::Bad => SocialPhase::Bad,
            },
            other: if other.is_empty() {
                "someone".into()
            } else {
                other.into()
            },
        }),
        LineKind::Use => {
            let def = some(&req.object).and_then(|o| content.object(&o));
            let interaction = def.and_then(|d| {
                d.interactions
                    .iter()
                    .find(|i| Some(&i.id) == req.interaction.as_ref())
            });
            let k = &f.layout.sim;
            let recipe_index = k.recipe.map_or(0, |r| row_at(f, req.row, r) as i64);
            let recipe = (recipe_index > 0)
                .then(|| f.layout.recipes.as_ref()?.get(recipe_index as usize - 1))
                .flatten()
                .and_then(|id| content.recipes.iter().find(|r| &r.id == id))
                .map(|r| r.label.clone());
            let what = interaction
                .map(|i| i.label.clone())
                .or_else(|| some(&req.tag))
                .filter(|s| !s.is_empty())?;
            let detail = match (recipe, def) {
                (Some(r), _) => format!("({})", r.to_lowercase()),
                (None, Some(d)) => format!("({})", lower_first(&d.name)),
                _ => String::new(),
            };
            let action = [what.to_lowercase(), detail]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            Some(LineEvent::Use { action })
        }
        LineKind::Emotion => {
            let e =
                some(&req.emotion).and_then(|id| content.emotions.iter().find(|x| x.id == id))?;
            Some(LineEvent::Emotion {
                emotion: e.label.to_lowercase(),
            })
        }
        LineKind::Thought => {
            let kind = req.thought.filter(|t| *t != 0.0)?;
            let id = thought_id(kind)?;
            Some(LineEvent::Thought {
                thought: id.into(),
                subject: thought_subject(content, w, kind, req.thought_subject.unwrap_or(0.0)),
            })
        }
        // (A name called out is said as it is.)
        LineKind::Call => None,
    }
}

/// A thought's subject in words: the activity, goal, room, broken thing.
fn thought_subject(content: &Content, w: &dyn TalkWorld, kind: f64, subject: f64) -> String {
    match kind as i64 {
        4 => lower_first(&w.goal_text_of(subject)),
        5 | 6 => {
            let room = (subject / 8.0).floor();
            if room == 0.0 {
                "garden".into()
            } else {
                content
                    .room_kinds
                    .get((room - 1.0).max(0.0) as usize)
                    .filter(|_| room >= 1.0)
                    .and_then(|k| k.label.clone())
                    .map_or_else(|| "room".into(), |l| l.to_lowercase())
            }
        }
        7 => lower_first(
            content
                .object_list
                .get(subject.max(0.0) as usize)
                .map_or("thing", |o| o.name.as_str()),
        ),
        8..=10 => String::new(),
        _ => content
            .activities
            .get(subject.max(0.0) as usize)
            .filter(|_| subject >= 0.0)
            .map_or_else(|| "do it".into(), |a| a.label.to_lowercase()),
    }
}

/// Where they are: at home (and which room), visiting someone, at a public place or out.
fn place_of(
    text: &TalkText,
    content: &Content,
    w: &dyn TalkWorld,
    plot: Option<f64>,
    household: f64,
    x: f64,
    z: f64,
) -> String {
    let s = &text.situation;
    let Some(plot) = plot else {
        return s.out.clone();
    };
    let home = w
        .households()
        .iter()
        .find(|h| h.id == household)
        .and_then(|h| h.plot);
    if Some(plot) == home {
        return match room_name(content, w, x, z) {
            Some(room) => s.home_room.replace("{subject}", &room),
            None => s.home.clone(),
        };
    }
    if let Some(host) = w.households().iter().find(|h| h.plot == Some(plot)) {
        return s
            .visiting
            .replace("{subject}", &format!("the {} home", host.name));
    }
    w.public_place(plot)
        .map_or_else(|| s.out.clone(), |name| format!("at {name}"))
}

/// The kind of room at a spot of the player's home (the only one with room kinds), if any.
fn room_name(content: &Content, w: &dyn TalkWorld, x: f64, z: f64) -> Option<String> {
    let room = w.room(w.room_at(x, z)?)?;
    if room.garden {
        return Some("garden".into());
    }
    let kind = content.room_kinds.get(room.kind? as usize)?;
    kind.label.as_ref().map(|l| l.to_lowercase())
}

/// What `b` is to `a`: family, partner, or how friendly they are.
fn relation_of(text: &TalkText, w: &dyn TalkWorld, a: f64, b: f64) -> String {
    let rel = &text.relations;
    let get = |k: &str| rel.get(k).cloned().unwrap_or_default();
    let Some(r) = w.relationship(a, b) else {
        return get("stranger");
    };
    if r.partners {
        return get("partner");
    }
    if let Some(kin) = r.kin {
        return rel
            .get(kin_key(kin))
            .cloned()
            .unwrap_or_else(|| get("friend"));
    }
    let back = w.relationship(b, a).map_or(r.friendship, |x| x.friendship);
    let key = match w.friend_label(r.friendship, back) {
        "Enemy" => "enemy",
        "Disliked" => "disliked",
        "Best friend" => "bestFriend",
        "Good friend" => "goodFriend",
        "Friend" => "friend",
        _ => "acquaintance",
    };
    rel.get(key)
        .filter(|s| !s.is_empty())
        .cloned()
        .unwrap_or_else(|| get("acquaintance"))
}

fn kin_key(k: Kin) -> &'static str {
    match k {
        Kin::Parent => "parent",
        Kin::Child => "child",
        Kin::Sibling => "sibling",
    }
}
