//! The save's picture and the debug report's screenshot (`pc/thumbnail.ts`, RUST-PLAN.md 2.1 passes 8 and 15): the
//! game camera's view drawn at the picture's own size (not the canvas' sampled down) through the lot's own chain,
//! in the game's frame before the game's view, and read back (`copy_texture_to_buffer`, `map_async`). The app
//! encodes it (JPEG at 0.8 through `OffscreenCanvas.convertToBlob`, in the worker).
//!
//! The lot's scene targets are sized for the picture and then for the game's next view again: two allocations a
//! picture (a save every few minutes), as today's target and chain were resized for another size.

use super::portraits::Ticket;
use crate::budget::{Budget, JobId};
use crate::device::Gpu;
use crate::frame::Frame;
use crate::lot::{Camera, Light, Lot};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

/// A picture not drawn by then (frames stopped) is given up (ms).
pub const WAIT_MS: f64 = 3000.0;

struct Asked {
    ticket: Ticket,
    size: (u32, u32),
    at: f64,
}

/// A picture being read back.
struct Reading {
    ticket: Ticket,
    size: (u32, u32),
    row: u32,
    buffer: wgpu::Buffer,
    /// 0 while mapping, 1 mapped, 2 failed.
    mapped: Arc<AtomicU8>,
}

/// A picture read back: RGBA, rows top-down, opaque.
pub struct Shot {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub struct Thumbnails {
    asked: Vec<Asked>,
    reading: Vec<Reading>,
    target: Option<(wgpu::Texture, wgpu::TextureView)>,
    tickets: u64,
    pub job: JobId,
    /// Answers: a picture, or None (given up).
    answers: Vec<(Ticket, Option<Shot>)>,
    /// The thread's time of the last picture's frame (ms).
    pub last_ms: f64,
}

impl Thumbnails {
    pub fn new(budget: &mut Budget) -> Thumbnails {
        Thumbnails {
            asked: Vec::new(),
            reading: Vec::new(),
            target: None,
            tickets: 0,
            job: budget.add("thumbnail", 0.0, true),
            answers: Vec::new(),
            last_ms: 0.0,
        }
    }

    /// A picture `width` × `height` of the game's next drawn view (`captureThumbnail`). Urgent: the next frame
    /// without another heavy job (the owner asks for frames even behind a full-screen menu: `busy`).
    pub fn request(&mut self, budget: &mut Budget, width: u32, height: u32, now: f64) -> Ticket {
        self.tickets += 1;
        let ticket = Ticket(self.tickets);
        self.asked.push(Asked {
            ticket,
            size: (width.max(1), height.max(1)),
            at: now,
        });
        budget.urgent(&self.job);
        ticket
    }

    /// Before the frame: wanted while pictures wait; those waiting past `WAIT_MS` are given up.
    pub fn plan(&mut self, budget: &mut Budget, now: f64) {
        let answers = &mut self.answers;
        self.asked.retain(|a| {
            let late = now - a.at > WAIT_MS;
            if late {
                answers.push((a.ticket, None));
            }
            !late
        });
        if !self.asked.is_empty() {
            budget.urgent(&self.job);
        }
    }

    /// Something waits to be drawn or read back (frames keep coming).
    pub fn busy(&self) -> bool {
        !self.asked.is_empty() || !self.reading.is_empty()
    }

