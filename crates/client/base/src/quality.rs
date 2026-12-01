//! Graphics presets: a port of web/src/render/quality.ts (W0-020).

/// The three graphics presets (Settings > Performance > Graphics).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphicsPreset {
    Low,
    Medium,
    High,
}

/// How the grass is drawn (`QualitySettings.grass`; declared in `render/shared/grass.ts`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GrassQuality {
    /// Drawn within this distance of the eye (m); the ground carries the lawn past it.
    pub radius: f64,
    /// The share of the blades drawn (1 as made); fewer are drawn wider, covering the ground as well.
    pub density: f64,
    /// The nearest draw used (`GRASS.lods`): 1 leaves out the curved, 3-segment blades.
    pub nearest: f64,
}

/// Garden birds: at most `count`, living within `range` m of the viewed lot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Birds {
    pub count: f64,
    pub range: f64,
}

/// A big world's distances on a preset (`QualitySettings.openWorld`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpenWorldQuality {
    /// The stream radius's share: the chunks streamed in round the camera.
    pub stream: f64,
    /// The far LOD's houses past this (m) aren't drawn.
    pub far_cull: f64,
    /// The woods' squares further than this (m) aren't drawn: the haze has them.
    pub woods_far: f64,
    /// The side (m) of the woods' squares.
    pub woods_cell: f64,
    /// The lawn flowers' squares further than this (m) aren't drawn.
    pub flowers_far: f64,
    /// The ground tiles' finest and middle levels within these (m; past them the coarsest).
    pub tiles: [f64; 2],
    /// The camera's far plane (m).
    pub far: f64,
}

/// Every knob of a preset. (`webglMsaaSamples` is WebGL2 only and not ported.)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QualitySettings {
    /// Size of the sun's shadow map (texels a side).
    pub shadow_map_size: f64,
    /// How many times a second the sun's map is drawn again for the residents' poses (0: every change).
    pub shadow_rate: f64,
    /// 4: 4x multisampling of the HDR scene; 1: FXAA instead.
    pub msaa_samples: f64,
    /// Anisotropic filtering of the floor, wall, road and ground textures.
    pub anisotropy: f64,
    /// Every lamp lights (clustered lighting) rather than the four nearest the biggest rooms.
    pub clustered_lamps: bool,
    /// How many lamps cast shadows at once; 0: none.
    pub lamp_shadows: f64,
    /// At most this many redraws a second of a lamp's shadow map (0: every change).
    pub lamp_shadow_rate: f64,
    /// How many mirrors reflect the room; 0: none.
    pub mirrors: f64,
    /// A reflection's resolution, as a share of the screen's along each side.
    pub mirror_scale: f64,
    /// At most this many draws of a reflection a second (0: no cap).
    pub mirror_rate: f64,
    /// Game minutes between lighting updates at speed 3 and up.
    pub lighting_step: f64,
    /// Share of the lawn's flowers drawn.
    pub lawn_density: f64,
    /// The lawn's grass.
    pub grass: GrassQuality,
    /// The side (m) of the squares the game draws the woods in; 0: eight sectors round the town.
    pub woods_cell: f64,
    /// The woods round the town cast shadows.
    pub landscape_shadows: bool,
    /// The street outside the viewed lot casts the sun's shadows.
    pub street_shadows: bool,
    /// The residents cast the sun's shadows.
    pub character_shadows: bool,
    /// The lot's objects cast the sun's shadows from one merged mesh of their bodies.
    pub merged_object_shadows: bool,
    /// 1: the street's models' far versions, where they have one; 0: full detail.
    pub street_lod: u8,
    /// The menus' town, standing still, drawn once and shown again until something changes.
    pub hold_still_frames: bool,
    /// Metres from the camera within which things' ambient clips play; 0: none.
    pub ambient_range: f64,
    /// Garden birds.
    pub birds: Birds,
    /// Residents outdoors on any lot are drawn within this many metres of the camera's target.
    pub resident_radius: f64,
    /// A big world's distances: what is drawn round the roaming camera.
    pub open_world: OpenWorldQuality,
    /// Low's leaner picture chain.
    pub lean_targets: bool,
    /// Contact shading (screen-space ambient occlusion).
    pub contact_shading: bool,
    /// Cloud shadows by day.
    pub cloud_shadows: bool,
    /// The finishes' layers (sheen, clear coat).
    pub finish_layers: bool,
}

/// What the renderer is built with: a preset's knobs, and which preset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderQuality {
    pub settings: QualitySettings,
    pub preset: GraphicsPreset,
}

/// The open world as it was tuned (Medium and High).
const OPEN_WORLD: OpenWorldQuality = OpenWorldQuality {
    stream: 1.0,
    far_cull: 650.0,
    woods_far: 560.0,
    woods_cell: 256.0,
    flowers_far: 170.0,
    tiles: [200.0, 460.0],
    far: 2600.0,
};

