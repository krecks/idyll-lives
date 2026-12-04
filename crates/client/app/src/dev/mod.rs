//! The dev pages (D-03; RUST-PLAN.md 8.3): the pages the TypeScript client has as `/gallery.html`, `/characters.html`
//! and the rest, here the client's own page with `?dev=<page>` (a build with the `dev` feature). Each page is a `Spec`
//! (its flags' layout, pure and tested natively) and what runs it; `lot_view` draws them as it draws its gallery (the
//! dev pages' stage light, the orbit camera) and ticks the page's residents.

pub mod audio_spike;
pub mod characters;
pub mod clips;
pub mod labels;
pub mod poses;
pub mod previews;
pub mod query;

use query::Query;

/// A dev page asked for by the address.
#[derive(Clone)]
pub enum Page {
    /// `?dev=characters`: the residents' sheets.
    Characters(Box<characters::Spec>),
    /// `?dev=clips`: models with their parts posed by their clips.
    Clips(Box<clips::Spec>),
    /// `?dev=previews`: portraits and catalog pictures (drawn by `lot_view/previews.rs`).
    Previews(Box<previews::Spec>),
    /// `?dev=poses`: residents at real furniture doing what they do there.
    Poses(Box<poses::Spec>),
}

impl Page {
    /// The page `?dev=` names (None: not a dev page; Err: its flags do not fit).
    pub fn of(url: &str) -> Option<Result<Page, String>> {
        let q = Query::of(url);
        match q.get("dev")? {
            "characters" => Some(characters::Spec::of(&q).map(|s| Page::Characters(Box::new(s)))),
            "clips" => Some(clips::Spec::of(&q).map(|s| Page::Clips(Box::new(s)))),
            "previews" => Some(previews::Spec::of(&q).map(|s| Page::Previews(Box::new(s)))),
            "poses" => Some(poses::Spec::of(url, &q).map(|s| Page::Poses(Box::new(s)))),
            other => Some(Err(format!(
                "no dev page {other} (characters, clips, poses, previews)"
            ))),
        }
    }
}

/// The lawn of the residents' pages (`#8E9A7A`).
pub const LAWN: &str = "#8E9A7A";

/// What runs on a dev page's scene, each frame.
pub enum Running {
    Characters(Box<characters::Sheet>),
    /// The gallery's residents for scale (`?scale`), under the gallery's own light.
    Gallery(Box<characters::Sheet>),
    Poses(Box<poses::Bench>),
    /// The clips page's models, their clips running (or held) and its buttons.
    Clips(Box<clips::Bench>),
    /// A page placed once under its stage light (nothing moves).
    Still(client_scene::environment::Lighting),
}

impl Running {
    /// The page's own light on its lot.
    pub fn stage(&self, lot: &mut client_render::lot::Lot) {
        match self {
            Running::Characters(_) => lot.stage = Some(characters::Spec::lighting()),
            Running::Gallery(_) => {}
            Running::Poses(_) => lot.stage = Some(poses::Spec::lighting()),
            Running::Clips(_) => lot.stage = Some(clips::Spec::lighting()),
            Running::Still(light) => lot.stage = Some(light.clone()),
        }
    }

    /// A frame (`dt` ms): what moved is brought to `lot`. Whether anything drawn changed.
    pub fn tick(
        &mut self,
        lot: &mut client_render::lot::Lot,
        gpu: &client_render::device::Gpu,
        camera: &client_render::lot::Camera,
        height: u32,
        dt: f64,
    ) -> bool {
        match self {
            Running::Characters(sheet) | Running::Gallery(sheet) => {
                sheet.tick(lot, gpu, camera, height, dt)
            }
            Running::Poses(bench) => bench.tick(lot, gpu, camera, height, dt),
            Running::Clips(bench) => bench.tick(lot, client_web::worker::now()),
            Running::Still(_) => false,
        }
    }

    /// A button of the page's words pressed (its index in `Words::buttons`).
    pub fn press(&mut self, n: usize) {
        if let Running::Clips(bench) = self {
            bench.press(n);
        }
    }

    /// The page's words, when they change as it runs (the clips page's).
    pub fn words(&self) -> Option<&labels::Words> {
        match self {
            Running::Clips(bench) => Some(&bench.words),
            _ => None,
        }
    }
}
