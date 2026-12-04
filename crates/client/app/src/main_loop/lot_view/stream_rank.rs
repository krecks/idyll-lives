//! The files still to stream (the menu's background stream of every game's files, `streamGameData`) ranked by where
//! the camera is, as the TS's session does on every watch (`renderer.onWatch` → `streamRanks` → `reprioritize`): the
//! focus lot's models first, then those in the chunks streamed in round the camera, then the rest, nearest first.

use super::{Assets, residents};
use client_base::assets_build::BuildQuery;
use client_base::assets_registry::{AssetRegistry, Optimized};
use client_base::content_index::Content;
use client_base::url::Url;
use client_game::bridge::World;
use client_logic::stream_plan::{Files, Rect, stream_ranks};
use std::cell::OnceCell;
use std::collections::HashMap;
use std::rc::Rc;

/// The model registry the ranks read (made once from the lot view's manifests).
#[derive(Default)]
pub(super) struct StreamRank {
    registry: Option<Rc<AssetRegistry>>,
    /// Ranked once at least (the TS's `onWatch` reports at once when the session listens).
    pub(super) ranked: bool,
}

impl StreamRank {
    /// Ranks the stream's waiting files by the lot in view (`view`: x, z, w, d) and the chunks streamed in round the
    /// camera (`watch`: x0, z0, x1, z1), keyed as the stream keys them: the files the lot downloads (a model's
    /// compressed copy, `Assets::copies`).
    pub(super) fn rank(
        &mut self,
        world: &Rc<World>,
        (assets, content): (&Rc<Assets>, &Rc<Content>),
        view: Option<[f64; 4]>,
        [x0, z0, x1, z1]: [f64; 4],
    ) {
        self.ranked = true;
        if self.registry.is_none() {
            self.registry = residents::registry_and_view(assets).map(|(r, _)| r);
        }
        let Some(registry) = self.registry.clone() else {
            return;
        };
        let view = view.map(|[x, z, w, d]| Rect { x, z, w, d });
        let watch = Rect {
            x: x0,
            z: z0,
            w: x1 - x0,
            d: z1 - z0,
        };
        let (world, assets, content) = (world.clone(), assets.clone(), content.clone());
        // (Worked out when the stream first picks a file by them, not in the frame: with nothing waiting, never.)
        let by_file: OnceCell<HashMap<String, f64>> = OnceCell::new();
        let ranks = move || -> HashMap<String, f64> {
            let mut by_file = HashMap::new();
            let (Some(page), none) = (Url::parse("http://localhost/", None), Optimized::default())
            else {
                return by_file;
            };
            // (No build id: the manifests' addresses as they are, as `Assets::copies` keys them.)
            let build = BuildQuery::new(None, page);
            let files = Files {
                build: &build,
                optimized: &none,
            };
            let ranks = stream_ranks(
                files,
                &content,
                &registry,
                world.objects.iter().map(|o| &**o),
                view.as_ref(),
                Some(&watch),
            );
            by_file.reserve(ranks.len());
            for (url, rank) in ranks {
                let file = assets.copies.get(&url).cloned().unwrap_or(url);
                let r = by_file.entry(file).or_insert(rank);
                *r = r.min(rank);
            }
            by_file
        };
        super::stream()
            .scheduler
            .reprioritize(Some(Rc::new(move |u: &str| {
                by_file
                    .get_or_init(&ranks)
                    .get(u)
                    .copied()
                    .unwrap_or(f64::INFINITY)
            })));
    }
}
