//! The packs' bar profile, now the kernel's (`forms::rect`), whichever way the scripts wrote it.

use artkit::forms::rect;

#[test]
fn a_bars_profile_is_the_scripts_either_way_they_wrote_it() {
    // pack_natureLover wrote (u * w, v * h) over the corners of a unit square, pack_outgoing and pack_romantic
    // (-w / 2, -h / 2) and so on: the same numbers to the bit
    const SQUARE: [(f64, f64); 4] = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)];
    for (w, h) in [
        (0.02, 0.02),
        (0.035, 0.012),
        (0.1, 0.3),
        (1e-3, 7e-3),
        (0.0, 0.05),
    ] {
        let scaled: Vec<(u64, u64)> = SQUARE
            .iter()
            .map(|&(u, v)| ((u * w).to_bits(), (v * h).to_bits()))
            .collect();
        let got: Vec<(u64, u64)> = rect(w, h)
            .iter()
            .map(|p| (p.0.to_bits(), p.1.to_bits()))
            .collect();
        assert_eq!(got, scaled, "{w} by {h}");
    }
    assert_eq!(rect(0.04, 0.02)[0], (-0.02, -0.01));
}
