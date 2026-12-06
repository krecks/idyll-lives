//! A toast with Accept / Decline when someone in the player's household comes up with a goal idea, asks to buy something, or
//! has a wish (`ui/planner/ideaToasts.ts`). Goal ideas are taken on or dismissed (as in the planner); a purchase is bought or
//! turned down (they ask again later). A wish is acted on (the catalog, Build mode, a repair); declining only closes the
//! toast, since the wish stays in the planner until it comes true. A toast goes by itself once its idea or wish is gone.
//!
//! Pure: the toasts are the screen's (`ToastSink`), what an answer does is returned as an `IdeaAction` for the session to
//! carry out. (The TS skips the work while a snapshot has the same ideas' sources as the last, by object identity; here the
//! ideas are worked out each time, which is as cheap as that check over the few residents of one household.)

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use client_base::content_index::Content;
use client_base::protocol_ui::{GoalView, SimView};
use client_logic::format::money;
use client_logic::planner::activity_label;
use client_ui::screens::planner::words::{WishAction, WishInfo, describe_home_wish, goal_text};

/// Asking toasts kept on screen at once (the oldest goes; it's still in the planner).
const MAX_OPEN: usize = 4;

/// What answering a toast asks of the game.
#[derive(Clone, Debug, PartialEq)]
pub enum IdeaAction {
    /// Take on goal idea `index` of resident `sim` (its place on their list now).
    AcceptSuggestion {
        sim: f64,
        index: usize,
    },
    DismissSuggestion {
        sim: f64,
        index: usize,
    },
    AcceptPurchase {
        sim: f64,
    },
    DeclinePurchase {
        sim: f64,
    },
    /// The catalog narrowed to what offers an activity (a skill), with a title.
    OpenCatalog {
        label: String,
        activity: String,
        skill: Option<String>,
    },
    /// A home wish acted on (`WishInfo::action`), for the named resident.
    Wish {
        info: WishInfo,
        name: String,
    },
}

/// A goal idea as it is on a list now: which, so a later answer finds it where it has moved to.
#[derive(Clone, Debug, PartialEq)]
enum Pending {
    Suggestion { sim: f64, key: String, accept: bool },
    Done(IdeaAction),
}

#[derive(Clone, Debug, PartialEq)]
struct Idea {
    text: String,
    icon: Option<String>,
    title: Option<String>,
    accept: Pending,
    decline: Option<Pending>,
}

/// What the ideas read of the game besides the residents.
pub trait IdeaWorld {
    fn content(&self) -> &Content;
    /// The thing `def` broken at home (a fix wish is about it), if there is one.
    fn broken_at_home(&self, def: &str) -> bool;
}

/// The screen's toasts.
pub trait ToastSink {
    /// An asking toast with Accept (titled `accept_title`) and Decline; its id.
    fn ask(&mut self, text: &str, icon: Option<&str>, accept_title: Option<&str>) -> u64;
    fn drop_toast(&mut self, id: u64);
    /// A chime: someone asks for an answer.
    fn chime(&mut self);
}

fn goal_key(g: &GoalView) -> String {
    format!(
        "{}:{}:{}:{}",
        g.def,
        g.skill.as_deref().unwrap_or(""),
        g.category.as_deref().unwrap_or(""),
        client_base::js::number_to_string(g.target)
    )
}

#[derive(Default)]
pub struct IdeaToasts {
    /// Residents whose ideas are known; what they had when they turned up isn't new.
    known: BTreeSet<u64>,
    /// Idea key -> toast id, oldest first.
    open: Vec<(String, u64)>,
    /// The keys seen in the last snapshot.
    last: BTreeSet<String>,
    /// The latest snapshot (a toast is answered later, when indices may have shifted).
    sims: Vec<Arc<SimView>>,
    /// What each open toast would do.
    ideas: BTreeMap<String, Idea>,
}

impl IdeaToasts {
    pub fn new() -> Self {
        Self::default()
    }

