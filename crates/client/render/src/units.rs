//! The look's light in the renderer's units, and the two uniform blocks it goes into (RUST-PLAN.md 6.6 rows 2 and
//! 5, H-01; today's `pc/lightUnits.ts` and `applyLighting`).
//!
//! The look (`client_scene::look`) keeps the units it was tuned in: a directional light of strength 1 falling
//! square on lights a white surface to 1 / π; the sky's hemispheric fill of strength 1 lights it to 1; the
//! environment's strength scales the sky's own irradiance and reflections. The lit core (`wgsl/lit.wgsl`) is
//! today's shading term for term, so the factors are today's; the P1 stage calibrates them against the reference
//! pictures (`render-plan/reference.md`), with `?lightmix=` (`light_mix`) to light one part at a time.
//!
//! `FrameBlock` is `wgsl/frame.wgsl`'s `Frame`, `PostBlock` is `wgsl/post.wgsl`'s `Post`: the same fields in the
//! same order (the tests hold each pair together). The renderer keeps one of each, sets what changed (a lighting
//! step, the camera, the sun map, a resize) and writes the bytes.

use crate::frame::Diag;
use bytemuck::{Pod, Zeroable};
use client_base::js;
use client_base::render_types::Shading;
use client_scene::environment::{Lighting, RGB};
use client_scene::image_processing::{
    ColorCurveSettings, CurveUniforms, NEUTRAL_CURVES, VignetteSettings, curve_uniforms,
    vignette_uniforms,
};
use client_scene::look::Look;
use client_scene::math::to_linear;

/// The sun, the moon and the lamps: a light of strength `I` lights a surface to `albedo / π · I` in the look's
/// units, to `albedo · I` in the lit core's.
pub const SUN_UNITS: f64 = std::f64::consts::FRAC_1_PI;
/// The sky's hemispheric fill: the look's strengths as they are.
pub const SKY_UNITS: f64 = 1.0;
/// The sky's ambient harmonics and reflections: the lit core takes the specularity off the ambient once more than
/// the look was tuned with, so the environment alone came out 4 to 5 % dark.
pub const ENV_UNITS: f64 = 1.05;
/// The lights' highlights (`frame.look.y`): by the units alone π; 2.8 suits noon and the golden hour best together.
pub const SPECULAR_UNITS: f32 = 2.8;
/// A light fitting's lit glass at night: this many times the colour it glows in, so it clears the bloom's threshold.
pub const LAMP_GLASS: f64 = 1.5;
/// The share of contact shading that the sun's and the lamps' light takes (`frame.look.w`; the sky's takes it all).
pub const CONTACT_DIRECT: f32 = 0.35;
/// Where the sky's fill comes from (game space; normalised in the block).
pub const SKY_FILL_DIRECTION: [f32; 3] = [0.2, 1.0, -0.3];
/// The sun map: receivers are read this many texels out along their normal, and shadows fade to lit over this
/// share of the map's radius² at its edge.
pub const NORMAL_OFFSET_TEXELS: f32 = 0.75;
pub const SHADOW_EDGE_FADE: f32 = 0.15;
/// The night grade's tint, and the amount below which it is off.
pub const NIGHT_TINT: [f32; 3] = [0.8, 0.94, 1.45];
pub const NIGHT_OFF: f64 = 0.001;

/// `?lightmix=sun,sky,env`: scales of the look's sun, sky fill and environment light (1 where left out or not a
/// number), to compare them one by one with reference pictures.
pub fn light_mix(text: &str) -> Option<[f64; 3]> {
    if text.is_empty() {
        return None;
    }
    let mut mix = [1.0; 3];
    for (m, part) in mix.iter_mut().zip(text.split(',')) {
        let x = js::to_number(part);
        if x.is_finite() {
            *m = x;
        }
    }
    Some(mix)
}

/// What a scene surface draws (`frame.look.z`; `?diag=albedo`, `normals`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    Lit = 0,
    Albedo = 1,
    Normals = 2,
    /// The occlusion, the glossiness and a leaf's share of its plant's tint: the plants' rows alone (the cards' bake).
    Surface = 3,
}

