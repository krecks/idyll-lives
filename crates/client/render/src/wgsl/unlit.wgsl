// Build and Buy mode's overlays (RUST-PLAN.md 6.9 rows 1 to 8, R-11; today's pc/{buildPreviews,handles,placementGhost,
// selectionMarker,buildFx,landCursor}.ts): unlit, drawn by the interaction's own buffers (`interact/overlay.rs`)
// into the main pass after the lot's blended things, in this order:
//
// - `marker`: the selection star and its outline (an inverted hull wound the other way round), opaque, depth written.
// - `veil`: what lies in the world: Build mode's films, the room overlay, the tile grid, the hover tile, the land
//   cursor, the build effects' rings, sparkles and dust, the marker's glow. Depth tested, not written, a little
//   towards the eye (today's slope bias of the grid and the rings).
// - `over`: what is drawn over everything: the thing in hand's red copy and its arrow, the resize handles.
//
// The vertex is the static one: its colour sRGB (decoded by pow 2.2, as the films' `hexInto`) times its alpha, the
// slot's low byte the shape (`SHAPE_*`: a plain colour, or a shape drawn from the uv: the grid's lines, the ring's
// band, the sparkle's twinkle, the puff, the glow's disc, which stand in for today's Canvas2D textures), its bits
// `ADD` (added on top: sparkles, the glow), `NO_FOG` (the handles, the cursor, the red copy), `HOT` (the marker's
// colours past 1) and `BEAT` (New game's chosen lot's light, beating by the wind's clock). Out: premultiplied.
//@ pipeline marker passes=main vertex=static layout=lines later
//@ pipeline veil passes=main vertex=static layout=lines blend=premul depth=test cull=none bias=2,4 later
//@ pipeline over passes=main vertex=static layout=lines blend=premul depth=always cull=none later
#include "frame.wgsl"
#include "lib/pack.wgsl"

@group(0) @binding(0) var<uniform> frame: Frame;

const SHAPE_PLAIN: u32 = 0u;
const SHAPE_GRID: u32 = 1u;
const SHAPE_RING: u32 = 2u;
const SHAPE_SPARKLE: u32 = 3u;
const SHAPE_PUFF: u32 = 4u;
const SHAPE_GLOW: u32 = 5u;
const ADD: u32 = 1u << 8u;
const NO_FOG: u32 = 1u << 9u;
const HOT: u32 = 1u << 10u;
const BEAT: u32 = 1u << 11u;

struct VsOut {
    @builtin(position) clip: vec4f,
    @location(0) colour: vec4f,
    @location(1) uv: vec2f,
    @location(2) world: vec3f,
    @location(3) @interpolate(flat) slot: u32,
}

@vertex
fn vs(@location(0) pos: vec3f, @location(1) normal: vec4i, @location(2) colour: vec4f, @location(3) uv: vec2f) -> VsOut {
    return VsOut(frame.view_proj * vec4f(pos, 1.0), colour, uv, pos, unpack_slot(normal));
}

/// A piecewise-linear radial gradient through four stops (`at`, the alpha there), past the last 0.
fn ramp(r: f32, at: vec4f, alpha: vec4f) -> f32 {
    if (r <= at.x) {
        return alpha.x;
    }
    if (r <= at.y) {
        return mix(alpha.x, alpha.y, (r - at.x) / (at.y - at.x));
    }
    if (r <= at.z) {
        return mix(alpha.y, alpha.z, (r - at.y) / (at.z - at.y));
    }
    if (r <= at.w) {
        return mix(alpha.z, alpha.w, (r - at.z) / (at.w - at.z));
    }
    return 0.0;
}

/// A line `w` wide (in tiles) at every multiple of `step`, box-filtered over the pixel's footprint `fp` (the uv's
/// change a pixel across each axis's lines): how much of the pixel it covers, as the grid's texture (128 px, its
/// lines 2 px) mipmapped and sampled 4x anisotropic averaged it.
fn grid_line(uv: vec2f, step: f32, w: f32, fp: vec2f) -> f32 {
    let d = abs(fract(uv / step + 0.5) - 0.5) * step;
    let f = max(fp, vec2f(1e-6));
    let a = clamp((min(d + f * 0.5, vec2f(w * 0.5)) - max(d - f * 0.5, vec2f(-w * 0.5))) / f, vec2f(0.0), vec2f(1.0));
    return max(a.x, a.y);
}

