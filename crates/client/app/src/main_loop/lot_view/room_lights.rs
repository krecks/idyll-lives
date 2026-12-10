//! A lot's interior lights as placed, the storeys they are shown for and the glow they give the contents.

use super::*;

/// The lot's interior lights as placed (`lamps::place_lights`, ground storey) and the rooms they keep to.
pub(super) struct LotLamps {
    pub(super) lights: Vec<RoomLight>,
    pub(super) rooms: LampRooms,
    /// The storey in view's rooms without windows (`house::dark`): their lights on by day too.
    pub(super) dimmed: HashSet<u32>,
}

impl LotLamps {
    /// No lights (the gallery's models).
    pub(super) fn none() -> LotLamps {
        LotLamps {
            lights: Vec::new(),
            rooms: LampRooms::default(),
            dimmed: HashSet::new(),
        }
    }
}

/// The lamps between frames: where they stand, their fades, the switched-off set and what was last sent up.
pub(super) struct LampState {
    pub(super) placed: LotLamps,
    /// `placed.lights` in the order the interior lights take them (`lamps::assign`).
    pub(super) order: Vec<RoomLight>,
    pub(super) levels: Levels,
    /// The time of day's lamp level and exposure, the preset's many lamps, `nolamps`, when last worked out.
    pub(super) night: Option<(f64, f64, bool, bool)>,
    /// Something to send up (the placement, a fade, the lamps switched).
    pub(super) dirty: bool,
    pub(super) last: f64,
    /// The rooms where everyone is asleep, and those with someone awake, as of the newest snapshot (`rooms_seen`).
    pub(super) dark: HashSet<u32>,
    pub(super) awake: HashSet<u32>,
    /// When who is up in the neighbours' houses was last looked for, and their boxes bucketed (`BoxGrid`).
    pub(super) neighbours_at: f64,
    /// What `dark` and `awake` were worked out from: the newest snapshot's step, the one shown (its buffer), the world.
    pub(super) seen_of: Option<(f64, usize, usize, Rc<World>)>,
    pub(super) houses: Option<(
        Vec<client_scene::box_grid::Box>,
        client_scene::box_grid::BoxGrid,
    )>,
}

/// The lot's storeys as the lamps' shadows read them (`LampView`), seen from the play camera (never the town view).
pub(super) struct Storeys(pub(super) PlotView);

impl ShadowView for Storeys {
    fn storey(&self) -> i32 {
        self.0.storey as i32
    }
    fn storey_of(&self, z: f64) -> i32 {
        storey_of_row(&self.0.layout, z) as i32
    }
    fn row_of(&self, k: i32) -> f64 {
        storey_row(&self.0.layout, f64::from(k))
    }
    fn whole(&self) -> bool {
        false
    }
}

/// The storey a placed light is on (`lot_lamps` lifts each to its storey's height).
pub(super) fn light_storey(l: &RoomLight) -> f64 {
    (l.y / WALL_HEIGHT).floor()
}

/// The storeys shown with `storey` in view, from the lowest: the basement alone, or the
/// ground up to it.
pub(super) fn shown_storeys(storey: f64) -> Vec<f64> {
    if storey < 0.0 {
        vec![storey]
    } else {
        (0..=storey as u32).map(f64::from).collect()
    }
}

/// The lot's shades, screens and fires glow with the lamps (`LotContents.applyGlow`); no window glow or pools yet.
pub(super) struct LotGlows<'a>(pub(super) Option<&'a mut Contents>);

/// The lamps' light as the things' glows read it.
struct Glowing<'a, 'b>(&'a GlowLight<'b>);

impl client_scene::objects::GlowLight for Glowing<'_, '_> {
    fn level(&self) -> f64 {
        self.0.level
    }
    fn dark(&self) -> f64 {
        self.0.dark
    }
    fn lamp_on(&self, id: f64) -> f64 {
        self.0.lamp_on(id as u32)
    }
    fn room_on(&self, room: u16) -> f64 {
        self.0.room_on(u32::from(room))
    }
    fn dimmed(&self, room: u16) -> bool {
        self.0.dimmed(u32::from(room))
    }
}

impl LampHooks for LotGlows<'_> {
    fn set_window_glow(&mut self, _: &HashMap<u32, f64>) -> bool {
        false
    }
    fn apply_glow(&mut self, light: &GlowLight) -> bool {
        self.0
            .as_mut()
            .is_some_and(|c| c.objects.apply_glow(&Glowing(light)))
    }
    fn pools(&mut self) -> bool {
        false
    }
}