/// A column-major 4 × 4, as WGSL's `mat4x4f`.
pub type Mat4 = [[f32; 4]; 4];

const IDENTITY: Mat4 = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

/// `wgsl/frame.wgsl`'s `Frame` (its comments say what each field is).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct FrameBlock {
    pub view_proj: Mat4,
    pub sun_proj: Mat4,
    pub eye: [f32; 4],
    pub sun_dir: [f32; 4],
    pub sun_colour: [f32; 4],
    pub sun_map: [f32; 4],
    pub sky: [f32; 4],
    pub ground: [f32; 4],
    pub hemi: [f32; 4],
    pub sh: [[f32; 4]; 9],
    pub fog: [f32; 4],
    pub haze: [f32; 4],
    pub cloud: [f32; 4],
    pub pixel: [f32; 4],
    pub look: [f32; 4],
    /// The house's part (H-03, `rooms.rs`).
    pub rooms: crate::rooms::RoomsBlock,
    /// The plants (H-06): x the wind's strength.
    pub plants: [f32; 4],
    /// The sky, the land's veil and the water (H-07).
    pub outdoor: OutdoorBlock,
    /// A preview studio's lights past the sun (R-20; `set_extra`).
    pub extra: [[f32; 4]; 6],
}

/// `wgsl/frame.wgsl`'s `Outdoor` (its comments say what each field is).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct OutdoorBlock {
    pub low: [f32; 4],
    pub high: [f32; 4],
    pub sun: [f32; 4],
    pub glow: [f32; 4],
    pub clouds: [f32; 4],
    pub veil: [f32; 4],
    pub veil_fade: [f32; 4],
    pub water_area: [f32; 4],
    pub water_clock: [f32; 4],
}

/// The sky's dome's radius (m; today's lotContents.ts `SKY_RADIUS`): the town view moves it out (`OutdoorBlock::low`'s
/// w).
pub const SKY_RADIUS: f32 = 700.0;

/// The dome's radius for a camera whose far plane the town view moved out to `far` m, `blend` into the town view
/// (today's `skyReach`, `SKY_FAR_SHARE` 0.97): eased out to just inside the plane, so the land past `SKY_RADIUS`
/// is not behind the sky.
pub fn sky_reach(far: f32, blend: f32) -> f32 {
    SKY_RADIUS + (far * 0.97 - SKY_RADIUS).max(0.0) * blend
}

/// The vertices of the sky's dome (`wgsl/sky.wgsl`: 32 quads round, 16 rows, two triangles a quad) and of the clouds'
/// band (48 sides).
pub const SKY_VERTICES: u32 = 32 * 16 * 6;
pub const CLOUD_VERTICES: u32 = 48 * 6;

impl Default for OutdoorBlock {
    /// A grey sky round a dome of `SKY_RADIUS` (today's `setSky(null)`), no clouds, no veil, still water.
    fn default() -> Self {
        OutdoorBlock {
            low: [0.6, 0.6, 0.6, SKY_RADIUS],
            high: [0.6, 0.6, 0.6, 0.0],
            sun: [0.0, 1.0, 0.0, 0.0],
            veil_fade: [1.0, 0.0, 1.0, 0.0],
            water_area: [1.0, 1.0, 0.5, 0.5],
            water_clock: [0.0, 1.0, 0.0, 0.0],
            ..Zeroable::zeroed()
        }
    }
}

