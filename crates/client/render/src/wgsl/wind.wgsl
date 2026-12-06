// The plants (RUST-PLAN.md 3, H-06; today's `pc/nature.ts` `windCode`, `shaders/fog.ts` `veilSinkCode`): the lot's
// and the woods' trunks, foliage and leaf cards, drawn as `surface.wgsl` draws a placed thing, with:
// - the wind: a height²-weighted bend in gusts (a two-sine sway along `WIND_DIR`, phased by where the copy stands),
//   and on leaves a flutter in world metres (the copy's scale divided out; none with `FLAG_WIND_STILL`, a part grown
//   from nothing), by the wind's clock (`frame.eye.w`: `Frame::wind_s`) times the wind's strength (`frame.plants.x`);
// - the leaves' tint (`LEAVES`): a hue and value a plant from the hash of where it stands, tops lighter and warmer and
//   undersides darker, less on a conifer's blue-green, the tops a grey by night; petals keep their colour but go most
//   of the way to grey by night;
// - the veil's sinking: a copy scaled down about its foot as the land's veil takes where it stands.
// None of it in the shadow passes (the sun's map holds still casters: trees cast still shadows), and no contact
// shading on or from them (no pre-pass row; today's `withoutContact`).
// Constants as `client_scene::nature::decor` (`WIND`, `wind_kind`) and `nature.ts` `LEAVES` (a test holds them).
// (`bake`: the trees' cards' pictures, `plants/bake.rs`, drawn by these rows as `frame.look.z` says: `surface.wgsl`.)
//@ pipeline trunk passes=main,mirror,sun,lamp,bake defines=WIND
//@ pipeline foliage passes=main,mirror,sun,lamp,bake defines=WIND,LEAVES
//@ pipeline leaves passes=main,mirror,sun,lamp,bake cutout cull=none defines=WIND,LEAVES
#include "lib/plants.wgsl"

#if LEAVES
const WIND_KIND: vec4f = WIND_LEAVES;
#else
const WIND_KIND: vec4f = WIND_BARK;
#endif

#include "surface.wgsl"
