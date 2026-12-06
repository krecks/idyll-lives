//! Chosen speed and holds: a port of web/src/game/speed.ts (W0-104).

//! The game's speed: the one the player chose, and what holds time still over it. The simulation
//! runs at the player's speed when nothing holds it, else at 0; a speed chosen while held is the
//! one it comes back at. The time (ms, the performance clock) is passed in where the TS read it.

/// Why time stands still: the game is still loading (until `reveal`), a menu or window is open
/// (`setMenuPause`), or the player is in Build or Create.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpeedHold {
    Loading,
    Menu,
    Build,
}

/// Super speed (sim-core `clock::SUPER_SPEED`): as fast as the machine goes, up to 30x, and up to 60x while
/// the household is all asleep or out. With the setting the simulation goes to it on its own as the household
/// falls quiet, and back to the speed before it as that ends; picked by the player, it stays.
pub const SUPER_SPEED: f64 = 4.0;
/// How long after a speed is sent the simulation's views may still be from before it (ms).
const SETTLE_MS: f64 = 300.0;

pub struct GameSpeed {
    /// The speed the player chose (0: paused).
    pub chosen: f64,
    /// The last speed above 0 (Space resumes at it).
    pub last: f64,
    /// Whether super speed is the player's: the last speed sent was it (sim-core's `apply_set_speed` makes any sent
    /// speed the player's), not one the simulation went to by itself (`follow`).
    pub super_picked: bool,
    send: Box<dyn FnMut(f64)>,
    holds: Vec<SpeedHold>,
    /// When a speed was last sent (ms, performance clock).
    sent_at: f64,
}

impl GameSpeed {
    /// `send`: runs the simulation at a speed (and shows it), each time that changes. Loading holds
    /// time from the start (the simulation starts paused: `SimBridge.start`). `saved`: the speed the
    /// game was saved at, which play resumes at (a game saved paused, under a menu or in Build: at 1).
    pub fn new(send: Box<dyn FnMut(f64)>, saved: f64) -> Self {
        let chosen = if saved > 0.0 { saved } else { 1.0 };
        GameSpeed {
            chosen,
            last: chosen,
            super_picked: false,
            send,
            holds: vec![SpeedHold::Loading],
            sent_at: f64::NEG_INFINITY,
        }
    }

    /// The speed the simulation runs at.
    pub fn running(&self) -> f64 {
        if self.holds.is_empty() {
            self.chosen
        } else {
            0.0
        }
    }

    /// The player's speed (applied at once, or when nothing holds time any more). Super speed picked while the
    /// simulation is at it by itself is sent all the same: from then on it is the player's, and stays when the
    /// household wakes (sim-core `apply_set_speed`; unsent, it dropped back to the speed before it).
    pub fn choose(&mut self, speed: f64, now: f64) {
        let was = self.running();
        self.chosen = speed;
        if speed > 0.0 {
            self.last = speed;
        }
        self.changed(was, speed == SUPER_SPEED && self.holds.is_empty(), now);
    }

    /// The simulation changed speed on its own (`speed`, from its UI view): super speed by itself started as
    /// the household fell quiet, or ended as someone woke or came home. The player's speed follows it without
    /// sending it back; under a hold, the speed given back stays as it was. Only super speed's comings and
    /// goings, and not just after a speed was sent: any other difference is a view from before the player's
    /// last pick. `now`: ms.
    pub fn follow(&mut self, speed: f64, now: f64) {
        if !self.holds.is_empty() || speed == self.chosen || now - self.sent_at < SETTLE_MS {
            return;
        }
        if speed != SUPER_SPEED && self.chosen != SUPER_SPEED {
            return;
        }
        self.chosen = speed;
        if speed > 0.0 {
            self.last = speed;
        }
        self.super_picked = false;
    }

    /// Holds time still for `reason` (`on`), or lets go of it.
    pub fn hold(&mut self, reason: SpeedHold, on: bool, now: f64) {
        let was = self.running();
        if on {
            if !self.holds.contains(&reason) {
                self.holds.push(reason);
            }
        } else {
            self.holds.retain(|h| *h != reason);
        }
        self.changed(was, false, now);
    }