impl OutdoorBlock {
    /// The hour's sky (a lighting step; today's `Sky.update`): the dome's colours, from the horizon's (the clear
    /// colour) to the zenith's, the glow round the sun strongest at golden hour, faint at noon, a dim halo round the
    /// moon at night; the clouds' lit side sky-bright by day, sunset-tinted at golden hour, dim at night, decoded twice
    /// as today's (handed to PlayCanvas as an sRGB colour it decodes again). The dome's radius and the clouds' turn are
    /// kept.
    pub fn set_light(&mut self, l: &Lighting) {
        let strength = (l.sun_intensity / 2.5).min(1.0) * (0.35 + 0.65 * (1.0 - l.sun_up));
        let rgb = |c: &RGB| [c.r as f32, c.g as f32, c.b as f32];
        let [c, z, s] = [rgb(&l.clear_color), rgb(&l.zenith_color), rgb(&l.sun_color)];
        let d = &l.sun_direction;
        self.low = [c[0], c[1], c[2], self.low[3]];
        self.high = [z[0], z[1], z[2], self.high[3]];
        self.sun = [-d.x as f32, -d.y as f32, -d.z as f32, 0.0];
        let g = strength as f32;
        self.glow = [s[0] * g, s[1] * g, s[2] * g, 0.0];
        let k = 0.35 + 0.25 * (1.0 - l.sun_up);
        let bright = (0.25 + l.sun_intensity * 0.28).min(1.15);
        let lit = |c: f64, s: f64| to_linear(to_linear((c + (s - c) * k) * bright)) as f32;
        let (c, s) = (&l.clear_color, &l.sun_color);
        self.clouds = [lit(c.r, s.r), lit(c.g, s.g), lit(c.b, s.b), self.clouds[3]];
    }

    /// The dome's radius (m; `SKY_RADIUS` in the game): it hides what lies past it (today's `Sky.reach`).
    pub fn set_reach(&mut self, radius: f32) {
        self.low[3] = radius;
    }

    /// The clouds' band: drawn (`shown`, its picture bound) and turned `turn` radians about y (today's `Sky.drift`:
    /// `4e-6` a millisecond).
    pub fn set_clouds(&mut self, shown: bool, turn: f32) {
        self.clouds[3] = if shown { 1.0 } else { 0.0 };
        self.high[3] = turn;
    }

    /// The menus' land's veil (today's `setLandVeil`, game space): clear within `half` (x, z) m either side of
    /// `middle`, whole `fade` m past that, at `strength` (0: none), whole from `near` m from the eye, whole whatever
    /// its strength over the last `edge` m before it is whole (0: not).
    pub fn set_veil(
        &mut self,
        middle: [f32; 2],
        half: [f32; 2],
        fade: f32,
        strength: f32,
        near: f32,
        edge: f32,
    ) {
        self.veil = [middle[0], middle[1], half[0], half[1]];
        self.veil_fade = [
            fade.max(1.0),
            strength.clamp(0.0, 1.0),
            near.max(1.0),
            edge.max(0.0),
        ];
    }

    /// The water's flow map over `cols` × `rows` samples `cell` m apart from the origin, with a still `border` of
    /// texels round them (today's `WaterFlowMap.resize`), and the water's clock (s) and the second still layer's drift
    /// (1; 0 with Reduce motion).
    pub fn set_water(
        &mut self,
        cols: u32,
        rows: u32,
        cell: f32,
        border: u32,
        clock: f32,
        drift: f32,
    ) {
        let (w, h) = ((cols + 2 * border) as f32, (rows + 2 * border) as f32);
        let b = border as f32 + 0.5;
        self.water_area = [1.0 / (w * cell), 1.0 / (h * cell), b / w, b / h];
        self.water_clock = [clock, drift, 0.0, 0.0];
    }
}

impl Default for FrameBlock {
    /// Day, the Soft look, no sun map, no sky file, no haze: a device nobody has told the time. (Settings' own
    /// default is Classic: the renderer tells it, `set_shading`.)
    fn default() -> Self {
        let [x, y, z] = SKY_FILL_DIRECTION;
        let len = (x * x + y * y + z * z).sqrt();
        FrameBlock {
            view_proj: IDENTITY,
            sun_proj: IDENTITY,
            sun_dir: [0.0, 1.0, 0.0, 0.0],
            sun_map: [1.0, 0.0, SHADOW_EDGE_FADE, 0.0],
            sky: [0.0, 0.0, 0.0, 1.0],
            hemi: [x / len, y / len, z / len, 0.0],
            pixel: [1.0, 1.0, 0.0, 0.0],
            look: [1.0, SPECULAR_UNITS, 0.0, CONTACT_DIRECT],
            rooms: Default::default(),
            plants: [1.0, 0.0, 0.0, 0.0],
            outdoor: Default::default(),
            ..Zeroable::zeroed()
        }
    }
}

/// The most lights a preview studio has past its key (`FrameBlock::extra`).
pub const EXTRA_LIGHTS: usize = 3;

