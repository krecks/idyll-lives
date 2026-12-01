// The frame block (RUST-PLAN.md 2.1 pass 1, section 3; H-01): what every surface of a frame reads, one uniform
// buffer at group 0. `units.rs` `FrameBlock` writes it: the same fields in the same order (a test holds the two
// together). Colours are linear with their strengths and unit factors already in them (`units.rs`). Game space as
// it is: y up, z south, nothing mirrored.

// The house's state (H-03, `rooms.rs` `RoomsBlock`): the cutaway, Build mode's wall hole, the dug-out ground, the
// underground and windowless rooms, the room mask's place and the rooms' shares of the sky's light.
struct Rooms {
    // x: 1 while every wall is down. y: the cut walls' stub height (m, in a storey's own space). z: the look bits
    // (1 +x, 2 -x, 4 +z, 8 -z: where the camera looks along; `geometry.rs` `LOOK`). w: free.
    cut: vec4f,
    // Build mode's preview stands in for this stretch of wall: within `hole_span.x` m of the segment `hole` (x0, z0,
    // x1, z1), between heights `hole_span.y` and `.z`. A zero width hides nothing.
    hole: vec4f,
    hole_span: vec4f,
    // The ground dug away over a basement (x0, z0, x1, z1): the underground's rectangle too.
    dig: vec4f,
    // x: dug (1) or not. y: the ground is dug above this height (m).
    dig_span: vec4f,
    // xyz: the shares of the sun, the sky's fill and the environment that reach underground and into rooms
    // without windows. w: 1 while the basement is in view (inside `dig` is underground then).
    under: vec4f,
    // The windowless rooms' tiles: heights (y0, y1; none while both are 0), and their place (x0, z0 in m, w, d in
    // tiles) in the mask's rows from `DARK_ROW`.
    dark_band: vec4f,
    dark_area: vec4f,
    // The room mask's place (x0, z0 in m, w, d in tiles) and storeys (the lowest, how many, the storey height, and 1
    // while masking: nothing is masked at 0).
    room_area: vec4f,
    room_band: vec4f,
    // rgb: the lamps' light off a room's walls and floor, at a room's full level.
    room_bounce: vec4f,
    // rgb: a room's shares of the sky's ambient and of its fill by day, in the room's tint (1: the garden's).
    room_day_ambient: vec4f,
    room_day_fill: vec4f,
}

// Out of doors (H-07, `units.rs` `OutdoorBlock`): the sky's dome and its clouds (`sky.wgsl`), the land's veil
// (`fog.wgsl`), the water (`water.wgsl`). Game space.
struct Outdoor {
    // The dome's colour (`fog.wgsl` `dome_colour`; today's shared/skyMap.ts `domeColour`): the horizon's (`low`) to
    // the zenith's (`high`), and the glow round the sun (`glow`, its strength in it) towards `sun` (unit). low.w: the
    // dome's radius (m). high.w: the clouds' band's turn about y (rad). sun.w, glow.w: free.
    low: vec4f,
    high: vec4f,
    sun: vec4f,
    glow: vec4f,
    // rgb: the clouds' colour (linear, as drawn). w: their opacity (0: no band).
    clouds: vec4f,
    // The land's veil (today's `setLandVeil`): clear within zw m either side of xy (x, z), whole `veil_fade.x` m past
    // that, at strength `veil_fade.y` (0: none, the game's); whole from `veil_fade.z` m from the eye; whatever its
    // strength, whole over the last `veil_fade.w` m before it is whole (0: not; the curtain drawn).
    veil: vec4f,
    veil_fade: vec4f,
    // The water's flow map at a point: uv = xz · xy + zw (1 / its size in m, its first sample's texel middle).
    water_area: vec4f,
    // x: the water's clock (s, slowed with Reduce motion). y: the second still layer's drift (0 with Reduce motion).
    // zw: free.
    water_clock: vec4f,
}

struct Frame {
    view_proj: mat4x4f,
    // World to the sun map's clip space: x and y -1..1 across the square, z reversed (1 nearest the sun, 0 the far end).
    sun_proj: mat4x4f,
    // xyz: the eye. w: the shown clock (s).
    eye: vec4f,
    // xyz: towards the sun or the moon (unit). w: how strong its cast shadows are (0: no map, everything lit).
    sun_dir: vec4f,
    // rgb: the sun's light on a surface square on to it (the look's strength × SUN_UNITS). w: free.
    sun_colour: vec4f,
    // x: the sun map's texels a side. y: how far a receiver is read out along its normal (m). z: the share of the
    // map's radius² over which shadows fade to lit at its edge. w: free.
    sun_map: vec4f,
    // The sky's hemispheric fill: `sky` from where it comes (`hemi`), `ground` from the other side (× strength).
    // sky.w: daylight, 0 (night) to 1. ground.w: the environment's strength (× ENV_UNITS): `sh` and reflections.
    sky: vec4f,
    ground: vec4f,
    // xyz: where the fill comes from (unit). w: free.
    hemi: vec4f,
    // The sky's ambient harmonics (PlayCanvas's nine, in game space), rgb each.
    sh: array<vec4f, 9>,
    // rgb: the haze's colour. w: its density (1 / m).
    fog: vec4f,
    // x: the haze starts this far from the eye (m). yzw: free.
    haze: vec4f,
    // Cloud shadows: xy the map's offset, z 1 / the metres it spans, w the share of the sun a cloud takes (0: none).
    cloud: vec4f,
    // xy: 1 / the scene target's size (pixels). zw: free.
    pixel: vec4f,
    // x: Soft (1) or Classic (0). y: the units of the lights' highlights (SPECULAR_UNITS). z: what is drawn (0 the
    // lit colour, 1 the base colour, 2 the normal; + 4: encoded for the screen, the views that show the colour
    // itself). w: the share of contact shading that direct light takes.
    look: vec4f,
    rooms: Rooms,
    // The plants (H-06, `wind.wgsl`): x the wind's strength (1 as made; 0 still: Reduce motion, `?still`); yzw free.
    plants: vec4f,
    outdoor: Outdoor,
    // A preview studio's lights past its key, the sun (R-20; none in the game), no shadows: `extra[2i]` xyz towards
    // light i (unit), w 1 if it gives highlights; `extra[2i + 1]` rgb its light (x SUN_UNITS). `extra[1].w`: how many.
    extra: array<vec4f, 6>,
}
