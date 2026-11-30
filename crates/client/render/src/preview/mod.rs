//! Previews and thumbnails on the game's one device (RUST-PLAN.md 6.9 rows 9 to 11, R-20): the portraits' atlas,
//! the creator's stage, item pictures and turntables, the colour stage, the save picture.
//!
//! Today each studio is a PlayCanvas app with a device of its own. Here a studio is a `Lot` of its own on the
//! session's device and pipelines, drawn inside the game's frame as a budgeted job (pass 0b: at most one heavy extra
//! a frame), each picture through the studio's own post chain into a texture: the interface samples the atlases and
//! the stage textures, nothing is read back but the save picture.
//!
//! Each picture is drawn in a submit of its own (`Frame::flush`): a studio's frame block is written once a camera.

pub mod atlas;
pub mod coverage;
pub mod items;
pub mod portraits;
pub mod stage;
pub mod studio;
pub mod thumbnail;

use crate::budget::{Budget, JobId};
use crate::frame::Frame;
use crate::lot::Camera;
use atlas::Atlas;
use portraits::{PORTRAIT_PX, Portraits};
use studio::Studio;

/// The portraits' atlas: 12 × 12 cells of 160 px (14.7 MB).
/// shortcut: today's in-page cache keeps 400 encoded portraits; the atlas keeps 144 and draws an evicted face again
/// when asked; a second atlas page if a screen ever shows more at once.
pub const PORTRAIT_COLS: u32 = 12;
/// The thread's time a frame's pictures may take at most (ms): the next picture waits for the next frame.
pub const ROOM_MS: f64 = 3.0;

/// The portraits' side of the previews: the queue, the atlas, the budget's job.
pub struct PortraitWork {
    pub queue: Portraits,
    pub atlas: Atlas,
    pub job: JobId,
    /// Portraits drawn, and the thread's time drawing them (ms), since the start.
    pub drawn: u32,
    pub ms: f64,
    /// The most a frame's posing took (ms, the thread), and the most a frame's job took.
    pub worst_pose: f64,
    pub worst: f64,
}

impl PortraitWork {
    pub fn new(gpu: &crate::device::Gpu, budget: &mut Budget) -> PortraitWork {
        PortraitWork {
            queue: Portraits::default(),
            atlas: Atlas::new(gpu, "portraits", PORTRAIT_PX, PORTRAIT_COLS, PORTRAIT_COLS),
            job: budget.add("portraits", 0.0, true),
            drawn: 0,
            ms: 0.0,
            worst_pose: 0.0,
            worst: 0.0,
        }
    }

    /// Before the frame: the job is wanted while portraits wait.
    pub fn plan(&self, budget: &mut Budget) {
        if self.queue.busy() {
            budget.want(&self.job);
        }
    }

    /// In the frame, before the game's draws (each picture is submitted ahead of them): the batch directed and
    /// posed, then as many portraits drawn as the frame has room for (`ROOM_MS`, `portraits::PER_FRAME`), only when
    /// the budgeter gave the job this frame. How many were drawn.
    pub fn frame(&mut self, frame: &mut Frame, studio: &mut Studio) -> usize {
        if !frame.jobs.has(&self.job) {
            return 0;
        }
        let t0 = (frame.gpu.hooks.now)();
        // (A settled batch stands still: not posed again.)
        let settled = self.queue.settled();
        self.queue.direct(studio, frame.now);
        if !settled {
            studio.pose(frame.gpu, frame.now);
        }
        self.worst_pose = self.worst_pose.max((frame.gpu.hooks.now)() - t0);
        let shots = self.queue.prepare(studio, frame.now, portraits::PER_FRAME);
        let mut n = 0;
        for shot in shots {
            if n > 0 && (frame.gpu.hooks.now)() - t0 > ROOM_MS {
                // (Past the frame's room: the rest wait for the next.)
                self.queue.unprepare(shot.index);
                break;
            }
            let key = self
                .queue
                .key_of(shot.index)
                .unwrap_or_default()
                .to_string();
            let cell = self.atlas.take(&key);
            let camera = Camera {
                eye: shot.eye,
                target: shot.target,
                fov: portraits::FOV,
                near: 0.2,
                far: 4.0,
            };
            let px = self.atlas.px;
            studio.draw(frame, &self.atlas.scratch_view, &camera, (px, px));
            studio.cover(frame, &self.atlas.scratch_view);
            self.atlas.copy(&mut frame.encoder, cell);
            frame.flush();
            self.queue.drawn(studio, shot.index, Some(cell));
            n += 1;
        }
        self.drawn += n as u32;
        let ms = (frame.gpu.hooks.now)() - t0;
        self.ms += ms;
        self.worst = self.worst.max(ms);
        n
    }
}

#[cfg(test)]
mod tests;