/// A directional light of a preview studio's past its key (R-20: `studio.ts` and `itemScene.ts` `lights`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StudioLight {
    /// The way the light travels (game space; need not be unit).
    pub way: [f64; 3],
    /// In the look's units (as the sun's).
    pub strength: f64,
    pub colour: [f64; 3],
    /// It gives highlights (PlayCanvas's `affectSpecularity`).
    pub highlights: bool,
}

/// A preview studio's own look past its stage light: its other lights and the image processing's contrast after the
/// tone mapping (`pageLook`'s `contrast`).
#[derive(Clone, Debug, PartialEq)]
pub struct StudioLights {
    pub lights: Vec<StudioLight>,
    pub contrast: f64,
}

impl FrameBlock {
    /// The hour's light (a lighting step; today's `applyLighting`): the sun, the sky's fill, the environment's
    /// strength, the haze and the daylight. The look's sun and sky colours are used as linear; the haze is the
    /// horizon's colour decoded twice, as the look was tuned with it (a deeper blue than the horizon).
    pub fn set_light(&mut self, l: &Lighting, look: &Look, mix: Option<[f64; 3]>) {
        let [sun, sky, env] = mix.unwrap_or([1.0; 3]);
        let scaled =
            |c: &RGB, k: f64, w: f32| [(c.r * k) as f32, (c.g * k) as f32, (c.b * k) as f32, w];
        let d = &l.sun_direction;
        // (The look's direction is the way the light travels.)
        self.sun_dir = [-d.x as f32, -d.y as f32, -d.z as f32, self.sun_dir[3]];
        self.sun_colour = scaled(&l.sun_color, l.sun_intensity * sun * SUN_UNITS, 0.0);
        let fill = l.sky_intensity * sky * SKY_UNITS;
        let ramp = (l.sun_up / 0.3).clamp(0.0, 1.0);
        let daylight = (1.0 - l.night) * ramp * ramp * (3.0 - 2.0 * ramp);
        self.sky = scaled(&l.sky_color, fill, daylight.clamp(0.0, 1.0) as f32);
        self.ground = scaled(
            &l.ground_color,
            fill,
            (l.env_intensity * env * ENV_UNITS) as f32,
        );
        let twice = |c: f64| to_linear(to_linear(c)) as f32;
        let c = &l.clear_color;
        self.fog = [twice(c.r), twice(c.g), twice(c.b), look.fog as f32];
    }

