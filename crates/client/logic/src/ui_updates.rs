//! Applying change-only HUD updates: a port of web/src/game/uiUpdates.ts (W0-105).

use std::collections::HashMap;
use std::sync::Arc;

use client_base::protocol_ui::{
    FundsView, PlanPatch, PlanView, RelationshipView, RoomView, SimPatch, SimView, UiUpdate,
};

/// A JS `Map<number, V>`: iterates in insertion order (setting an existing key keeps its place).
pub struct OrderedMap<V> {
    entries: HashMap<u64, (u64, Arc<V>)>,
    next: u64,
}

impl<V> Default for OrderedMap<V> {
    fn default() -> Self {
        OrderedMap {
            entries: HashMap::new(),
            next: 0,
        }
    }
}

impl<V> OrderedMap<V> {
    // `+ 0.0` turns -0 into 0, which a JS Map also treats as one key.
    fn key(k: f64) -> u64 {
        (k + 0.0).to_bits()
    }

    pub fn get(&self, k: f64) -> Option<&Arc<V>> {
        self.entries.get(&Self::key(k)).map(|e| &e.1)
    }

    fn set(&mut self, k: f64, v: Arc<V>) {
        let key = Self::key(k);
        match self.entries.get_mut(&key) {
            Some(e) => e.1 = v,
            None => {
                self.entries.insert(key, (self.next, v));
                self.next += 1;
            }
        }
    }

    fn delete(&mut self, k: f64) {
        self.entries.remove(&Self::key(k));
    }

    fn clear(&mut self) {
        self.entries.clear();
    }

    /// The values in insertion order.
    fn values(&self) -> Vec<Arc<V>> {
        let mut all: Vec<&(u64, Arc<V>)> = self.entries.values().collect();
        all.sort_by_key(|e| e.0);
        all.into_iter().map(|e| e.1.clone()).collect()
    }
}

/// The lists an update changed (None: unchanged).
pub struct UiChanges {
    pub sims: Option<Vec<Arc<SimView>>>,
    pub relationships: Option<Vec<Arc<RelationshipView>>>,
    pub rooms: Option<Vec<Arc<RoomView>>>,
}

/// The main thread's copy of the HUD view, kept up to date from the worker's UI updates (changes
/// only, see `UiUpdate`). Unchanged residents, relationship pairs and rooms keep their objects,
/// so Svelte's keyed blocks and deriveds skip them; a list is only rebuilt when something in it
/// changed.
#[derive(Default)]
pub struct UiMirror {
    /// A full update arrived: changes apply on top of it.
    synced: bool,
    sims: OrderedMap<SimView>,
    /// By `a * 65536 + b`.
    relationships: OrderedMap<RelationshipView>,
    rooms: OrderedMap<RoomView>,
    /// Every household's money and home, by id.
    pub households: OrderedMap<FundsView>,
}

impl UiMirror {
    pub fn new() -> Self {
        Self::default()
    }

    /// Applies an update; None until the first full one (changes need something to change).
    pub fn apply(&mut self, u: &UiUpdate) -> Option<UiChanges> {
        if u.full {
            self.sims.clear();
            self.relationships.clear();
            self.rooms.clear();
            self.households.clear();
            self.synced = true;
        } else if !self.synced {
            return None;
        }
        for h in u.households.iter().flatten() {
            self.households.set(h.id, Arc::new(h.clone()));
        }
        Some(UiChanges {
            sims: self.apply_sims(u),
            relationships: self.apply_relationships(u),
            rooms: self.apply_rooms(u),
        })
    }

    fn apply_sims(&mut self, u: &UiUpdate) -> Option<Vec<Arc<SimView>>> {
        if !u.full && u.sims.is_none() && u.sims_gone.is_none() {
            return None;
        }
        for id in u.sims_gone.iter().flatten() {
            self.sims.delete(*id);
        }
        for patch in u.sims.iter().flatten() {
            let sim = patched(self.sims.get(patch.id).map(|s| &**s), patch);
            self.sims.set(patch.id, Arc::new(sim));
        }
        // In id order, as the worker lists them (someone new can take an old slot: the map's order isn't).
        let mut all = self.sims.values();
        all.sort_by(|a, b| a.id.total_cmp(&b.id));
        Some(all)
    }

