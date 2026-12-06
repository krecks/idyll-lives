//! The menus' preview of a town as the land's settle reads it (`FollowParts`), for the slow tests that settle a
//! generated world (connectedStreets, landFirst): townPreview.ts `previewWorld` (`town_preview`, G-08), its parts.

use client_base::content_index::Content;

use crate::land_follow::FollowParts;
use crate::town_types::{NeighbourhoodDraft, Templates};

/// `previewWorld(content, t, town, null)`'s width, depth, plots and meta.
pub(crate) fn preview_parts(
    content: &Content,
    t: &Templates,
    town: &NeighbourhoodDraft,
) -> FollowParts {
    crate::town_preview::preview_parts(content, t, town)
}
