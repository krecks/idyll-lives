//! Mixer volume application over `client_base::audio_lifecycle::Lifecycle`.

use crate::commands::{Mixer, Port};
use crate::made::Maker;
use crate::wire;
use client_base::settings::Settings;

/// Seconds the master volume takes to fade out or back in as the window loses or gets focus.
pub const FOCUS_FADE: f64 = 0.15;

pub use client_base::audio_lifecycle::{Action, Ctx, EFFECTS_LEVEL, Lifecycle};

/// Writes the volumes the settings ask for, only what changed: the buses at once, the master as a 150 ms fade.
pub fn apply<P: Port, M: Maker>(life: &mut Lifecycle, mixer: &mut Mixer<P, M>, s: &Settings) {
    let (buses, master) = life.sync_volumes(s);
    for (bus, level) in buses.into_iter().enumerate() {
        if let Some(level) = level {
            mixer.mix(wire::BUS_GAIN + bus as u32, level, 0.0);
        }
    }
    if let Some(target) = master {
        mixer.mix(wire::MASTER, target, FOCUS_FADE / 3.0);
    }
}