    fn apply_relationships(&mut self, u: &UiUpdate) -> Option<Vec<Arc<RelationshipView>>> {
        if !u.full && u.relationships.is_none() && u.relationships_gone.is_none() {
            return None;
        }
        for [a, b] in u.relationships_gone.iter().flatten() {
            self.relationships.delete(a * 65536.0 + b);
        }
        for r in u.relationships.iter().flatten() {
            self.relationships
                .set(r.a * 65536.0 + r.b, Arc::new(r.clone()));
        }
        Some(self.relationships.values())
    }

    fn apply_rooms(&mut self, u: &UiUpdate) -> Option<Vec<Arc<RoomView>>> {
        if !u.full && u.rooms.is_none() && u.rooms_gone.is_none() {
            return None;
        }
        for id in u.rooms_gone.iter().flatten() {
            self.rooms.delete(*id);
        }
        for r in u.rooms.iter().flatten() {
            self.rooms.set(r.id, Arc::new(r.clone()));
        }
        Some(self.rooms.values())
    }
}

/// A resident's details while they aren't sent (`SimView.detail` false), and a new resident's start.
fn new_sim() -> SimView {
    SimView {
        id: -1.0,
        detail: false,
        name: String::new(),
        household: 0.0,
        traits: vec![],
        perks: vec![],
        age: None,
        stage: None,
        pension: None,
        plot: None,
        away_until: None,
        visiting: None,
        trip: None,
        ride: None,
        taxi: None,
        job: None,
        grade: None,
        needs: vec![],
        mood: 0.0,
        emotion: None,
        feelings: vec![],
        actions: vec![],
        skills: vec![],
        phone: None,
        homebound: None,
        plan: None,
    }
}

/// `{ ...plan, ...patch }`: a part the patch has replaces the plan's (a null of a part that can't be null is skipped).
fn patch_plan(plan: &mut PlanView, p: &PlanPatch) {
    if let Some(v) = &p.routines {
        plan.routines = v.clone();
    }
    if let Some(v) = &p.skip_household {
        plan.skip_household = v.clone();
    }
    if let Some(v) = &p.current {
        plan.current = v.clone();
    }
    if let Some(v) = &p.history {
        plan.history = v.clone();
    }
    if let Some(v) = &p.goals {
        plan.goals = v.clone();
    }
    if let Some(v) = &p.suggestions {
        plan.suggestions = v.clone();
    }
    if let Some(v) = &p.wishes {
        plan.wishes = v.clone();
    }
    if let Some(v) = &p.home_wishes {
        plan.home_wishes = v.clone();
    }
    if let Some(v) = p.adherence {
        plan.adherence = v;
    }
    if let Some(v) = &p.purchase {
        plan.purchase = v.clone();
    }
}

/// A new object for a resident with the changed fields (`null` drops an optional one).
/// A `null` for a field that can't be null (name, mood...) leaves it as it was.
fn patched(old: Option<&SimView>, patch: &SimPatch) -> SimView {
    let mut sim = old.cloned().unwrap_or_else(new_sim);
    sim.id = patch.id;
    if let Some(Some(v)) = patch.detail {
        sim.detail = v;
    }
    if let Some(Some(v)) = &patch.name {
        sim.name = v.clone();
    }
    if let Some(Some(v)) = patch.household {
        sim.household = v;
    }
    if let Some(Some(v)) = &patch.traits {
        sim.traits = v.clone();
    }
    if let Some(Some(v)) = &patch.perks {
        sim.perks = v.clone();
    }
    if let Some(v) = patch.age {
        sim.age = v;
    }
    if let Some(v) = &patch.stage {
        sim.stage = Some(v.clone());
    }
    if let Some(v) = patch.pension {
        sim.pension = v;
    }
    if let Some(v) = patch.plot {
        sim.plot = v;
    }
    if let Some(v) = patch.away_until {
        sim.away_until = v;
    }
    if let Some(v) = patch.visiting {
        sim.visiting = v;
    }
    if let Some(v) = &patch.trip {
        sim.trip = v.clone();
    }
    if let Some(v) = &patch.ride {
        sim.ride = v.clone();
    }
    if let Some(v) = &patch.taxi {
        sim.taxi = v.clone();
    }
    if let Some(v) = &patch.job {
        sim.job = v.clone();
    }
    if let Some(v) = patch.grade {
        sim.grade = v;
    }
    if let Some(Some(v)) = &patch.needs {
        sim.needs = v.clone();
    }
    if let Some(Some(v)) = patch.mood {
        sim.mood = v;
    }
    if let Some(v) = &patch.emotion {
        sim.emotion = v.clone();
    }
    if let Some(Some(v)) = &patch.feelings {
        sim.feelings = v.clone();
    }
    if let Some(Some(v)) = &patch.actions {
        sim.actions = v.clone();
    }
    if let Some(Some(v)) = &patch.skills {
        sim.skills = v.clone();
    }
    if let Some(v) = &patch.phone {
        sim.phone = v.clone();
    }
    if let Some(v) = &patch.homebound {
        sim.homebound = v.clone();
    }
    match &patch.plan {
        Some(None) => sim.plan = None,
        Some(Some(p)) => {
            // A plan that wasn't there starts from nothing (`{ ...undefined, ...plan }`).
            let mut plan = sim.plan.take().unwrap_or(PlanView {
                routines: vec![],
                skip_household: vec![],
                current: None,
                history: vec![],
                goals: vec![],
                suggestions: vec![],
                wishes: vec![],
                home_wishes: vec![],
                adherence: 0.0,
                purchase: None,
            });
            patch_plan(&mut plan, p);
            sim.plan = Some(plan);
        }
        None => {}
    }
    if patch.detail == Some(Some(false)) {
        let none = new_sim();
        sim.needs = none.needs;
        sim.mood = none.mood;
        sim.emotion = none.emotion;
        sim.feelings = none.feelings;
        sim.actions = none.actions;
        sim.skills = none.skills;
        sim.grade = None;
        sim.phone = None;
        sim.homebound = None;
        sim.plan = None;
    }
    sim
}