/// The shape's alpha at `uv` (`fp`: the uv's footprint a pixel, `ff`: the twinkle's; derivatives are taken where
/// control flow is uniform).
fn shape(kind: u32, uv: vec2f, fp: vec2f, f: f32, ff: f32) -> f32 {
    let r = length(uv - 0.5) * 2.0;
    switch kind {
        case 1u: {
            // The tile grid: the edge at 1, the half-tile line at 0.55, the quarters at 0.3, each 2/128 of a tile.
            let w = 2.0 / 128.0;
            return max(grid_line(uv, 1.0, w, fp), max(grid_line(uv, 0.5, w, fp) * 0.55, grid_line(uv, 0.25, w, fp) * 0.3));
        }
        case 2u: {
            if (r > 0.9) {
                return mix(0.85, 0.0, min((r - 0.9) / 0.1, 1.0));
            }
            return ramp(r, vec4f(0.0, 0.5, 0.76, 0.9), vec4f(0.0, 0.12, 1.0, 0.85));
        }
        case 3u: {
            // A soft glow and a four-pointed twinkle (its edges the canvas's quadratic curves, near enough the
            // parabola √|x| + √|y| = 1).
            let glow = ramp(r, vec4f(0.0, 0.25, 1.0, 1.0), vec4f(1.0, 0.5, 0.0, 0.0));
            let star = 0.95 * (1.0 - smoothstep(1.0 - ff, 1.0, f));
            return star + glow * (1.0 - star);
        }
        case 4u: {
            return ramp(r, vec4f(0.0, 0.5, 1.0, 1.0), vec4f(0.9, 0.45, 0.0, 0.0));
        }
        case 5u: {
            return ramp(r, vec4f(0.0, 0.25, 0.6, 1.0), vec4f(0.9, 0.45, 0.12, 0.0));
        }
        default: {
            return 1.0;
        }
    }
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4f {
    let q = abs(in.uv - 0.5) * 2.0 / (30.0 / 32.0);
    let f = sqrt(q.x) + sqrt(q.y);
    let fp = sqrt(dpdx(in.uv) * dpdx(in.uv) + dpdy(in.uv) * dpdy(in.uv));
    let s = shape(in.slot & 0xffu, in.uv, fp, f, fwidth(f));
    var c = decode_colour(in.colour.rgb);
    if ((in.slot & 0xffu) == SHAPE_GRID) {
        // (The grid's texture is white lines on black, its colour read as sRGB: where its mipmaps thin a line to a
        // part of a pixel, the colour is that part decoded, as its alpha is that part.)
        let w = 2.0 / 128.0;
        let rgb = max(grid_line(in.uv, 1.0, w, fp), max(grid_line(in.uv, 0.5, w, fp), grid_line(in.uv, 0.25, w, fp)));
        c *= pow(rgb, 2.2);
    }
    if ((in.slot & HOT) != 0u) {
        c *= 4.0;
    }
    if ((in.slot & NO_FOG) == 0u) {
        // The haze (`fog.wgsl`'s, which binds the whole scene layout).
        let x = max(0.0, distance(in.world, frame.eye.xyz) - frame.haze.x) * frame.fog.w;
        c = mix(frame.fog.rgb, c, exp(-2.2 * x * x));
    }
    var a = clamp(in.colour.a * s, 0.0, 1.0);
    if ((in.slot & BEAT) != 0u) {
        // (The chosen lot's light beats, 0.82 to 1 of it, by the wind's clock: `overview.ts`'s `beat`.)
        a *= 0.82 + 0.18 * sin(frame.eye.w * 3.2);
    }
    return vec4f(c * a, select(a, 0.0, (in.slot & ADD) != 0u));
}
