//! The sounds, asked for and made (`crates/sound` linked directly, run in a job worker, cached per (kind, rate)). A
//! `Want` names a sound; `Want::make` calls `sound`, the same function in the job worker as in a native test. A
//! `Maker` takes the asks and hands the finished sounds back (the job worker's; `Inline` makes at once).

use client_media::audio_kinds::{MONO, Voice};
use std::mem;

/// One sound by name: its key encodes what `make` needs (f64s in their exact text), so it crosses to a worker as
/// plain bytes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Want(String);

impl Want {
    /// A loop or sound by kind: the water's, the things', the outdoors', the music, and those of one channel.
    pub fn sound(kind: &str) -> Want {
        Want(format!("s|{kind}"))
    }

    /// One 8-bar section (`0..sections`) of a ~3-minute non-diegetic soundtrack piece, streamed gaplessly so
    /// each buffer stays well within the audio worklet's fixed staging and arena limits.
    pub fn music_part(kind: &str, section: usize) -> Want {
        Want(format!("m|{kind}|{section}"))
    }

    /// An interface blip.
    pub fn blip(name: &str) -> Want {
        Want(format!("b|{name}"))
    }

    /// One footstep (`steps::make`).
    pub fn step(surface: &str, wear: &str, version: u32) -> Want {
        Want(format!("p|{surface}|{wear}|{version}"))
    }

    /// One version of a bird's song.
    pub fn song(bird: &Voice, version: u32) -> Want {
        let Voice {
            species,
            seed,
            pitch,
            pace,
            near,
        } = bird;
        Want(format!(
            "g|{species}|{seed:?}|{pitch:?}|{pace:?}|{near:?}|{version}"
        ))
    }

    /// A room's impulse response (`small`, `medium`, `large`).
    pub fn room(size: &str) -> Want {
        Want(format!("r|{size}"))
    }

    /// From a key (as `key` wrote it: what crosses to a worker).
    pub fn from_key(key: &str) -> Want {
        Want(key.to_string())
    }

    pub fn key(&self) -> &str {
        &self.0
    }

    pub fn is_room(&self) -> bool {
        self.0.starts_with("r|")
    }

    /// The sound's channels at `rate`; None: nothing is made by this name.
    pub fn make(&self, rate: f64) -> Option<Vec<Vec<f32>>> {
        let mut p = self.0.split('|');
        match p.next()? {
            "s" => {
                let kind = p.next()?;
                if MONO.contains(&kind) {
                    return sound::mono::make(kind, rate).map(|m| vec![m]);
                }
                match sound::make(kind, rate)? {
                    sound::Made::Mono(m) => Some(vec![m]),
                    sound::Made::Stereo(s) => Some(vec![s.left, s.right]),
                }
            }
            "m" => {
                let kind = p.next()?;
                let section = p.next()?.parse().ok()?;
                sound::music::make_section(kind, section, rate).map(|s| vec![s.left, s.right])
            }
            "b" => sound::blips::make(p.next()?, rate).map(|m| vec![m]),
            "p" => {
                let (surface, wear) = (p.next()?, p.next()?);
                sound::steps::make(surface, wear, p.next()?.parse().ok()?, rate).map(|m| vec![m])
            }
            "g" => {
                let species = p.next()?.to_string();
                let mut num = || p.next()?.parse::<f64>().ok();
                let voice = sound::birdsong::Voice {
                    species,
                    seed: num()?,
                    pitch: num()?,
                    pace: num()?,
                    near: num()?,
                };
                let version = p.next()?.parse().ok()?;
                sound::birdsong::song(&voice, version, rate).map(|m| vec![m])
            }
            "r" => sound::rooms::response(p.next()?, rate).map(|s| vec![s.left, s.right]),
            _ => None,
        }
    }

    /// The sound made as a job's answer: channels (u8), frames (u32), the samples planar, little-endian.
    pub fn made_bytes(&self, rate: f64) -> Option<Vec<u8>> {
        let channels = self.make(rate)?;
        let mut out = vec![channels.len() as u8];
        out.extend((channels[0].len() as u32).to_le_bytes());
        for c in &channels {
            out.extend(c.iter().flat_map(|v| v.to_le_bytes()));
        }
        Some(out)
    }
}

/// A job's answer (`made_bytes`) as channels.
pub fn from_bytes(bytes: &[u8]) -> Option<Vec<Vec<f32>>> {
    let channels = *bytes.first()? as usize;
    let frames = u32::from_le_bytes(bytes.get(1..5)?.try_into().ok()?) as usize;
    let body = bytes.get(5..)?;
    if channels == 0 || body.len() != channels * frames * 4 {
        return None;
    }
    Some(
        body.chunks_exact(frames * 4)
            .map(|c| {
                c.as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| f32::from_le_bytes(*b))
                    .collect()
            })
            .collect(),
    )
}

/// What makes the sounds: asked in the order wanted, answers collected by `done` (None: it cannot be made).
pub trait Maker {
    fn ask(&mut self, want: &Want, rate: f32);
    fn done(&mut self) -> Vec<(Want, Option<Vec<Vec<f32>>>)>;
}

/// Makes each sound on the spot (native tests, and the tools).
#[derive(Default)]
pub struct Inline {
    done: Vec<(Want, Option<Vec<Vec<f32>>>)>,
}

impl Maker for Inline {
    fn ask(&mut self, want: &Want, rate: f32) {
        let made = want.make(f64::from(rate));
        self.done.push((want.clone(), made));
    }

    fn done(&mut self) -> Vec<(Want, Option<Vec<Vec<f32>>>)> {
        mem::take(&mut self.done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sound_crosses_as_bytes_and_comes_back_the_same() {
        for want in [
            Want::sound("tap"),
            Want::sound("knock"),
            Want::music_part("musicMenu1", 0),
            Want::blip("pick"),
            Want::step("wood", "shoe", 2),
            Want::room("small"),
            Want::song(
                &Voice {
                    species: "tit".into(),
                    seed: 1003.0,
                    pitch: 3912.123456789,
                    pace: 0.9731,
                    near: 0.9,
                },
                1,
            ),
        ] {
            let direct = Want::from_key(want.key()).make(48000.0).expect("made");
            let bytes = want.made_bytes(48000.0).expect("bytes");
            assert_eq!(from_bytes(&bytes).expect("read"), direct, "{want:?}");
        }
        assert!(Want::sound("nothing").make(48000.0).is_none());
        assert!(from_bytes(&[2, 1, 0, 0, 0, 1]).is_none());
    }
}
