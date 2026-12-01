//! The pose row layout: a port of web/src/render/shared/characters/layout.ts (W0-083).

/// Texels a bone: its skinning matrix's rows 0, 1 and 2 (an affine matrix: the fourth is 0 0 0 1), so the
/// shader reads three a bone, not four.
pub const BONE_TEXELS: usize = 3;
/// Floats a bone in a row (`BONE_TEXELS` RGBA texels).
pub const BONE_FLOATS: usize = BONE_TEXELS * 4;

/// Appearance texels per resident, after its bone matrices: the outfit's nine, then the lag texels.
pub const APPEARANCE_TEXELS: usize = 11;

/// The lag texels, written every frame a resident is posed (the `SWAY_TEXEL` object of the TS).
pub struct SwayTexel {
    pub hair: usize,
    pub hem: usize,
}
/// The lag texels' places in the appearance texels.
pub const SWAY_TEXEL: SwayTexel = SwayTexel { hair: 9, hem: 10 };

/// The shirts of texel 4 r (`n`): what shows in an open jacket's V, white, charcoal or grey; `apron`, a white
/// shirt over the whole top.
pub struct Shirt {
    pub white: u32,
    pub charcoal: u32,
    pub grey: u32,
    pub apron: u32,
}
/// The shirt numbers.
pub const SHIRT: Shirt = Shirt {
    white: 1,
    charcoal: 2,
    grey: 3,
    apron: 4,
};

/// Face morph weights per Sim: (channel, weight) pairs, two per texel; the expression's, written every frame.
pub const EXPRESSION_TEXELS: usize = 12;
/// Expression pairs.
pub const MORPH_PAIRS: usize = EXPRESSION_TEXELS * 2;
/// The resident's own face after them (the identity channels, one pair each): written once.
pub const IDENTITY_TEXELS: usize = 8;
/// Identity pairs.
pub const IDENTITY_PAIRS: usize = IDENTITY_TEXELS * 2;
/// Every pair texel the shader reads.
pub const MORPH_TEXELS: usize = EXPRESSION_TEXELS + IDENTITY_TEXELS;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_is_130_texels() {
        assert_eq!(33 * BONE_TEXELS + APPEARANCE_TEXELS + MORPH_TEXELS, 130);
        assert_eq!(BONE_FLOATS, 12);
        assert_eq!((MORPH_PAIRS, IDENTITY_PAIRS), (24, 16));
        assert_eq!((SWAY_TEXEL.hair, SWAY_TEXEL.hem), (9, 10));
        assert_eq!(
            (SHIRT.white, SHIRT.charcoal, SHIRT.grey, SHIRT.apron),
            (1, 2, 3, 4)
        );
    }

    // not ported: faces.test.ts cases need the face mixer / identity modules (they only import
    // IDENTITY_PAIRS and MORPH_PAIRS from this one).
}