#[cfg(test)]
mod tests {
    use super::*;

    fn update(json: &str) -> UiUpdate {
        let base = r#""day":1,"weekday":0,"minute":0,"speed":1,"quiet":false,"autonomy":true,"lifespan":"normal","playerMoves":false"#;
        let text = if json.is_empty() {
            format!("{{{base}}}")
        } else {
            format!("{{{base},{json}}}")
        };
        serde_json::from_str(&text).unwrap()
    }

    // The TS patches are partial objects with `name` etc. missing; the Rust wire type needs the same JSON.
    fn names(list: &[Arc<SimView>]) -> Vec<String> {
        list.iter().map(|s| s.name.clone()).collect()
    }

    fn ids(list: &[Arc<SimView>]) -> Vec<f64> {
        list.iter().map(|s| s.id).collect()
    }

    #[test]
    fn a_full_update_then_changes_on_top() {
        let mut mirror = UiMirror::new();
        assert!(
            mirror
                .apply(&update(r#""full":false,"sims":[{"id":1,"name":"Ann"}]"#))
                .is_none()
        );
        mirror.apply(&update(
            r#""full":true,"sims":[{"id":1,"name":"Ann"},{"id":2,"name":"Bo","detail":true,"pension":40,"grade":3,"mood":5,"needs":[0.5]},{"id":3,"name":"Cy"}],"households":[{"id":7,"funds":1200,"rent":null,"bills":null}]"#,
        ));
        let kept = mirror
            .apply(&update(
                r#""full":false,"sims":[{"id":2,"pension":null,"detail":false}]"#,
            ))
            .unwrap();
        let sims = kept.sims.unwrap();
        assert_eq!(ids(&sims), vec![1.0, 2.0, 3.0]);
        let bo = &sims[1];
        assert_eq!(bo.name, "Bo");
        assert!(!bo.detail);
        assert!(bo.pension.is_none() && bo.grade.is_none());
        assert!(bo.needs.is_empty());
        assert_eq!(bo.mood, 0.0);
        assert!(kept.relationships.is_none());
        // (Someone new in an old slot: still listed in id order, then and after.)
        let again = mirror
            .apply(&update(
                r#""full":false,"simsGone":[1],"sims":[{"id":1,"name":"Di"}]"#,
            ))
            .unwrap();
        assert_eq!(names(&again.sims.unwrap()), vec!["Di", "Bo", "Cy"]);
        let after = mirror
            .apply(&update(
                r#""full":false,"simsGone":[3],"sims":[{"id":2,"mood":1}]"#,
            ))
            .unwrap();
        assert_eq!(names(&after.sims.unwrap()), vec!["Di", "Bo"]);
        assert_eq!(mirror.households.get(7.0).map(|h| h.funds), Some(1200.0));
    }
}
