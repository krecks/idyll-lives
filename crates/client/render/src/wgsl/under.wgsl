// Daylight kept out of a basement in view and out of the rooms without windows on the storey in view (RUST-PLAN.md 3
// "Underground and windowless rooms"; today's shaders/underground.ts; H-03): there the sun, the sky's fill and the
// environment are scaled to `frame.rooms.under.xyz`, so only the lamps light them, day and night. In the basement the
// fill and the environment keep their brightness, not their colour (`grey`): no moonlight's blue down there.
//
// - The basement: inside `frame.rooms.dig` while `under.w`.
// - Windowless rooms: a byte a tile of `dark_area` in the room mask's rows from `DARK_ROW` (its red), read only
//   between the heights of `dark_band`. A tile split by a diagonal wall has its halves' bits; in tile-local
//   u = x - x0, v = z - z0 a 'dp' wall's half 0 is v < u, a 'dn' wall's u + v < 1.
// Not for the ground (no room is on it): its pipelines do not call this.
#include "lib/bind.wgsl"

/// The windowless mask's first row in the room mask (`rooms.rs` `DARK_ROW`: under four storeys of 256 rows).
const DARK_ROW: i32 = 1024;
/// A windowless tile's bits (`rooms.rs` `dark`): dark whole, its half 0 or half 1 dark, split by a 'dn' wall.
const DARK_TILE: u32 = 1u;
const DARK_HALF0: u32 = 2u;
const DARK_HALF1: u32 = 4u;
const DARK_DN: u32 = 8u;

struct Under {
    /// The shares of the sun, the sky's fill and the environment that reach the fragment (1 out of doors).
    share: vec3f,
    /// Underground: the fill and the environment greyed.
    grey: bool,
}

/// What reaches a fragment at `p` (game space) of the daylight.
fn under_at(p: vec3f) -> Under {
    var u = Under(vec3f(1.0), false);
    let r = frame.rooms.dig;
    let lit = frame.rooms.under;
    if (lit.w > 0.5 && p.x > r.x && p.x < r.z && p.z > r.y && p.z < r.w) {
        u = Under(lit.xyz, true);
    }
    let band = frame.rooms.dark_band;
    if (p.y > band.x && p.y < band.y) {
        let area = frame.rooms.dark_area;
        let t = p.xz - area.xy;
        if (t.x >= 0.0 && t.y >= 0.0 && t.x < area.z && t.y < area.w) {
            let c = floor(t);
            let m = textureLoad(room_mask, vec2i(c) + vec2i(0, DARK_ROW), 0).r;
            let f = t - c;
            var dark = (m & DARK_TILE) != 0u;
            if (!dark && m > 1u) {
                let one = select(f.y > f.x, f.x + f.y > 1.0, (m & DARK_DN) != 0u);
                dark = (m & select(DARK_HALF0, DARK_HALF1, one)) != 0u;
            }
            if (dark) {
                u.share = lit.xyz;
            }
        }
    }
    return u;
}