    /// In the frame, before the game's view: the first picture asked for drawn from `camera` as `light` says, its
    /// read recorded and submitted. Only when the budgeter gave the job this frame.
    pub fn frame(
        &mut self,
        frame: &mut Frame,
        lot: &mut Lot,
        camera: &Camera,
        light: &Light,
    ) -> bool {
        if !frame.jobs.has(&self.job) || self.asked.is_empty() {
            return false;
        }
        let t0 = (frame.gpu.hooks.now)();
        let a = self.asked.remove(0);
        let gpu = frame.gpu;
        let (w, h) = a.size;
        let fits = self
            .target
            .as_ref()
            .is_some_and(|(t, _)| (t.width(), t.height()) == (w, h));
        if !fits {
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("thumbnail"),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: gpu.format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            self.target = Some((texture, view));
        }
        let (texture, view) = self.target.as_ref().expect("made");
        lot.draw_into(frame, view, camera, light, (w, h), |_| 0);
        let row = (w * 4).div_ceil(256) * 256;
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("thumbnail read"),
            size: u64::from(row * h),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        frame.encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        // (Its own submit: the game's view writes the lot's frame block again after it.)
        frame.flush();
        let mapped = Arc::new(AtomicU8::new(0));
        let done = mapped.clone();
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            done.store(if r.is_ok() { 1 } else { 2 }, Ordering::Release);
        });
        self.reading.push(Reading {
            ticket: a.ticket,
            size: a.size,
            row,
            buffer,
            mapped,
        });
        self.last_ms = (gpu.hooks.now)() - t0;
        true
    }

    /// The pictures read back since the last call (and those given up, None).
    pub fn answers(&mut self, gpu: &Gpu) -> Vec<(Ticket, Option<Shot>)> {
        let bgra = matches!(
            gpu.format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        );
        let mut i = 0;
        while i < self.reading.len() {
            let state = self.reading[i].mapped.load(Ordering::Acquire);
            if state == 0 {
                i += 1;
                continue;
            }
            let ok = state == 1;
            let r = self.reading.remove(i);
            let shot = ok.then(|| {
                let (w, h) = r.size;
                let data = r
                    .buffer
                    .slice(..)
                    .get_mapped_range()
                    .expect("mapped")
                    .to_vec();
                let mut rgba = Vec::with_capacity((w * h * 4) as usize);
                for y in 0..h {
                    let from = (y * r.row) as usize;
                    rgba.extend_from_slice(&data[from..from + (w * 4) as usize]);
                }
                for p in rgba.as_chunks_mut::<4>().0 {
                    if bgra {
                        p.swap(0, 2);
                    }
                    p[3] = 255;
                }
                Shot {
                    width: w,
                    height: h,
                    rgba,
                }
            });
            self.answers.push((r.ticket, shot));
        }
        std::mem::take(&mut self.answers)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::Diag;
    use crate::lot::{Scene, Surface};
    use crate::pipelines::{How, Key, Layouts, Set};
    use client_base::render_types::{Shading, WallMode};

    /// The save's picture: a lawn and a ball seen from the game's camera at 320 × 180, read back the right way up
    /// (the ball's middle at the picture's), opaque; the game's next frame at its own size draws as before.
    #[test]
    fn the_picture_is_the_game_view_at_its_own_size() {
        let Some(mut renderer) = crate::preview::tests::renderer(640, 360) else {
            return;
        };
        let layouts = Layouts::new(&renderer.gpu.device);
        let key = Key::new(&renderer.gpu, &renderer.quality.settings);
        let (set, fill) = Set::start(&renderer.gpu, &layouts, key, How::default());
        pollster::block_on(fill);
        let mut scene = Scene::default();
        let plain = scene.surface(Surface::plain(0.8, 0.0));
        let lawn = scene.ground([0.0; 3], [20.0; 2], plain, [90, 140, 60, 255]);
        let (v, i) = crate::gpu::measure::tests::ball(16, 1.0, [220, 40, 40, 255]);
        let red = scene.mesh(crate::lot::Kind::Opaque, v, i).expect("a ball");
        let mut m = [0.0; 16];
        (m[0], m[5], m[10], m[15]) = (1.0, 1.0, 1.0, 1.0);
        scene.place(lawn, &m, crate::gpu::instances::flags::SHOWN);
        m[13] = 1.0;
        scene.place(red, &m, crate::gpu::instances::flags::SHOWN);
        let sun = crate::lot::test_sun(&mut renderer, [0.0; 3], 12.0);
        let mut lot = Lot::new(
            &renderer.gpu,
            &layouts,
            &set,
            &scene,
            &[],
            [0.0; 3],
            12.0,
            sun,
        )
        .expect("made");
        let camera = Camera {
            eye: [0.0, 2.0, -5.0],
            target: [0.0, 1.0, 0.0],
            fov: 0.7,
            near: 0.3,
            far: 400.0,
        };
        let light = Light {
            minute: 600.0,
            shading: Shading::Soft,
            diag: Diag::default(),
            fog: None,
            walls: WallMode::Cutaway,
            page: false,
        };
        let mut thumbs = Thumbnails::new(&mut renderer.budget);
        let t = thumbs.request(&mut renderer.budget, 320, 180, 0.0);
        let mut shot = None;
        for f in 0..20 {
            thumbs.plan(&mut renderer.budget, f as f64 * 16.0);
            lot.plan(&mut renderer.budget, &light);
            renderer.gate.scene_changed();
            renderer.frame(f as f64 * 16.0, 0.0, |frame| {
                thumbs.frame(frame, &mut lot, &camera, &light);
                lot.draw(frame, &camera, &light, (640, 360));
            });
            let _ = renderer
                .gpu
                .device
                .poll(wgpu::PollType::wait_indefinitely());
            if let Some((ticket, s)) = thumbs.answers(&renderer.gpu).pop() {
                assert_eq!(ticket, t);
                shot = s;
                break;
            }
        }
        let shot = shot.expect("read back");
        crate::preview::tests::save("thumbnail", shot.width, shot.height, &shot.rgba);
        assert_eq!((shot.width, shot.height), (320, 180));
        assert!(shot.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
        let at = |x: u32, y: u32| &shot.rgba[((y * 320 + x) * 4) as usize..][..3];
        let red = |p: &[u8]| p[0] > 120 && p[1] < 90 && p[2] < 90;
        // (The ball's middle is the camera's target: the picture's middle, the ball not upside down.)
        assert!(red(at(160, 90)), "{:?}", at(160, 90));
        assert!(
            !red(at(160, 175)),
            "the lawn at the bottom: {:?}",
            at(160, 175)
        );
        assert!(!thumbs.busy());
    }
}