    /// A preview studio's lights past its key (`studio`; none: the game's), at most `EXTRA_LIGHTS`: each light's way
    /// (where it travels, game space), strength in the look's units, colour (linear) and whether it gives highlights.
    pub fn set_extra(&mut self, studio: Option<&StudioLights>) {
        self.extra = [[0.0; 4]; 6];
        for (i, l) in studio
            .map_or(&[][..], |s| &s.lights)
            .iter()
            .take(EXTRA_LIGHTS)
            .enumerate()
        {
            let n = l.way.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-9);
            let to = l.way.map(|v| (-v / n) as f32);
            self.extra[2 * i] = [to[0], to[1], to[2], if l.highlights { 1.0 } else { 0.0 }];
            let k = l.strength * SUN_UNITS;
            self.extra[2 * i + 1] = [
                (l.colour[0] * k) as f32,
                (l.colour[1] * k) as f32,
                (l.colour[2] * k) as f32,
                0.0,
            ];
        }
        self.extra[1][3] = studio.map_or(0, |s| s.lights.len().min(EXTRA_LIGHTS)) as f32;
    }

    /// The sky file's ambient harmonics (`.pcenv`'s `sh`: PlayCanvas's nine × RGB, in its space, the game's
    /// mirrored in z): taken into game space, where the three terms odd in z change sign.
    pub fn set_sky(&mut self, sh: &[f32; 27]) {
        for (i, (out, rgb)) in self.sh.iter_mut().zip(sh.as_chunks::<3>().0).enumerate() {
            let sign = if (3..=5).contains(&i) { -1.0 } else { 1.0 };
            *out = [rgb[0] * sign, rgb[1] * sign, rgb[2] * sign, 0.0];
        }
    }

    /// The sun map: `proj` takes the world to its clip space (reversed-Z), over a square `half_side` m from its
    /// middle, `texels` a side; `strength` 1 for whole shadows, 0 for none (no map drawn: `?diag=noshadows`).
    pub fn set_sun_map(&mut self, proj: Mat4, texels: u32, half_side: f32, strength: f32) {
        self.sun_proj = proj;
        let offset = NORMAL_OFFSET_TEXELS * 2.0 * half_side / texels as f32;
        self.sun_map = [texels as f32, offset, SHADOW_EDGE_FADE, 0.0];
        self.sun_dir[3] = strength;
    }

    /// The scene target's size in pixels (contact shading is read by the fragment's place in it).
    pub fn set_size(&mut self, width: u32, height: u32) {
        self.pixel = [
            1.0 / width.max(1) as f32,
            1.0 / height.max(1) as f32,
            0.0,
            0.0,
        ];
    }

    /// Settings' Shading (live: a uniform, nothing compiles).
    pub fn set_shading(&mut self, shading: Shading) {
        self.look[0] = if shading == Shading::Soft { 1.0 } else { 0.0 };
    }

    /// What the surfaces draw; `encoded`: for the screen (the views that show the colour itself: `PostBlock::set_plain`
    /// shows the scene as it is then), as today's client draws those straight onto the canvas, blending in gamma space.
    pub fn set_output(&mut self, output: Output, encoded: bool) {
        self.look[2] = (output as u32 + if encoded { 4 } else { 0 }) as f32;
    }

    /// `?diag=albedo` and `normals`: every lit surface as its base colour or its normal instead of its shading;
    /// those and `linear`: the colour itself, encoded.
    pub fn set_diag(&mut self, diag: Diag) {
        let output = match (diag.has("albedo"), diag.has("normals")) {
            (true, _) => Output::Albedo,
            (_, true) => Output::Normals,
            _ => Output::Lit,
        };
        self.set_output(output, output != Output::Lit || diag.has("linear"));
    }
}

/// The colour behind everything (the scene pass' clear, linear): the horizon's, decoded once.
pub fn clear_colour(l: &Lighting) -> [f64; 3] {
    let c = &l.clear_color;
    [to_linear(c.r), to_linear(c.g), to_linear(c.b)]
}

/// `wgsl/post.wgsl`'s `Post`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct PostBlock {
    pub tone: [f32; 4],
    pub vignette1: [f32; 4],
    pub vignette2: [f32; 4],
    pub curve_neutral: [f32; 4],
    pub curve_positive: [f32; 4],
    pub curve_negative: [f32; 4],
    pub night_tint: [f32; 4],
    /// The bloom: x its strength in the compose, y the threshold, z the knee (`post::Post` sets it).
    pub bloom: [f32; 4],
}

impl PostBlock {
    /// The look's contrast, vignette and colour curves for a picture `width` × `height` pixels (today's `gameLook`),
    /// at exposure 1 and by day until `set_light`.
    pub fn new(look: &Look, width: u32, height: u32) -> PostBlock {
        let mut curves = CurveUniforms::default();
        curve_uniforms(
            &ColorCurveSettings {
                global_saturation: look.saturation,
                highlights_hue: look.highlights_hue,
                highlights_density: look.highlights_density,
                shadows_hue: look.shadows_hue,
                shadows_density: look.shadows_density,
                ..NEUTRAL_CURVES
            },
            &mut curves,
        );
        let [r, g, b] = NIGHT_TINT;
        let mut post = PostBlock {
            tone: [1.0, look.contrast as f32, 0.0, 0.0],
            curve_neutral: curves.neutral,
            curve_positive: curves.positive,
            curve_negative: curves.negative,
            night_tint: [r, g, b, 0.0],
            ..Zeroable::zeroed()
        };
        post.set_size(look, width, height);
        post
    }

    /// The vignette's shape follows the picture's proportions.
    pub fn set_size(&mut self, look: &Look, width: u32, height: u32) {
        let vignette = VignetteSettings {
            weight: look.vignette,
            stretch: 0.5,
            color: [0.02, 0.02, 0.04],
            camera_fov: None,
            center_x: None,
            center_y: None,
        };
        vignette_uniforms(
            width as f64,
            height as f64,
            &vignette,
            &mut self.vignette1,
            &mut self.vignette2,
        );
    }

