//! Credits (`Credits.svelte`): what the game is made with and under which licences.

use crate::kit::theme::*;
use crate::kit::{Build, El};
use crate::text::Style;

/// The credits as today's, for the Rust client: the renderer and the interface are its own now.
const ROWS: [(&str, &str); 8] = [
    (
        "Browsers",
        "Desktop Chrome, Edge, Brave and Firefox: the game needs WebGPU, with no fallback; Safari and iOS are not supported",
    ),
    (
        "Simulation",
        "Rust compiled to WebAssembly, running in a Web Worker",
    ),
    (
        "Rendering",
        "Its own renderer in Rust on WebGPU (wgpu, MIT or Apache-2.0); the camera controls, image processing and some of the maths and shading are ported from PlayCanvas (MIT) and Babylon.js (Apache-2.0), which drew the game before",
    ),
    (
        "Interface",
        "Its own, in Rust: layout by taffy (MIT), text by cosmic-text and swash (MIT or Apache-2.0)",
    ),
    (
        "Typeface",
        "Inter by Rasmus Andersson (SIL Open Font License)",
    ),
    (
        "Art",
        "Textures from Poly Haven and ambientCG (CC0); models, residents and their animations, and icons made in code for this project; all art is replaceable through the asset manifest",
    ),
    (
        "Voices and language model",
        "Residents speak with Supertonic 3 by Supertone (BigScience OpenRAIL-M), their mouths follow the Misaki dictionary by hexgrad (Apache-2.0), and the optional language model for their lines is LFM2.5-350M by Liquid AI (LFM Open License v1.0). The voice model's licence binds everyone who plays: it and what it says may not be used to break the law, harm minors, spread harmful falsehoods or personal data, pass machine speech off as human, defame, harass, impersonate or discriminate against people, among the other uses its licence (voice/supertonic-3/LICENSE.txt) forbids.",
    ),
    (
        "Licence",
        "Free software under the GNU General Public License v3.0 (or later): you may use, study, share and modify it; if you distribute it or a modified version, you must make the source available under the same licence. Third-party parts keep their own licences (THIRD-PARTY-LICENSES.txt, assets/CREDITS.md; the art is CC0).",
    ),
];

pub(super) fn credits(b: &mut Build) {
    b.with(
        El::column().key("credits").gap(12.0).class("credits"),
        |b| {
            b.paragraph(
                "Idyll Lives is a life simulation built for the browser, with performance first.",
                Style {
                    line: 1.5,
                    ..Style::new(15.0, 550)
                },
                TEXT,
            );
            for (term, what) in ROWS {
                b.with(El::column().key(term).gap(2.0), |b| {
                    b.add(El::text(term, EYEBROW, TEXT_MUTED));
                    b.add(El::text(what, BODY, TEXT).wrapped());
                });
            }
            b.add(El::text(
                &format!("Version {}", super::APP_VERSION),
                SMALL,
                TEXT_MUTED,
            ));
        },
    );
}