    /// Sends the running speed if it changed from `was`, or anyway (`force`).
    fn changed(&mut self, was: f64, force: bool, now: f64) {
        let running = self.running();
        if !force && running == was {
            return;
        }
        self.sent_at = now;
        if running > 0.0 {
            self.super_picked = running == SUPER_SPEED;
        }
        (self.send)(running);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    const T: f64 = 5000.0;

    /// A speed (for a game saved at `saved`), and what it sent the simulation.
    fn speed(saved: f64) -> (GameSpeed, Rc<RefCell<Vec<f64>>>) {
        let sent = Rc::new(RefCell::new(Vec::new()));
        let s = sent.clone();
        (
            GameSpeed::new(Box::new(move |v| s.borrow_mut().push(v)), saved),
            sent,
        )
    }
    fn sent(v: &Rc<RefCell<Vec<f64>>>) -> Vec<f64> {
        v.borrow().clone()
    }

    #[test]
    fn loading_holds_time_the_game_starts_at_the_speed_chosen_for_it() {
        let (mut s, v) = speed(1.0);
        assert_eq!(s.running(), 0.0);
        s.choose(3.0, T);
        assert!(sent(&v).is_empty());
        s.hold(SpeedHold::Loading, false, T);
        assert_eq!(sent(&v), [3.0]);
    }

    #[test]
    fn a_window_left_while_loading_keeps_time_still_then_gives_the_start_speed_back() {
        let (mut s, v) = speed(1.0);
        s.hold(SpeedHold::Menu, true, T);
        s.choose(2.0, T);
        s.hold(SpeedHold::Loading, false, T);
        assert!(sent(&v).is_empty());
        s.hold(SpeedHold::Menu, false, T);
        assert_eq!(sent(&v), [2.0]);
    }

    #[test]
    fn build_under_the_pause_menu() {
        let (mut s, v) = speed(1.0);
        s.choose(3.0, T);
        s.hold(SpeedHold::Loading, false, T);
        s.hold(SpeedHold::Build, true, T);
        s.hold(SpeedHold::Menu, true, T);
        s.hold(SpeedHold::Build, false, T);
        assert_eq!(s.running(), 0.0);
        s.hold(SpeedHold::Menu, false, T);
        assert_eq!(s.running(), 3.0);
        assert_eq!(sent(&v), [3.0, 0.0, 3.0]);
    }

    #[test]
    fn live_does_not_come_back_stuck_at_0_after_a_menu_opened_in_build() {
        let (mut s, _) = speed(1.0);
        s.choose(2.0, T);
        s.hold(SpeedHold::Loading, false, T);
        s.hold(SpeedHold::Build, true, T);
        s.hold(SpeedHold::Menu, true, T);
        s.hold(SpeedHold::Menu, false, T);
        assert_eq!(s.running(), 0.0);
        s.hold(SpeedHold::Build, false, T);
        assert_eq!(s.running(), 2.0);
    }

    #[test]
    fn the_planner_holds_time_a_speed_picked_meanwhile_is_the_one_given_back() {
        let (mut s, v) = speed(1.0);
        s.choose(1.0, T);
        s.hold(SpeedHold::Loading, false, T);
        s.hold(SpeedHold::Menu, true, T);
        s.choose(4.0, T);
        assert_eq!(s.running(), 0.0);
        s.hold(SpeedHold::Menu, false, T);
        assert_eq!(sent(&v), [1.0, 0.0, 4.0]);
    }

    #[test]
    fn a_hold_set_twice_or_let_go_of_twice_sends_nothing_more() {
        let (mut s, v) = speed(1.0);
        s.choose(2.0, T);
        s.hold(SpeedHold::Loading, false, T);
        s.hold(SpeedHold::Menu, true, T);
        s.hold(SpeedHold::Menu, true, T);
        s.hold(SpeedHold::Build, false, T);
        s.hold(SpeedHold::Menu, false, T);
        s.hold(SpeedHold::Menu, false, T);
        assert_eq!(sent(&v), [2.0, 0.0, 2.0]);
    }

    #[test]
    fn a_loaded_game_resumes_at_the_speed_it_was_saved_at_held_still_until_it_is_shown() {
        let (mut s, v) = speed(3.0);
        assert_eq!(s.running(), 0.0);
        s.hold(SpeedHold::Loading, false, T);
        assert_eq!(sent(&v), [3.0]);
        s.choose(0.0, T);
        assert_eq!(s.last, 3.0);
    }

    #[test]
    fn a_game_saved_paused_resumes_at_1_a_new_one_starts_at_1() {
        let (mut paused, pv) = speed(0.0);
        paused.hold(SpeedHold::Loading, false, T);
        assert_eq!(sent(&pv), [1.0]);
        let (mut fresh, fv) = speed(1.0);
        fresh.hold(SpeedHold::Loading, false, T);
        assert_eq!(sent(&fv), [1.0]);
    }

    #[test]
    fn pausing_keeps_the_last_speed_to_resume_at() {
        let (mut s, _) = speed(1.0);
        s.choose(4.0, T);
        s.choose(0.0, T);
        assert_eq!(s.chosen, 0.0);
        assert_eq!(s.last, 4.0);
    }

    #[test]
    fn super_speed_starting_and_ending_on_its_own_the_speed_shown_follows_nothing_is_sent_back() {
        let (mut s, v) = speed(1.0);
        s.choose(2.0, T);
        s.hold(SpeedHold::Loading, false, T);
        // A view from just after the speed was sent is from before it: not followed.
        s.follow(4.0, T);
        assert_eq!(s.chosen, 2.0);
        s.follow(4.0, T + 1000.0);
        assert_eq!(s.chosen, 4.0);
        s.follow(2.0, T + 2000.0);
        assert_eq!(s.chosen, 2.0);
        assert_eq!(sent(&v), [2.0]);
    }

    #[test]
    fn super_speed_picked_while_the_simulation_is_at_it_by_itself_is_sent_so_it_stays_the_players()
    {
        let (mut s, v) = speed(1.0);
        s.choose(1.0, T);
        s.hold(SpeedHold::Loading, false, T);
        s.follow(4.0, T + 1000.0);
        assert_eq!(s.chosen, 4.0);
        assert_eq!(sent(&v), [1.0]);
        s.choose(4.0, T + 1000.0);
        assert_eq!(sent(&v), [1.0, 4.0]);
        // Under a hold it waits, as any pick does; another speed picked again is not sent again.
        s.hold(SpeedHold::Menu, true, T + 1000.0);
        s.choose(4.0, T + 1000.0);
        assert_eq!(sent(&v), [1.0, 4.0, 0.0]);
        s.hold(SpeedHold::Menu, false, T + 1000.0);
        s.choose(2.0, T + 1000.0);
        s.choose(2.0, T + 1000.0);
        assert_eq!(sent(&v), [1.0, 4.0, 0.0, 4.0, 2.0]);
    }

    #[test]
    fn whose_super_speed_it_is_the_players_pick_or_the_simulations_own() {
        let (mut s, _) = speed(1.0);
        s.choose(2.0, T);
        s.hold(SpeedHold::Loading, false, T);
        s.follow(4.0, T + 1000.0);
        assert!(!s.super_picked);
        s.choose(4.0, T + 1000.0);
        assert!(s.super_picked);
        s.choose(1.0, T + 1000.0);
        assert!(!s.super_picked);
        // A game saved at super speed: sent as play starts, so the player's.
        let (mut saved, _) = speed(4.0);
        saved.hold(SpeedHold::Loading, false, T);
        assert!(saved.super_picked);
    }

    #[test]
    fn only_super_speeds_comings_and_goings_are_followed_and_not_under_a_hold() {
        let (mut s, _) = speed(1.0);
        s.choose(3.0, T);
        s.hold(SpeedHold::Loading, false, T);
        let later = T + 1000.0;
        // Another speed than the player's: a view from before their pick.
        s.follow(1.0, later);
        assert_eq!(s.chosen, 3.0);
        s.hold(SpeedHold::Menu, true, T);
        s.follow(4.0, later);
        assert_eq!(s.chosen, 3.0);
        s.hold(SpeedHold::Menu, false, T);
        s.follow(4.0, T + 1000.0);
        assert_eq!(s.chosen, 4.0);
        // Pausing at super speed resumes at it.
        s.choose(0.0, T + 1000.0);
        assert_eq!(s.last, 4.0);
    }

    /// tickRates: super speed is sim-core's `clock::SUPER_SPEED`, and its `MAX_SPEED`.
    #[test]
    fn super_speed_is_sim_cores() {
        let clock = include_str!("../../../sim-core/src/clock.rs");
        let constant = |name: &str| -> f64 {
            let at = clock.find(&format!("pub const {name}: ")).expect(name);
            let line = clock[at..].lines().next().unwrap();
            line.split("= ")
                .nth(1)
                .unwrap()
                .trim_end_matches(';')
                .parse()
                .unwrap()
        };
        assert_eq!(SUPER_SPEED, constant("SUPER_SPEED"));
        assert_eq!(SUPER_SPEED, constant("MAX_SPEED"));
    }
}
