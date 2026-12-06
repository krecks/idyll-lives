//! The save's picture in the game (`captureThumbnail` in `session.ts`'s `store`): R-20's `Thumbnails` on the game's
//! device, asked for by the screens as a save is written and answered as a JPEG data URL (quality 0.8, as today's),
//! or as null when it was given up (no frame drew it in `thumbnail::WAIT_MS`, the page went hidden): the save then
//! keeps the picture it had.

use client_render::frame::{Frame, Renderer};
use client_render::lot::{Camera, Light, Lot};
use client_render::preview::portraits::Ticket;
use client_render::preview::thumbnail::Thumbnails;
use js_sys::{Function, Promise};
use wasm_bindgen::JsValue;

/// The picture's size (`THUMBNAIL`, px).
const SIZE: (u32, u32) = (320, 200);

#[derive(Default)]
pub struct SavePicture {
    thumbs: Option<Thumbnails>,
    /// The pictures asked for: each ticket and its promise's `resolve`.
    waiting: Vec<(Ticket, Function)>,
}

impl SavePicture {
    /// A picture of the game's next view (without the interface): a promise of its data URL, or of null.
    pub fn request(&mut self, renderer: &mut Renderer, now: f64) -> Promise {
        self.request_sized(renderer, SIZE, now)
    }

    /// `request`, `size` pixels (the main menu's picture: as the screen is).
    pub fn request_sized(
        &mut self,
        renderer: &mut Renderer,
        size: (u32, u32),
        now: f64,
    ) -> Promise {
        let mut resolve = None;
        let promise = Promise::new(&mut |ok, _| resolve = Some(ok));
        if self.thumbs.is_none() {
            self.thumbs = Some(Thumbnails::new(&mut renderer.budget));
        }
        if let (Some(t), Some(resolve)) = (&mut self.thumbs, resolve) {
            let ticket = t.request(&mut renderer.budget, size.0, size.1, now);
            self.waiting.push((ticket, resolve));
            // (Behind the pause menu nothing else asks for a frame.)
            renderer.want_frames(1);
        }
        promise
    }

    /// Before the frame: the pictures read back are encoded and answered, those given up answered with null.
    pub fn tick(&mut self, renderer: &mut Renderer, now: f64) {
        let Some(t) = &mut self.thumbs else { return };
        t.plan(&mut renderer.budget, now);
        for (ticket, shot) in t.answers(&renderer.gpu) {
            let Some(at) = self.waiting.iter().position(|w| w.0 == ticket) else {
                continue;
            };
            let (_, resolve) = self.waiting.swap_remove(at);
            match shot {
                Some(shot) => wasm_bindgen_futures::spawn_local(async move {
                    let url =
                        client_web::image::jpeg_data_url(&shot.rgba, shot.width, shot.height, 0.8)
                            .await
                            .ok();
                    let _ =
                        resolve.call1(&JsValue::NULL, &url.map_or(JsValue::NULL, JsValue::from));
                }),
                None => {
                    let _ = resolve.call1(&JsValue::NULL, &JsValue::NULL);
                }
            }
        }
        // (The read-back's callback comes between frames: one more frame to take it.)
        if t.busy() {
            renderer.want_frames(1);
        }
    }

    /// The page went hidden: no frame will draw what waits, and a save must not wait for one.
    pub fn give_up(&mut self) {
        for (_, resolve) in self.waiting.drain(..) {
            let _ = resolve.call1(&JsValue::NULL, &JsValue::NULL);
        }
    }

    /// In the frame, before the game's view.
    pub fn draw(&mut self, frame: &mut Frame, lot: &mut Lot, camera: &Camera, light: &Light) {
        if let Some(t) = &mut self.thumbs {
            t.frame(frame, lot, camera, light);
        }
    }
}