    /// Everything the residents of the household have in mind now, by key.
    fn ideas_of(&self, w: &dyn IdeaWorld) -> Vec<(String, Idea)> {
        // (A `Map`: in the order the keys came, a key said again keeping its place.)
        let mut out: Vec<(String, Idea)> = Vec::new();
        let put = |out: &mut Vec<(String, Idea)>, key: String, idea: Idea| match out
            .iter_mut()
            .find(|e| e.0 == key)
        {
            Some(e) => e.1 = idea,
            None => out.push((key, idea)),
        };
        let content = w.content();
        for s in &self.sims {
            let Some(plan) = &s.plan else { continue };
            let id = client_base::js::number_to_string(s.id);
            for g in &plan.suggestions {
                let key = goal_key(g);
                put(
                    &mut out,
                    format!("{id}|goal|{key}"),
                    Idea {
                        text: format!(
                            "{} has an idea: {}",
                            s.name,
                            goal_text(
                                content,
                                &g.def,
                                g.target,
                                g.skill.as_deref(),
                                g.category.as_deref(),
                                g.object.as_deref()
                            )
                        ),
                        icon: Some(if g.icon.is_empty() {
                            "icon.ui.calendar".into()
                        } else {
                            g.icon.clone()
                        }),
                        title: None,
                        accept: Pending::Suggestion {
                            sim: s.id,
                            key: key.clone(),
                            accept: true,
                        },
                        decline: Some(Pending::Suggestion {
                            sim: s.id,
                            key,
                            accept: false,
                        }),
                    },
                );
            }
            if let Some(buy) = &plan.purchase {
                let def = content.object(&buy.object);
                let thing = def.map_or("something".to_string(), |o| o.name.to_lowercase());
                let article = if thing.starts_with(['a', 'e', 'i', 'o', 'u']) {
                    "an"
                } else {
                    "a"
                };
                put(
                    &mut out,
                    format!(
                        "{id}|buy|{}:{}",
                        buy.object,
                        client_base::js::number_to_string(buy.declines)
                    ),
                    Idea {
                        text: format!(
                            "{} {} {article} {thing} ({})",
                            s.name,
                            if buy.declines != 0.0 {
                                "asks again for"
                            } else {
                                "would like to buy"
                            },
                            money(buy.price, &content.economy.currency)
                        ),
                        icon: Some(
                            def.and_then(|o| o.icon.clone())
                                .filter(|i| !i.is_empty())
                                .unwrap_or_else(|| "icon.ui.funds".into()),
                        ),
                        title: Some("Buy it and place it at home".into()),
                        accept: Pending::Done(IdeaAction::AcceptPurchase { sim: s.id }),
                        decline: Some(Pending::Done(IdeaAction::DeclinePurchase { sim: s.id })),
                    },
                );
            }
            for (activity, skill) in &plan.wishes {
                let label = activity_label(content, activity, skill.as_deref());
                put(
                    &mut out,
                    format!("{id}|place|{activity}:{}", skill.as_deref().unwrap_or("")),
                    Idea {
                        text: format!(
                            "{} would like somewhere to {}",
                            s.name,
                            label.to_lowercase()
                        ),
                        icon: content
                            .activity(activity)
                            .map(|a| a.icon.clone())
                            .filter(|i| !i.is_empty()),
                        title: Some("Find in catalog".into()),
                        accept: Pending::Done(IdeaAction::OpenCatalog {
                            label: format!("For {}: {label}", s.name),
                            activity: activity.clone(),
                            skill: skill.clone(),
                        }),
                        decline: None,
                    },
                );
            }
            for wish in &plan.home_wishes {
                if wish.fix.as_deref().is_some_and(|f| !w.broken_at_home(f)) {
                    continue;
                }
                let info = describe_home_wish(content, wish);
                let what = match &info.action {
                    Some(WishAction::Catalog { .. }) => Some("Find in catalog"),
                    Some(WishAction::Build) => Some("Build"),
                    Some(_) => Some("Repair"),
                    None => None,
                };
                let lower = {
                    let mut c = info.text.chars();
                    c.next().map_or(String::new(), |f| {
                        f.to_lowercase().collect::<String>() + c.as_str()
                    })
                };
                put(
                    &mut out,
                    format!("{id}|home|{}", info.key),
                    Idea {
                        text: format!("{} would like {lower}", s.name),
                        icon: Some(info.icon.clone()),
                        title: what.map(String::from),
                        accept: Pending::Done(IdeaAction::Wish {
                            info,
                            name: s.name.clone(),
                        }),
                        decline: None,
                    },
                );
            }
        }
        out
    }

