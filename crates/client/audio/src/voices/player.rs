//! Plays the residents' voice clips (`voice/player.ts`): the voices' bus ("Voice volume"), each clip at its place: a
//! pan so a voice comes from where the resident is on screen, the reverb of the room they speak in, and a wall's
//! muffling when the camera is in on another room. A voice is not made quieter by the camera's distance. While a clip
//! plays the world's sounds give way to it (the mixer's duck follows the voices' bus, so no count is kept here).
//!
//! A clip is uploaded first (a few quanta for a long line), then starts; a hidden tab stops them (their audio
//! stops, so they would never reach their end, and lines wait for it).

use crate::commands::{Mixer, Place, Port, SPEECH};
use crate::made::Maker;
use crate::wire;

/// The clips' sample rate (`voice/protocol.ts` `SAMPLE_RATE`).
pub const SAMPLE_RATE: f32 = 44_100.0;

struct Clip {
    id: u32,
    buf: u16,
    place: Place,
    voice: Option<u16>,
    /// Audio time its first sample is heard (the card's latency included), once it started.
    heard: Option<f64>,
}

#[derive(Default)]
pub struct Clips {
    next: u32,
    active: Vec<Clip>,
    ended: Vec<u32>,
}

impl Clips {
    /// Plays a clip at `place` (the menus: in the middle, with no room): its handle, None if it cannot be made.
    pub fn play<P: Port, M: Maker>(
        &mut self,
        mixer: &mut Mixer<P, M>,
        running: bool,
        samples: Vec<f32>,
        rate: f32,
        place: Place,
    ) -> Option<u32> {
        if !running {
            return None;
        }
        let buf = mixer.clip(samples, rate)?;
        self.next += 1;
        self.active.push(Clip {
            id: self.next,
            buf,
            place,
            voice: None,
            heard: None,
        });
        Some(self.next)
    }

    /// Where the speaker is now.
    pub fn set_place<P: Port, M: Maker>(&mut self, mixer: &mut Mixer<P, M>, id: u32, place: Place) {
        if let Some(c) = self.active.iter_mut().find(|c| c.id == id) {
            c.place = place;
            if let Some(v) = c.voice {
                mixer.place(v, &place, false);
            }
        }
    }

    /// Audio time the clip's first sample is heard, once it has started.
    pub fn heard_at(&self, id: u32) -> Option<f64> {
        self.active.iter().find(|c| c.id == id)?.heard
    }

    /// Clips playing or waiting to start.
    pub fn count(&self) -> usize {
        self.active.len()
    }

    /// Stops a clip (it ends at once, even while the audio is stopped and no end would come).
    pub fn stop<P: Port, M: Maker>(&mut self, mixer: &mut Mixer<P, M>, id: u32) {
        if let Some(i) = self.active.iter().position(|c| c.id == id) {
            let c = self.active.remove(i);
            self.finish(mixer, c);
        }
    }

    /// Every clip stops (a hidden tab).
    pub fn stop_all<P: Port, M: Maker>(&mut self, mixer: &mut Mixer<P, M>) {
        for c in std::mem::take(&mut self.active) {
            self.finish(mixer, c);
        }
    }

    fn finish<P: Port, M: Maker>(&mut self, mixer: &mut Mixer<P, M>, c: Clip) {
        if let Some(v) = c.voice {
            mixer.stop(v);
        }
        mixer.free(c.buf);
        self.ended.push(c.id);
    }

    /// The clips that ended since last asked.
    pub fn take_ended(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.ended)
    }

    /// Each tick: clips whose upload is done start, clips that ran out end.
    pub fn tick<P: Port, M: Maker>(&mut self, mixer: &mut Mixer<P, M>) {
        let latency = mixer.latency();
        let mut done = Vec::new();
        for (i, c) in self.active.iter_mut().enumerate() {
            match c.voice {
                None => {
                    let Some(s) = mixer.clip_ready(c.buf) else {
                        continue;
                    };
                    let Some(v) =
                        mixer.play(&SPEECH, s, wire::VOICES, wire::PLACED, false, 0.0, 0.0, 1.0)
                    else {
                        continue;
                    };
                    mixer.place(v, &c.place, true);
                    c.voice = Some(v);
                    c.heard = Some(mixer.now() + latency);
                }
                Some(v) if !mixer.on(v) => done.push(i),
                Some(_) => {}
            }
        }
        for i in done.into_iter().rev() {
            let c = self.active.remove(i);
            self.finish(mixer, c);
        }
    }
}