/// The rooms of `plot` on the storeys shown with `storey` in view: rooms by day take their
/// share of the sky, and each lamp keeps to its room.
pub(super) fn lot_rooms(
    world: &World,
    plot: [f64; 4],
    storey: f64,
) -> client_render::rooms::RoomMask {
    let tile = |v: f64| v.max(0.0) as u32;
    let layout = plot_view(world, plot, storey).layout;
    let shown = shown_storeys(storey);
    let rows: Vec<u32> = (shown.iter())
        .map(|&k| tile(storey_row(&layout, k)))
        .collect();
    let diagonals = world.diagonals.as_deref().map_or(&[][..], |d| &d[..]);
    mark_rooms(
        (tile(world.width), tile(world.depth)),
        &world.rooms,
        diagonals,
        plot.map(tile),
        shown[0] as i32,
        &rows,
    )
    .0
}

/// Where the ground is dug away with `storey` in view: with the basement in view over the pit
/// (`house::PIT_MARGIN` past the plot); from the ground up over the flights of stairs down (their stairwells open onto
/// it); else nowhere (also in a world without basements).
pub(super) fn dig_rect(
    world: &World,
    plot: [f64; 4],
    storey: f64,
    content: Option<&Content>,
) -> Option<[f32; 4]> {
    world.basement?;
    let rects = if storey < 0.0 {
        let m = house::PIT_MARGIN;
        vec![[
            plot[0] - m,
            plot[1] - m,
            plot[2] + 2.0 * m,
            plot[3] + 2.0 * m,
        ]]
    } else {
        house::stairs_down(world, content?, plot)
    };
    let corner = |f: fn(f64, f64) -> f64, i: usize, far: bool| {
        (rects.iter())
            .map(|r| r[i] + if far { r[i + 2] } else { 0.0 })
            .reduce(f)
    };
    Some(
        [
            corner(f64::min, 0, false)?,
            corner(f64::min, 1, false)?,
            corner(f64::max, 0, true)?,
            corner(f64::max, 1, true)?,
        ]
        .map(|v| v as f32),
    )
}

/// The lights of the home `plot` on the storeys shown with `storey` in view, each at its storey's height over the
/// ground's rows, and the rooms they keep to. No lamp
/// in a `closed` part (under its lid).
pub(super) fn lot_lamps(
    world: &World,
    [x, z, w, d]: [f64; 4],
    storey: f64,
    content: &Content,
    closed: &[client_scene::flat_lids::ClosedPart],
) -> LotLamps {
    let layout = StoreyLayout {
        depth: world.depth,
        storey_depth: world.storey_depth,
        storeys: world.storeys,
        basement: world.basement,
    };
    let (width, depth) = (world.width as u32, world.depth as u32);
    let shown = shown_storeys(storey);
    let rows: Vec<f64> = shown.iter().map(|&k| storey_row(&layout, k)).collect();
    let diagonals = world.diagonals.as_deref().map_or(&[][..], Vec::as_slice);
    let in_view = |tx: f64, tz: f64| {
        let k = storey_of_row(&layout, tz);
        let row = tz - storey_row(&layout, k);
        storey_shown(k, storey) && tx >= x && tx < x + w && row >= z && row < z + d
    };
    let mut tiles = lamps::RoomTiles::new();
    for row in &rows {
        let rect = [x, z + row, x + w, z + row + d].map(|v| v.max(0.0) as u32);
        tiles.extend(lamps::room_tiles(
            width,
            &world.rooms,
            diagonals,
            rect,
            |tx, tz| in_view(f64::from(tx), f64::from(tz)),
        ));
    }
    let room_at = |tx: f64, tz: f64| {
        let (tx, tz) = (tx as u32, tz as u32);
        if tx < width && tz < depth {
            world
                .rooms
                .get((tz * width + tx) as usize)
                .copied()
                .unwrap_or(0)
        } else {
            0
        }
    };
    // (A closed part's lamps are left out under its lid; its rooms keep their fill.)
    let mut lights = lamps::place_lights(
        world.objects.iter().map(|o| o.as_ref()),
        room_at,
        |tx, tz| {
            let k = storey_of_row(&layout, tz);
            in_view(tx, tz)
                && !client_scene::flat_lids::in_closed(
                    closed,
                    tx + 0.5,
                    tz - storey_row(&layout, k) + 0.5,
                    k,
                )
        },
        &tiles,
        |def| content.object(def).and_then(|d| d.light.as_ref()),
    );
    // (Lot rows to the picture's: a storey's rows lie over the ground's, a storey's height up.)
    for l in &mut lights {
        let k = storey_of_row(&layout, l.z);
        l.z -= storey_row(&layout, k);
        l.y += k * WALL_HEIGHT;
    }
    let rooms = LampRooms::mark(
        (width, depth),
        &world.rooms,
        diagonals,
        [x, z, w, d].map(|v| v.max(0.0) as u32),
        shown[0] as i32,
        &rows.iter().map(|r| *r as u32).collect::<Vec<_>>(),
    );
    let dimmed = house::dark(world, [x, z, w, d], storey).0;
    LotLamps {
        lights,
        rooms,
        dimmed,
    }
}