const LOW: QualitySettings = QualitySettings {
    shadow_map_size: 1024.0,
    shadow_rate: 15.0,
    msaa_samples: 1.0,
    anisotropy: 4.0,
    clustered_lamps: false,
    lamp_shadows: 0.0,
    lamp_shadow_rate: 15.0,
    mirrors: 1.0,
    mirror_scale: 0.4,
    mirror_rate: 10.0,
    lighting_step: 10.0,
    lawn_density: 0.5,
    grass: GrassQuality {
        radius: 45.0,
        density: 0.5,
        nearest: 1.0,
    },
    woods_cell: 100.0,
    landscape_shadows: false,
    street_shadows: false,
    character_shadows: false,
    merged_object_shadows: true,
    street_lod: 1,
    hold_still_frames: true,
    ambient_range: 0.0,
    birds: Birds {
        count: 6.0,
        range: 18.0,
    },
    resident_radius: 90.0,
    open_world: OpenWorldQuality {
        stream: 0.7,
        far_cull: 450.0,
        woods_far: 400.0,
        woods_cell: 128.0,
        flowers_far: 120.0,
        tiles: [150.0, 350.0],
        far: 1800.0,
    },
    lean_targets: true,
    contact_shading: false,
    cloud_shadows: false,
    finish_layers: false,
};

const MEDIUM: QualitySettings = QualitySettings {
    shadow_map_size: 2048.0,
    shadow_rate: 30.0,
    msaa_samples: 4.0,
    anisotropy: 8.0,
    clustered_lamps: true,
    lamp_shadows: 2.0,
    lamp_shadow_rate: 15.0,
    mirrors: 1.0,
    mirror_scale: 0.5,
    mirror_rate: 10.0,
    lighting_step: 0.5,
    lawn_density: 1.0,
    grass: GrassQuality {
        radius: 60.0,
        density: 1.0,
        nearest: 0.0,
    },
    woods_cell: 0.0,
    landscape_shadows: true,
    street_shadows: true,
    character_shadows: true,
    merged_object_shadows: false,
    street_lod: 0,
    hold_still_frames: true,
    ambient_range: 40.0,
    birds: Birds {
        count: 24.0,
        range: 35.0,
    },
    resident_radius: 140.0,
    open_world: OPEN_WORLD,
    lean_targets: false,
    contact_shading: true,
    cloud_shadows: true,
    finish_layers: true,
};

const HIGH: QualitySettings = QualitySettings {
    shadow_map_size: 4096.0,
    shadow_rate: 30.0,
    msaa_samples: 4.0,
    anisotropy: 8.0,
    clustered_lamps: true,
    lamp_shadows: 4.0,
    lamp_shadow_rate: 30.0,
    mirrors: 2.0,
    mirror_scale: 0.75,
    mirror_rate: 0.0,
    lighting_step: 0.5,
    lawn_density: 1.0,
    grass: GrassQuality {
        radius: 90.0,
        density: 1.0,
        nearest: 0.0,
    },
    woods_cell: 0.0,
    landscape_shadows: true,
    street_shadows: true,
    character_shadows: true,
    merged_object_shadows: false,
    street_lod: 0,
    hold_still_frames: true,
    ambient_range: 60.0,
    birds: Birds {
        count: 40.0,
        range: 50.0,
    },
    resident_radius: 200.0,
    open_world: OPEN_WORLD,
    lean_targets: false,
    contact_shading: true,
    cloud_shadows: true,
    finish_layers: true,
};

/// `QUALITY[preset]`: the knobs of a preset.
pub fn quality(preset: GraphicsPreset) -> QualitySettings {
    match preset {
        GraphicsPreset::Low => LOW,
        GraphicsPreset::Medium => MEDIUM,
        GraphicsPreset::High => HIGH,
    }
}

/// `isGraphicsPreset` for a string: is it one of the preset names?
pub fn is_graphics_preset(value: &str) -> bool {
    matches!(value, "low" | "medium" | "high")
}

#[cfg(test)]
mod tests {
    use super::*;

    // No TS test file: the table is asserted.
    #[test]
    fn presets_table() {
        let (l, m, h) = (
            quality(GraphicsPreset::Low),
            quality(GraphicsPreset::Medium),
            quality(GraphicsPreset::High),
        );
        assert_eq!(l.shadow_map_size, 1024.0);
        assert_eq!(m.shadow_map_size, 2048.0);
        assert_eq!(h.shadow_map_size, 4096.0);
        assert_eq!(l.msaa_samples, 1.0);
        assert_eq!(l.open_world.far, 1800.0);
        assert_eq!(l.open_world.tiles, [150.0, 350.0]);
        assert_eq!(m.open_world, OPEN_WORLD);
        assert_eq!(h.open_world, OPEN_WORLD);
        assert_eq!(h.mirrors, 2.0);
        assert_eq!(
            h.birds,
            Birds {
                count: 40.0,
                range: 50.0
            }
        );
        assert_eq!(l.street_lod, 1);
        assert!(l.lean_targets && !m.lean_targets);
        assert!(m.finish_layers && !l.finish_layers);
    }

    #[test]
    fn preset_names() {
        assert!(
            is_graphics_preset("low") && is_graphics_preset("medium") && is_graphics_preset("high")
        );
        assert!(!is_graphics_preset("toString") && !is_graphics_preset("ultra"));
    }
}
