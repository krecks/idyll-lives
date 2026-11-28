//! The mixer's commands as they cross the ring (RUST-PLAN.md 1.2): fixed 16-byte records, four little-endian
//! words. Word 0 holds the op in its low byte and a voice, buffer or room number in its high 16 bits. No
//! dependencies, so a producer (the client, a job worker) takes this file in by `#[path]` and the two sides cannot
//! drift apart.

/// A sound's samples, waiting in the stage at float `w1`, `w2` frames of `w3` channels (planar), become buffer `a`.
pub const UPLOAD: u32 = 1;
/// Voice `a` plays buffer `w1 & 0xffff` (looped when bit 31 is set) from frame `w2` (the low 32 bits of the
/// engine's frame count; 0: at once), at gain `w3`. Its other settings go back to their defaults.
pub const PLAY: u32 = 2;
/// Voice `a`'s setting `w1` moves to `w2` (an f32), eased (`setTargetAtTime`, 0.1 s) when `w3` is not 0, else at once.
pub const SET: u32 = 3;
/// Voice `a` stops.
pub const STOP: u32 = 4;
/// The master gain moves to `w2`, eased when `w3` is not 0.
pub const MASTER: u32 = 5;
/// Room `a` (0 to 2) convolves with buffer `w1` (a stereo impulse response).
pub const ROOM: u32 = 6;

/// A voice's settings (`SET`'s `w1`).
pub const GAIN: u32 = 0;
/// -1 left to 1 right, as a `StereoPannerNode`.
pub const PAN: u32 = 1;
/// Playback rate (1: as made).
pub const RATE: u32 = 2;
/// The low-pass's corner in Hz (at or over half the rate: no filter).
pub const CUTOFF: u32 = 3;
/// The send to room 0; rooms 1 and 2 follow.
pub const SEND: u32 = 4;

pub type Record = [u32; 4];

fn head(op: u32, a: u16) -> u32 {
    op | (a as u32) << 16
}

pub fn upload(buf: u16, stage: u32, frames: u32, channels: u32) -> Record {
    [head(UPLOAD, buf), stage, frames, channels]
}

pub fn play(voice: u16, buf: u16, looped: bool, start: u32, gain: f32) -> Record {
    [
        head(PLAY, voice),
        buf as u32 | (looped as u32) << 31,
        start,
        gain.to_bits(),
    ]
}

pub fn set(voice: u16, setting: u32, value: f32, eased: bool) -> Record {
    [head(SET, voice), setting, value.to_bits(), eased as u32]
}

pub fn stop(voice: u16) -> Record {
    [head(STOP, voice), 0, 0, 0]
}

pub fn master(gain: f32, eased: bool) -> Record {
    [head(MASTER, 0), 0, gain.to_bits(), eased as u32]
}

pub fn room(room: u16, buf: u16) -> Record {
    [head(ROOM, room), buf as u32, 0, 0]
}