    /// The hour's exposure and night grade (a lighting step). `grade`: the share of the grade this pass draws (1;
    /// 0 where FXAA follows and has it, and with `?diag=nonight`; 0.3 in the basement).
    pub fn set_light(&mut self, l: &Lighting, look: &Look, grade: f64) {
        self.tone[0] = (l.exposure * look.exposure) as f32;
        let night = l.night * look.night_grade * grade;
        self.tone[2] = if night > NIGHT_OFF { night as f32 } else { 0.0 };
    }

    /// The scene's colour as it is, with no image processing or grade (`?diag=linear`, `albedo`, `normals`: the scene
    /// draws them encoded, `FrameBlock::set_output`).
    pub fn set_plain(&mut self, plain: bool) {
        self.tone[3] = if plain { 1.0 } else { 0.0 };
    }

    /// `?diag=linear`, `albedo` and `normals` show the colour itself.
    pub fn set_diag(&mut self, diag: Diag) {
        self.set_plain(["linear", "albedo", "normals"].iter().any(|d| diag.has(d)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipelines::FILES;
    use client_scene::environment::lighting_at;
    use client_scene::look::LOOK;
    use std::mem::{offset_of, size_of};

    /// `lotContents.ts` `skyReach`'s values (its formula in Bun): the play camera's dome, half way into the town
    /// view, the town view at its farthest, a far plane inside the dome.
    #[test]
    fn the_sky_moves_out_with_the_town_views_far_plane() {
        assert_eq!(sky_reach(2600.0, 0.0), 700.0);
        assert_eq!(sky_reach(2600.0, 0.5), 1611.0);
        assert_eq!(sky_reach(4000.0, 1.0), 3880.0);
        assert_eq!(sky_reach(600.0, 1.0), 700.0);
    }

    /// (name, offset) of each member of `file`'s struct `name`, and its size, as WGSL lays it out.
    fn wgsl_struct(file: &str, name: &str) -> (Vec<(String, u32)>, u32) {
        let source = FILES.iter().find(|(f, _)| *f == file).unwrap().1;
        let module = naga::front::wgsl::parse_str(source).unwrap();
        let (_, ty) = module
            .types
            .iter()
            .find(|(_, t)| t.name.as_deref() == Some(name))
            .unwrap();
        let naga::TypeInner::Struct { members, span } = &ty.inner else {
            panic!("{name} is not a struct");
        };
        let members = members
            .iter()
            .map(|m| (m.name.clone().unwrap(), m.offset))
            .collect();
        (members, *span)
    }

    macro_rules! offsets {
        ($t:ty: $($f:ident),*) => {
            vec![$((stringify!($f).to_string(), offset_of!($t, $f) as u32)),*]
        };
    }

    #[test]
    fn the_blocks_are_the_wgsl_structs() {
        let (members, size) = wgsl_struct("frame.wgsl", "Frame");
        assert_eq!(
            members,
            offsets!(FrameBlock: view_proj, sun_proj, eye, sun_dir, sun_colour, sun_map, sky, ground, hemi, sh, fog, haze, cloud, pixel, look, rooms, plants,
                outdoor, extra)
        );
        assert_eq!(size as usize, size_of::<FrameBlock>());
        let (members, size) = wgsl_struct("frame.wgsl", "Rooms");
        use crate::rooms::RoomsBlock;
        assert_eq!(
            members,
            offsets!(RoomsBlock: cut, hole, hole_span, dig, dig_span, under, dark_band, dark_area, room_area, room_band,
                room_bounce, room_day_ambient, room_day_fill)
        );
        assert_eq!(size as usize, size_of::<RoomsBlock>());
        let (members, size) = wgsl_struct("frame.wgsl", "Outdoor");
        assert_eq!(
            members,
            offsets!(OutdoorBlock: low, high, sun, glow, clouds, veil, veil_fade, water_area, water_clock)
        );
        assert_eq!(size as usize, size_of::<OutdoorBlock>());
        let (members, size) = wgsl_struct("post.wgsl", "Post");
        assert_eq!(
            members,
            offsets!(PostBlock: tone, vignette1, vignette2, curve_neutral, curve_positive, curve_negative, night_tint, bloom)
        );
        assert_eq!(size as usize, size_of::<PostBlock>());
    }

    #[test]
    fn the_light_at_eight_is_in_the_cores_units() {
        let mut l = Lighting::default();
        lighting_at(8.0 * 60.0, &LOOK, &mut l);
        let mut f = FrameBlock::default();
        f.set_light(&l, &LOOK, None);
        // A quarter of the way from the 7.5 key to the 9.5 key: a warm sun of strength 3.25 / π, by day.
        let t = 0.25;
        let sun = (3.0 + t) / std::f64::consts::PI;
        assert!(
            (f.sun_colour[0] as f64 - sun).abs() < 1e-6,
            "{:?}",
            f.sun_colour
        );
        assert!(f.sun_colour[2] < f.sun_colour[0]);
        assert_eq!(f.sky[3], 1.0);
        assert!((f.ground[3] as f64 - (0.64 + t * 0.04) * 1.05).abs() < 1e-6);
        // Towards the sun: up, and on the +x side in the morning.
        assert!(f.sun_dir[1] > 0.3 && f.sun_dir[0] > 0.0);
        let len: f32 = f.sun_dir[..3].iter().map(|x| x * x).sum();
        assert!((len - 1.0).abs() < 1e-5);
        assert_eq!(f.fog[3], 0.0032);
        // The haze is darker than the clear colour, which is darker than the look's hex.
        assert!((f.fog[0] as f64) < clear_colour(&l)[0] && clear_colour(&l)[0] < l.clear_color.r);

        // One part of the light at a time.
        f.set_light(&l, &LOOK, light_mix("0,1"));
        assert_eq!(f.sun_colour[..3], [0.0; 3]);
        assert!(f.sky[0] > 0.0 && f.ground[3] > 0.0);

        let mut p = PostBlock::new(&LOOK, 1920, 1080);
        p.set_light(&l, &LOOK, 1.0);
        assert!((p.tone[0] as f64 - (1.03 + t * 0.04) * 1.05).abs() < 1e-6);
        assert_eq!(p.tone[1..], [1.1, 0.0, 0.0]);
        lighting_at(0.0, &LOOK, &mut l);
        p.set_light(&l, &LOOK, 1.0);
        assert!((p.tone[2] - 0.85).abs() < 1e-6);
    }

    #[test]
    fn the_diag_views_reach_both_blocks() {
        let mut f = FrameBlock::default();
        let mut p = PostBlock::new(&LOOK, 16, 9);
        for (names, output, plain) in [
            (&["normals", "nosims"][..], 6.0, 1.0),
            (&["albedo"][..], 5.0, 1.0),
            (&["linear"][..], 4.0, 1.0),
            (&["noshadows"][..], 0.0, 0.0),
        ] {
            let diag = Diag::from_names(names.iter().copied());
            f.set_diag(diag);
            p.set_diag(diag);
            assert_eq!((f.look[2], p.tone[3]), (output, plain), "{names:?}");
        }
    }

    #[test]
    fn light_mix_reads_as_the_page_did() {
        assert_eq!(light_mix(""), None);
        assert_eq!(light_mix("0"), Some([0.0, 1.0, 1.0]));
        assert_eq!(light_mix("1,0,0.5"), Some([1.0, 0.0, 0.5]));
        assert_eq!(light_mix("x,2"), Some([1.0, 2.0, 1.0]));
    }

    #[test]
    fn the_harmonics_turn_into_game_space() {
        let mut sh = [0.0; 27];
        for (i, x) in sh.iter_mut().enumerate() {
            *x = i as f32 + 1.0;
        }
        let mut f = FrameBlock::default();
        f.set_sky(&sh);
        assert_eq!(f.sh[0], [1.0, 2.0, 3.0, 0.0]);
        assert_eq!(f.sh[3], [-10.0, -11.0, -12.0, 0.0]);
        assert_eq!(f.sh[5], [-16.0, -17.0, -18.0, 0.0]);
        assert_eq!(f.sh[8], [25.0, 26.0, 27.0, 0.0]);
    }
}
