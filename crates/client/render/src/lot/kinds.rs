//! The pipeline kinds a mesh is drawn as, their rows, and the material row's flags.

/// How a part is drawn: the pipeline it takes (its key in the core's batches; the blended ones draw in this order).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Opaque = 0,
    Cutout = 1,
    /// A contact shadow (`wgsl/overlay.wgsl`): blended before the glass, casts nothing.
    Contact = 2,
    /// The house's own contact shadows (along its walls' feet and corners), with the wall-cut stream.
    HouseContact = 3,
    Glass = 4,
    /// A house mesh with its wall-cut stream (`Part::cuts`): cut by the wall mode in view.
    House = 5,
    /// Lit, drawn a little towards the eye over what it lies on (road paint); casts nothing.
    Decal = 6,
    /// Unlit, added on top (a lamp's shade, a screen); casts nothing.
    Glow = 7,
    /// Unlit, blended by its alpha (Build mode's films); casts nothing.
    Film = 8,
    /// The house's panes in walls that follow the cutaway: glass with the wall-cut stream (a pane goes with its wall).
    HouseGlass = 9,
    /// A plant's bark (`wgsl/wind.wgsl` `trunk`): bends in the wind.
    Trunk = 10,
    /// Leaves on an opaque finish (`foliage`): the wind, its flutter and the leaves' tint.
    Foliage = 11,
    /// Leaves cut out (`leaves`: leaf cards), as `Foliage`.
    Leaves = 12,
    /// The landscape's ground (`ground`: `wgsl/ground.wgsl`, the ground layout's group 3): the main view and the
    /// pre-pass only; casts nothing.
    Ground = 13,
    /// The landscape's water (`water`: `wgsl/water.wgsl`, the outdoor layout's group 3): the main view only,
    /// blended in a phase of its own after the sky and before the other blended things; casts nothing.
    Water = 14,
    /// A pool of lamplight on the ground (`overlay.wgsl` `light_pool`): unlit, added, its falloff from its UVs; casts nothing.
    Pool = 15,
    /// A tree's impostor card (`wgsl/impostor.wgsl`, `plants`): the main view only; casts nothing.
    Impostor = 16,
}

impl Kind {
    /// Drawn after the opaque things, blended.
    pub(crate) fn blended(self) -> bool {
        !matches!(
            self,
            Kind::Opaque
                | Kind::Cutout
                | Kind::House
                | Kind::Decal
                | Kind::Trunk
                | Kind::Foliage
                | Kind::Leaves
                // (The land is opaque: drawn after the glass, which writes its depth, nothing of it showed through a
                // window, and the contact shadows drawn before it were lost under it. `GROUND_PHASE`.)
                | Kind::Ground
                | Kind::Impostor
        )
    }

    /// In the sun map.
    pub fn casts(self) -> bool {
        matches!(
            self,
            Kind::Opaque | Kind::Cutout | Kind::House | Kind::Trunk | Kind::Foliage | Kind::Leaves
        )
    }

    /// A finished part's kind on finish `key`: the plants' finishes (those the wind moves) take theirs.
    pub(super) fn of_finish(self, key: &str) -> Kind {
        match (client_scene::nature::wind_kind(key), self) {
            (Some(w), Kind::Opaque) if w[1] > 0.0 => Kind::Foliage,
            (Some(_), Kind::Opaque) => Kind::Trunk,
            (Some(_), Kind::Cutout) => Kind::Leaves,
            _ => self,
        }
    }
}

pub(super) const KINDS: [Kind; 17] = [
    Kind::Opaque,
    Kind::Cutout,
    Kind::Contact,
    Kind::HouseContact,
    Kind::Glass,
    Kind::House,
    Kind::Decal,
    Kind::Glow,
    Kind::Film,
    Kind::HouseGlass,
    Kind::Trunk,
    Kind::Foliage,
    Kind::Leaves,
    Kind::Ground,
    Kind::Water,
    Kind::Pool,
    Kind::Impostor,
];

// (The residents' pipeline keys start past the lot's kinds.)
const _: () = assert!(KINDS.len() as u32 <= crate::residents::KEY);

/// The rows of `wgsl/surface.wgsl` and `overlay.wgsl` the kinds are drawn with.
pub(super) const ROWS: [&str; 17] = [
    "object",
    "object_cutout",
    "contact_shadow",
    "house_contact",
    "glass",
    "house",
    "decal",
    "glow",
    "film",
    "house_glass",
    "trunk",
    "foliage",
    "leaves",
    "ground",
    "water",
    "light_pool",
    "impostor",
];

/// The material row's flags (`MAT_*` in `wgsl/surface.wgsl`).
pub mod mat {
    /// An untextured opaque finish: a metal's reflection never goes down.
    pub const PLAIN: u32 = 1;
    /// Roughness and metalness from the vertex colour's alpha (`encodeFinish`: a street's plain finishes in one draw).
    pub const FINISH_IN_ALPHA: u32 = 2;
    /// Wallpaper's stripes and limed wood over the surface's maps (`SurfacePattern`).
    pub const STRIPES: u32 = 4;
    pub const WHITEWASH: u32 = 8;
    /// UVs are the mesh's local x and z in metres (`projection: 'xz'`, flat meshes made with 0..1 UVs).
    pub const PLANAR_UV: u32 = 16;
    /// Plain PBR whatever the look and the diag view (the dev pages' lawn).
    pub const CLASSIC: u32 = 32;
    /// Its emissive is set in play (`Lot::set_emissive`: the street's lit window glass): a slot of its own, never
    /// shared with an equal surface without it. The shaders do not read the bit.
    pub const EMISSIVE: u32 = 64;
    /// A tree's card (`plants::Plants::reserve_cards`): a slot of its own, its `layers.x` the first of its pictures'
    /// layers in the cards' array, its `uv` the card's size and heights. The shaders do not read the bit.
    pub const CARD: u32 = 128;
}
