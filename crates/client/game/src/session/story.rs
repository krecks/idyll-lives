//! Story events as they come (`session.ts` `onStory`): the open journal, the feed, a chime, and a moment at normal
//! speed for the household's big moments. `aboutUs` and `storyTone` are `ui/story.ts`'s.

use super::Session;
use crate::state::{FeedEntry, GameMode};
use client_base::protocol_build::FORMER;
use client_base::protocol_ui::SocialEvent;
use client_logic::speed::SUPER_SPEED;

/// How long a story-feed entry stays visible (ms).
pub const FEED_MS: f64 = 12_000.0;
/// Story-feed entries shown at once.
pub const FEED_SIZE: usize = 3;
/// How long a big moment plays at normal speed before the game speeds up again (ms).
pub const SLOW_MS: f64 = 25_000.0;
/// Story events the journal keeps: as many as the simulation does (`EVENT_LOG_CAPACITY`).
pub const JOURNAL_SIZE: usize = 300;

const LOVE: [&str; 7] = [
    "crush",
    "firstKiss",
    "startedDating",
    "movedInWith",
    "expecting",
    "born",
    "adopted",
];
const BAD: [&str; 14] = [
    "died",
    "becameEnemies",
    "brokeUp",
    "fight",
    "jealous",
    "proposalRejected",
    "missedWork",
    "rentDebt",
    "fired",
    "broke",
    "accident",
    "turnedAway",
    "deniedAgain",
    "sentBack",
];

/// An event's tone: `love`, `bad` or `good` (`storyTone`).
pub fn story_tone(kind: &str) -> &'static str {
    if LOVE.contains(&kind) {
        "love"
    } else if BAD.contains(&kind) {
        "bad"
    } else {
        "good"
    }
}

impl Session {
    /// Whether an event is about the player's household (`aboutUs`).
    pub fn about_us(&self, e: &SocialEvent) -> bool {
        let people = &self.game.people;
        [Some(e.a), Some(e.b), e.c].iter().flatten().any(|id| {
            *id < FORMER
                && people
                    .everyone
                    .iter()
                    .find(|s| s.id == *id)
                    .and_then(|s| {
                        people
                            .households
                            .get(s.household as usize)
                            .filter(|_| s.household >= 0.0)
                    })
                    .is_some_and(|h| h.player)
        })
    }

    pub(crate) fn on_story(&mut self, fresh: &[SocialEvent]) {
        let now = self.now;
        // The open journal keeps up (it's fetched again when it opens).
        if self.game.live.journal_open && !self.game.live.journal.is_empty() {
            let journal = &mut self.game.live.journal;
            journal.extend_from_slice(fresh);
            let over = journal.len().saturating_sub(JOURNAL_SIZE);
            journal.drain(..over);
        }
        let ours: Vec<SocialEvent> = fresh.iter().filter(|e| self.about_us(e)).cloned().collect();
        self.director.note_events(&ours, now);
        // The feed: what happens to the household (the neighbours' news stays theirs).
        let news: Vec<&SocialEvent> = ours
            .iter()
            .filter(|e| e.importance >= 1.0 || e.kind == "skillUp")
            .collect();
        if !news.is_empty() {
            let feed = &mut self.game.live.feed;
            feed.retain(|f| now - f.at < FEED_MS);
            feed.extend(news.into_iter().map(|event| FeedEntry {
                event: event.clone(),
                at: now,
            }));
            let over = feed.len().saturating_sub(FEED_SIZE);
            feed.drain(..over);
        }
        // Big moments at home are worth seeing at normal speed.
        let Some(big) = ours.iter().find(|e| e.importance >= 2.0) else {
            return;
        };
        let live = self.game.live.mode == GameMode::Live;
        // A chime for the household's milestones (a sad one for bad news).
        if self.revealed && live {
            self.play(if story_tone(&big.kind) == "bad" {
                "notifyLow"
            } else {
                "notify"
            });
        }
        let speed = self.game.clock.speed;
        if self.settings.auto_slow && live && speed >= 3.0 {
            // (Super speed the player picked comes back after it; one the simulation went to by itself, not so
            // soon after a big moment (the household isn't quiet): 10×.)
            let from = if speed >= SUPER_SPEED && self.speed.super_picked {
                SUPER_SPEED
            } else {
                speed.min(3.0)
            };
            self.choose_speed(1.0, false);
            self.slowed_from = Some(from);
            self.slow_until = now + SLOW_MS;
            self.toast("Slowed down for a moment");
        }
    }

    /// The whole story so far (`Effect::Events`' answer): the journal's.
    pub fn journal(&mut self, events: Vec<SocialEvent>) {
        self.game.live.journal = events;
    }
}
