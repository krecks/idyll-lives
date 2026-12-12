//! The mixer's commands as they cross the ring: fixed 16-byte records, four little-endian
//! words. Word 0 holds the op in its low byte, a few small fields in bits 8 to 15 (`UPLOAD`'s channels, `PLAY`'s
//! bus and route) and a voice, buffer or room number in its high 16 bits. No dependencies, so a producer (the
//! client, a job worker) takes this file in by `#[path]` and the two sides cannot drift apart.
//!
//! Eased settings take a time constant `tau` in seconds (`setTargetAtTime`'s); 0 moves them at once.

/// A sound's samples, waiting in the stage at float `w1`, `w2` frames of `channels` channels (planar), made at
/// `w3` Hz (an f32; 0: the context's rate), become buffer `a` (one already there is freed first). Uploads are
/// copied in the order they arrive (the stats' `S_UPLOADS_DONE` counts those done).
pub const UPLOAD: u32 = 1;
/// Voice `a` plays buffer `w1 & 0xffff` (looped when bit 31 is set) into `bus` by `route`, from frame `w2` (the
/// low 32 bits of the engine's frame count; 0: at once), `w3` frames into the sound. Its settings go back to their
/// defaults: level and gain 1, pan 0, rate 1, no filter, no sends.
pub const PLAY: u32 = 2;
/// Voice `a`'s setting `w1` moves to `w2` (an f32), eased by `w3` (an f32 time constant; 0: at once).
pub const SET: u32 = 3;
/// Voice `a` stops.
pub const STOP: u32 = 4;
/// The mix's setting `w1` (`MASTER`, `BUS_GAIN` + bus, `DISTANCE_GAIN`, `DISTANCE_CUTOFF`) moves to `w2`, eased
/// by `w3`.
pub const MIX: u32 = 5;
/// Room `a` (`room`: a bus with a space and a size) convolves with buffer `w1` (a stereo impulse response), its
/// send at gain `w2` (an f32: the size's `ROOMS` send).
pub const ROOM: u32 = 6;
/// Buffer `a` is freed (its voices stop, rooms using it go quiet); its room in the arena is reused.
pub const FREE: u32 = 7;

/// The buses: interface sounds, residents' voices (the world and music give way to them), the world,
/// and the non-diegetic soundtrack music.
pub const EFFECTS: u32 = 0;
pub const VOICES: u32 = 1;
pub const WORLD: u32 = 2;
pub const MUSIC: u32 = 3;

/// How a voice joins its bus: through the bus's space (wall, pan, rooms, then for the world
/// the camera's distance)…
pub const PLACED: u32 = 0;
/// …only panned, straight into the bus (an ambience's `gain → panner → bus`)…
pub const PANNED: u32 = 1;
/// …or straight in as it is (a blip: a mono sound on both sides).
pub const DIRECT: u32 = 2;

/// A voice's settings (`SET`'s `w1`): the wall's gain (`Placed.input`).
pub const GAIN: u32 = 0;
/// -1 left to 1 right, as a `StereoPannerNode`.
pub const PAN: u32 = 1;
/// Playback rate (1: as made).
pub const RATE: u32 = 2;
/// The low-pass's corner in Hz (at or over half the rate: no filter).
pub const CUTOFF: u32 = 3;
/// The share sent to the bus's room of size 0; sizes 1 and 2 follow.
pub const SEND: u32 = 4;
/// The sound's own level (the director's fades: the gain node between the source and its place).
pub const LEVEL: u32 = 7;

/// The mix's settings (`MIX`'s `w1`): the master volume.
pub const MASTER: u32 = 0;
/// The volume of bus 0; buses 1, 2 and 3 follow.
pub const BUS_GAIN: u32 = 1;
/// The world's space at the camera's distance: its level and its low-pass's corner in Hz.
pub const DISTANCE_GAIN: u32 = 5;
pub const DISTANCE_CUTOFF: u32 = 6;

pub type Record = [u32; 4];

fn head(op: u32, a: u16) -> u32 {
    op | (a as u32) << 16
}

pub fn upload(buf: u16, stage: u32, frames: u32, channels: u32, rate: f32) -> Record {
    [
        head(UPLOAD, buf) | (channels & 0xff) << 8,
        stage,
        frames,
        rate.to_bits(),
    ]
}

pub fn play(
    voice: u16,
    buf: u16,
    bus: u32,
    route: u32,
    looped: bool,
    start: u32,
    offset: u32,
) -> Record {
    [
        head(PLAY, voice) | (bus & 0xf) << 8 | (route & 0xf) << 12,
        buf as u32 | (looped as u32) << 31,
        start,
        offset,
    ]
}

pub fn set(voice: u16, setting: u32, value: f32, tau: f32) -> Record {
    [head(SET, voice), setting, value.to_bits(), tau.to_bits()]
}

pub fn stop(voice: u16) -> Record {
    [head(STOP, voice), 0, 0, 0]
}

pub fn mix(setting: u32, value: f32, tau: f32) -> Record {
    [head(MIX, 0), setting, value.to_bits(), tau.to_bits()]
}

/// Room `size` (0 small, 1 medium, 2 large) of `bus` (`VOICES` or `WORLD`: the buses with a space).
pub fn room(bus: u32, size: u16, buf: u16, send: f32) -> Record {
    [
        head(
            ROOM,
            (bus as u16)
                .wrapping_sub(1)
                .wrapping_mul(3)
                .wrapping_add(size),
        ),
        buf as u32,
        send.to_bits(),
        0,
    ]
}

pub fn free(buf: u16) -> Record {
    [head(FREE, buf), 0, 0, 0]
}