    /// Each snapshot: toasts for new ideas, and away with those that are gone. `may_chime`: a new toast may play its chime
    /// now (not behind the loading screen, not out of Live).
    pub fn update(
        &mut self,
        next: &[Arc<SimView>],
        w: &dyn IdeaWorld,
        sink: &mut dyn ToastSink,
        may_chime: bool,
    ) {
        self.sims = next.to_vec();
        let now = self.ideas_of(w);
        let gone: Vec<(String, u64)> = self
            .open
            .iter()
            .filter(|(k, _)| !now.iter().any(|(n, _)| n == k))
            .cloned()
            .collect();
        for (key, id) in gone {
            sink.drop_toast(id);
            self.open.retain(|(k, _)| *k != key);
            self.ideas.remove(&key);
        }
        for (key, idea) in &now {
            let sim: u64 = key[..key.find('|').unwrap_or(key.len())]
                .parse()
                .unwrap_or(u64::MAX);
            if self.last.contains(key)
                || self.open.iter().any(|(k, _)| k == key)
                || !self.known.contains(&sim)
            {
                continue;
            }
            if self.open.len() >= MAX_OPEN {
                let (old_key, old_id) = self.open.remove(0);
                sink.drop_toast(old_id);
                self.ideas.remove(&old_key);
            }
            let id = sink.ask(&idea.text, idea.icon.as_deref(), idea.title.as_deref());
            self.open.push((key.clone(), id));
            self.ideas.insert(key.clone(), idea.clone());
            // (A chime: someone asks for an answer.)
            if may_chime {
                sink.chime();
            }
        }
        for s in &self.sims {
            if s.plan.is_some() {
                self.known.insert(s.id as u64);
            }
        }
        self.last = now.iter().map(|(k, _)| k.clone()).collect();
    }

    /// Toast `toast` was answered (`accept`: its Accept, else its Decline): what that asks of the game, if anything. The toast
    /// is taken from the open ones.
    pub fn answer(&mut self, toast: u64, accept: bool) -> Option<IdeaAction> {
        let at = self.open.iter().position(|(_, id)| *id == toast)?;
        let (key, _) = self.open.remove(at);
        let idea = self.ideas.remove(&key)?;
        let pending = if accept {
            Some(idea.accept)
        } else {
            idea.decline
        }?;
        match pending {
            Pending::Done(a) => Some(a),
            // (Where a goal idea is on the resident's list now, if it still is.)
            Pending::Suggestion { sim, key, accept } => {
                let index = self
                    .sims
                    .iter()
                    .find(|s| s.id == sim)?
                    .plan
                    .as_ref()?
                    .suggestions
                    .iter()
                    .position(|g| goal_key(g) == key)?;
                Some(if accept {
                    IdeaAction::AcceptSuggestion { sim, index }
                } else {
                    IdeaAction::DismissSuggestion { sim, index }
                })
            }
        }
    }

    /// Takes every asking toast down (the session ends).
    pub fn clear(&mut self, sink: &mut dyn ToastSink) {
        for (_, id) in self.open.drain(..) {
            sink.drop_toast(id);
        }
        self.ideas.clear();
    }
}
