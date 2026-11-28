// The frame block (RUST-PLAN.md 2.1 pass 1, section 3; H-01): what every surface of a frame reads, one uniform
// buffer at group 0. `units.rs` `FrameBlock` writes it: the same fields in the same order (a test holds the two
// together). Colours are linear with their strengths and unit factors already in them (`units.rs`). Game space as
// it is: y up, z south, nothing mirrored.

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
    // x: the haze starts this far from the eye (m). yzw: free (the land's veil, H-07).
    haze: vec4f,
    // Cloud shadows: xy the map's offset, z 1 / the metres it spans, w the share of the sun a cloud takes (0: none).
    cloud: vec4f,
    // xy: 1 / the scene target's size (pixels). zw: free.
    pixel: vec4f,
    // x: Soft (1) or Classic (0). y: the units of the lights' highlights (SPECULAR_UNITS). z: what is drawn (0 the
    // lit colour, 1 the base colour, 2 the normal). w: the share of contact shading that direct light takes.
    look: vec4f,
}
