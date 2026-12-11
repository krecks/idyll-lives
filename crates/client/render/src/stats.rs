//! The renderer's numbers: what `stats()` reports
//! (`RenderStats`), the counts of the last drawn frame, and the GPU memory the
//! renderer holds by kind. Packages count their own draws, uploads and allocations into these.

/// What a drawn frame did. Reset at each drawn frame; a held refresh draws nothing and keeps the last frame's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Draw commands issued (indirect and direct), every pass and view.
    pub draws: u32,
    /// Passes begun.
    pub passes: u32,
    /// `queue.write_buffer` calls (each a glue call and a staging copy; about 8 a buffer a frame at most).
    pub writes: u32,
    /// Render bundles recorded again.
    pub bundles: u32,
    /// Command buffers submitted.
    pub submits: u32,
    /// Draw commands issued into the sun's map (also in `draws`).
    pub shadow_draws: u32,
    /// Draw commands issued into the lamps' layers, the depth pre-pass and the mirrors' reflections (also in `draws`).
    pub lamp_draws: u32,
    pub pre_draws: u32,
    pub mirror_draws: u32,
    /// The sun map's redraw in this frame: 0 none, 1 only what moves over the kept picture, 2 + the reason
    /// (`policy::sun::Still`) the still casters' picture too.
    pub sun: u8,
}

/// GPU memory held, in bytes, as `RenderStats.vram` reports it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vram {
    /// Textures: the assets', the render targets', and the canvas'.
    pub textures: f64,
    /// Vertex and index buffers.
    pub geometry: f64,
    /// Uniform, storage, indirect, query and readback buffers.
    pub other: f64,
}

impl Vram {
    pub fn total(&self) -> f64 {
        self.textures + self.geometry + self.other
    }
}

/// `frameMs` and `cpuMs` are smoothed: an exponential average, this much of each new frame.
const SMOOTH: f64 = 0.1;

/// The running numbers.
#[derive(Clone, Debug, Default)]
pub struct Stats {
    /// Between drawn frames (ms), smoothed.
    pub frame_ms: f64,
    /// The client thread's time on a drawn frame (game, interface and draw submission), smoothed.
    pub cpu_ms: f64,
    /// The last drawn frame's counts.
    pub last: Counts,
    /// The frame being drawn's counts.
    pub now: Counts,
    /// Frames drawn, every command buffer submitted and every render bundle recorded, since the start.
    pub frames: u64,
    pub submits: u64,
    pub bundles: u64,
    /// Refreshes that drew nothing (held).
    pub held: u64,
    /// Frames drawn for flowing water alone, the view otherwise held.
    pub water: u64,
    /// Time posing the residents a frame, smoothed (ms; set by the residents).
    pub residents_ms: f64,
    pub vram: Vram,
}

impl Stats {
    /// A frame was drawn: `step` ms after the last, taking `cpu` ms of the thread.
    pub fn drawn(&mut self, step: f64, cpu: f64) {
        if self.frames == 0 {
            (self.frame_ms, self.cpu_ms) = (step, cpu);
        } else {
            self.frame_ms += (step - self.frame_ms) * SMOOTH;
            self.cpu_ms += (cpu - self.cpu_ms) * SMOOTH;
        }
        self.frames += 1;
        self.submits += u64::from(self.now.submits);
        self.bundles += u64::from(self.now.bundles);
        self.last = std::mem::take(&mut self.now);
    }

    pub fn fps(&self) -> f64 {
        if self.frame_ms > 0.0 {
            1000.0 / self.frame_ms
        } else {
            0.0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smooths_by_an_exponential_average() {
        let mut s = Stats::default();
        s.now.draws = 7;
        s.drawn(16.0, 2.0);
        assert_eq!(
            (s.frame_ms, s.cpu_ms, s.last.draws, s.now.draws),
            (16.0, 2.0, 7, 0)
        );
        s.drawn(8.0, 1.0);
        assert!((s.frame_ms - 15.2).abs() < 1e-9 && (s.cpu_ms - 1.9).abs() < 1e-9);
        assert_eq!(s.last.draws, 0);
        assert!((s.fps() - 1000.0 / 15.2).abs() < 1e-9);
        assert_eq!(s.frames, 2);
    }
}
