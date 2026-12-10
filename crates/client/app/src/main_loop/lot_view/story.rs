//! What the game says of itself for the screens.

/// What the game says of itself for the screens: the clock, the player's household and who lives in it.
#[derive(Default)]
pub struct Story {
    pub day: f64,
    pub minute: f64,
    /// The player's household: its id and name (from the first world).
    pub home: Option<f64>,
    pub household: String,
    /// Every resident told so far: name and household.
    names: std::collections::BTreeMap<u64, (String, Option<f64>)>,
    /// Counts up when anything here changed.
    pub generation: u64,
}

impl Story {
    pub(super) fn hear(&mut self, u: &client_base::protocol_ui::UiUpdate) {
        (self.day, self.minute) = (u.day, u.minute);
        for sim in u.sims.iter().flatten() {
            let e = self.names.entry(sim.id as u64).or_default();
            if let Some(Some(name)) = &sim.name {
                e.0.clone_from(name);
            }
            if let Some(household) = sim.household {
                e.1 = household;
            }
        }
        for gone in u.sims_gone.iter().flatten() {
            self.names.remove(&(*gone as u64));
        }
        self.generation += 1;
    }

    /// The player's residents' names.
    pub fn members(&self) -> Vec<String> {
        self.names
            .values()
            .filter(|(_, h)| self.home.is_some() && *h == self.home)
            .map(|(n, _)| n.clone())
            .collect()
    }
}
