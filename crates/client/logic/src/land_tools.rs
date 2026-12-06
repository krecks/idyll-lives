//! Land tool palette logic: a port of web/src/ui/land/landTools.ts (W0-116).

use client_base::js;
use client_base::pmath;
use client_base::render_types::{LandCursor, LandCursorTone};
use client_worldgen::land_brush::{
    Brush, MOUNTAIN_HEIGHT, ToolKind, aim_of, is_point, point_grid, tool_kind,
};

pub use client_worldgen::land_brush::{LandTool, POINT};

/// The palette's groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LandGroup {
    Shape,
    Water,
    Cover,
    Mountains,
}

/// A tool in the palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LandToolInfo {
    pub id: LandTool,
    pub label: &'static str,
    /// What it does, for the hint line when the editor has nothing to say.
    pub does: &'static str,
}

/// A palette group: its id, label and tools.
#[derive(Clone, Copy, Debug)]
pub struct LandGroupInfo {
    pub id: LandGroup,
    pub label: &'static str,
    pub tools: &'static [LandToolInfo],
}

/// What the palette and the cursor tag show.
#[derive(Clone, Debug, PartialEq)]
pub struct LandState {
    pub surveying: bool,
    pub ready: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    /// The land differs from how it was surveyed (it can be reset).
    pub changed: bool,
    pub hint: Option<String>,
    /// A stroke is under way, and what it has cost so far.
    pub stroking: bool,
    pub cost: f64,
    /// The brush would do nothing where the pointer is (built land, or water where it may not go).
    pub refused: bool,
    /// A command is on its way to the simulation.
    pub busy: bool,
}

pub const NO_LAND: LandState = LandState {
    surveying: false,
    ready: false,
    can_undo: false,
    can_redo: false,
    changed: false,
    hint: None,
    stroking: false,
    cost: 0.0,
    refused: false,
    busy: false,
};

const fn tool(id: LandTool, label: &'static str, does: &'static str) -> LandToolInfo {
    LandToolInfo { id, label, does }
}

/// The palette's groups, in order, and their tools.
pub const LAND_GROUPS: [LandGroupInfo; 4] = [
    LandGroupInfo {
        id: LandGroup::Shape,
        label: "Shape",
        tools: &[
            tool(
                LandTool::Raise,
                "Raise",
                "Hold and drag to raise the ground.",
            ),
            tool(
                LandTool::Lower,
                "Lower",
                "Hold and drag to lower the ground.",
            ),
            tool(
                LandTool::Smooth,
                "Smooth",
                "Drag over bumps to even them out.",
            ),
            tool(
                LandTool::Flatten,
                "Flatten",
                "Drag to bring the ground to the height where you pressed.",
            ),
        ],
    },
    LandGroupInfo {
        id: LandGroup::Water,
        label: "Water",
        tools: &[
            tool(
                LandTool::Lake,
                "Lake",
                "Paint a pond or a lake. Start on the sea to push the coast back.",
            ),
            tool(
                LandTool::River,
                "River",
                "Drag a river across the land. It runs downhill, in rapids where the land falls.",
            ),
            tool(LandTool::Dry, "Dry", "Drag over water to fill it in."),
        ],
    },
    LandGroupInfo {
        id: LandGroup::Cover,
        label: "Cover",
        tools: &[
            tool(
                LandTool::Woods,
                "Woods",
                "Paint woods. The trees grow when you let go.",
            ),
            tool(LandTool::Meadow, "Meadow", "Paint meadow and wild flowers."),
            tool(LandTool::Fields, "Fields", "Paint farm fields."),
            tool(
                LandTool::Clear,
                "Clear",
                "Clear woods, meadow or fields back to grass.",
            ),
        ],
    },
    LandGroupInfo {
        id: LandGroup::Mountains,
        label: "Mountains",
        tools: &[
            tool(
                LandTool::Peak,
                "Peak",
                "Click or drag to place a peak. It rises when you let go.",
            ),
            tool(
                LandTool::Range,
                "Range",
                "Drag a line of mountains. They rise when you let go.",
            ),
            tool(
                LandTool::Level,
                "Level",
                "Drag to wear the land down towards its surroundings.",
            ),
        ],
    },
];

/// `toolInfo`: the tool's entry and its group.
pub fn tool_info(t: LandTool) -> (LandToolInfo, LandGroup) {
    for g in LAND_GROUPS.iter() {
        if let Some(info) = g.tools.iter().find(|i| i.id == t) {
            return (*info, g.id);
        }
    }
    unreachable!("every tool is in a group")
}

pub fn group_of(t: LandTool) -> LandGroup {
    tool_info(t).1
}

/// A size range (m across) and, for `SIZES`, a size to begin with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SizeRange {
    pub min: f64,
    pub max: f64,
}

/// A group's range and its size to begin with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroupSize {
    pub min: f64,
    pub max: f64,
    pub start: f64,
}

/// The brush's size (its width across, m) each group allows, and a group's size to begin with: down
/// to one sample for the shape tools, a pond of one sample, one cover cell (`POINT` and under is a
/// point brush).
pub fn sizes(g: LandGroup) -> GroupSize {
    match g {
        LandGroup::Shape => GroupSize {
            min: 1.0,
            max: 120.0,
            start: 30.0,
        },
        LandGroup::Water => GroupSize {
            min: 2.0,
            max: 120.0,
            start: 24.0,
        },
        LandGroup::Cover => GroupSize {
            min: 4.0,
            max: 120.0,
            start: 40.0,
        },
        LandGroup::Mountains => GroupSize {
            min: 60.0,
            max: 400.0,
            start: 180.0,
        },
    }
}

impl GroupSize {
    pub fn range(self) -> SizeRange {
        SizeRange {
            min: self.min,
            max: self.max,
        }
    }
}

/// A river is a line 4 to 30 m wide.
const RIVER_SIZE: SizeRange = SizeRange {
    min: 4.0,
    max: 30.0,
};
/// The mountains' height (m) the slider allows.
pub const HEIGHTS: SizeRange = SizeRange {
    min: 10.0,
    max: 120.0,
};

/// The size range of a tool (m across).
pub fn size_range(t: LandTool) -> SizeRange {
    if t == LandTool::River {
        RIVER_SIZE
    } else {
        sizes(group_of(t)).range()
    }
}

/// The size (whole m across) at slider position `t` (0..1) over `range`, on a log scale: each step
/// along the slider makes the brush the same share bigger, so the small sizes get as much of it as
/// the large ones. `slider_at` is the other way: `size_at(slider_at(size))` is `size` for every whole
/// size in the range.
pub fn size_at(t: f64, range: SizeRange) -> f64 {
    let size = js::round(range.min * pmath::pow(range.max / range.min, t.clamp(0.0, 1.0)));
    size.max(range.min).min(range.max)
}

pub fn slider_at(size: f64, range: SizeRange) -> f64 {
    let s = size.max(range.min).min(range.max);
    if range.max > range.min {
        pmath::log(s / range.min) / pmath::log(range.max / range.min)
    } else {
        0.0
    }
}

/// A size step from the keyboard (`dir` up or down): about a tenth bigger or smaller, and at least a metre, within `range`.
pub fn step_size(size: f64, dir: i32, range: SizeRange) -> f64 {
    let next = if dir > 0 {
        (size + 1.0).max(js::round(size * 1.1))
    } else {
        (size - 1.0).min(js::round(size / 1.1))
    };
    next.max(range.min).min(range.max)
}

/// The size as the palette writes it: "one point" for a point brush, else whole metres ("120 m").
pub fn size_text(size: f64) -> String {
    if size <= POINT {
        "one point".into()
    } else {
        format!("{} m", js::number_to_string(js::round(size)))
    }
}

/// The brush in hand, as the palette sets it: the tool, and each group's size (m across), the strength (0..1), the mountains' height (m).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BrushState {
    pub tool: LandTool,
    /// Shape, water, cover, mountains.
    pub sizes: [f64; 4],
    pub strength: f64,
    pub height: f64,
}

impl BrushState {
    /// `state.sizes[group]`.
    pub fn size_of_group(&self, g: LandGroup) -> f64 {
        self.sizes[g as usize]
    }
}

pub fn start_brush(tool: LandTool) -> BrushState {
    BrushState {
        tool,
        sizes: [
            sizes(LandGroup::Shape).start,
            sizes(LandGroup::Water).start,
            sizes(LandGroup::Cover).start,
            sizes(LandGroup::Mountains).start,
        ],
        strength: 0.5,
        height: MOUNTAIN_HEIGHT,
    }
}

/// The brush's size (m across) for the tool in hand, within the tool's range.
pub fn size_of(state: &BrushState) -> f64 {
    let SizeRange { min, max } = size_range(state.tool);
    state.size_of_group(group_of(state.tool)).max(min).min(max)
}

/// The editor's brush for the state (`radius` half the size).
pub fn brush_of(state: &BrushState) -> Brush {
    let mountain = state.tool == LandTool::Peak || state.tool == LandTool::Range;
    Brush {
        tool: state.tool,
        radius: size_of(state) / 2.0,
        strength: state.strength.clamp(0.0, 1.0),
        height: if mountain { Some(state.height) } else { None },
    }
}

/// Whether the tool has a strength (the cover tools paint or not; the peak and range have a height instead).
pub fn has_strength(t: LandTool) -> bool {
    tool_kind(t) != ToolKind::Cover
        && !matches!(t, LandTool::Dry | LandTool::Peak | LandTool::Range)
}

pub fn has_height(t: LandTool) -> bool {
    t == LandTool::Peak || t == LandTool::Range
}

/// Where the falloff `(1 - (r/R)²)²` is a half: the inner ring of the cursor (within it the brush
/// works at least at half strength, and the cover tools paint).
pub fn inner() -> f64 {
    (1.0 - std::f64::consts::FRAC_1_SQRT_2).sqrt()
}

/// The cursor's tone for the tool, or `bad` where it would do nothing.
pub fn tone_of(t: LandTool, refused: bool) -> LandCursorTone {
    if refused {
        return LandCursorTone::Bad;
    }
    match tool_kind(t) {
        ToolKind::Water => LandCursorTone::Water,
        ToolKind::Cover => LandCursorTone::Cover,
        _ => {
            if matches!(t, LandTool::Lower | LandTool::Level | LandTool::Smooth) {
                LandCursorTone::Down
            } else {
                LandCursorTone::Up
            }
        }
    }
}

/// The cursor for a brush with the pointer at town point (`x`, `z`). A point brush's sits on the
/// grid point it would change (`aim_of`), a ring as wide as that sample (a cover tool's: that cell),
/// with no inner ring: the whole of it works at full strength.
pub fn cursor_of(brush: &Brush, x: f64, z: f64, refused: bool) -> LandCursor {
    let tone = tone_of(brush.tool, refused);
    if !is_point(brush.radius) {
        return LandCursor {
            x,
            z,
            radius: brush.radius,
            inner: brush.radius * inner(),
            tone,
        };
    }
    let [px, pz] = aim_of(brush, x, z);
    LandCursor {
        x: px,
        z: pz,
        radius: point_grid(brush.tool).unit / 2.0,
        inner: 0.0,
        tone,
    }
}

/// Whole dollars ($1,234).
fn dollars(n: f64) -> String {
    format!("${}", js::group_en_us(js::round(n)))
}

/// What the cursor tag says of a stroke's cost: free in Creative; the price (or the refund) in
/// Living, and how much short where the funds don't reach. `money` writes an amount (the HUD's;
/// None for whole dollars).
pub fn cost_label(
    cost: f64,
    creative: bool,
    funds: f64,
    money: Option<&dyn Fn(f64) -> String>,
) -> (String, bool) {
    let money = |a: f64| match money {
        Some(f) => f(a),
        None => dollars(a),
    };
    if creative {
        return ("Free".into(), false);
    }
    if cost < 0.0 {
        return (format!("{} back", money(-cost)), false);
    }
    if cost > funds {
        return (format!("{} short", money(cost - funds)), true);
    }
    (money(cost), false)
}

/// Whether a stroke costing `cost` so far should stop: in Living, once `ahead` more stamps at its
/// average so far (`stamps` of them) would take it past the funds (a frame may stamp a few times).
/// `ahead` is 1 in the TypeScript when not given.
pub fn stops_at_funds(cost: f64, stamps: f64, funds: f64, creative: bool, ahead: f64) -> bool {
    if creative || cost <= 0.0 {
        return false;
    }
    let each = if stamps > 0.0 { cost / stamps } else { 0.0 };
    cost + each * ahead > funds
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_worldgen::land_brush::falloff;

    fn br(tool: LandTool, radius: f64) -> Brush {
        Brush {
            tool,
            radius,
            strength: 1.0,
            height: None,
        }
    }
    fn close(a: f64, b: f64, d: f64) {
        assert!((a - b).abs() < 0.5 * d, "{a} vs {b}");
    }
    fn ranges() -> Vec<SizeRange> {
        vec![
            sizes(LandGroup::Shape).range(),
            sizes(LandGroup::Water).range(),
            sizes(LandGroup::Cover).range(),
            sizes(LandGroup::Mountains).range(),
            size_range(LandTool::River),
        ]
    }

    #[test]
    fn every_tool_is_in_one_group() {
        let mut tools: Vec<&str> = LAND_GROUPS
            .iter()
            .flat_map(|g| g.tools.iter().map(|t| t.id.name()))
            .collect();
        let n = tools.len();
        tools.sort();
        tools.dedup();
        assert_eq!(tools.len(), n);
        assert_eq!(
            tools,
            [
                "clear", "dry", "fields", "flatten", "lake", "level", "lower", "meadow", "peak",
                "raise", "range", "river", "smooth", "woods"
            ]
        );
        let ids: Vec<LandGroup> = LAND_GROUPS.iter().map(|g| g.id).collect();
        assert_eq!(
            ids,
            [
                LandGroup::Shape,
                LandGroup::Water,
                LandGroup::Cover,
                LandGroup::Mountains
            ]
        );
        assert_eq!(tool_info(LandTool::Lake).1, LandGroup::Water);
        assert_eq!(tool_info(LandTool::Level).1, LandGroup::Mountains);
    }

    #[test]
    fn each_group_keeps_its_own_size() {
        let mut b = start_brush(LandTool::Raise);
        assert_eq!(size_of(&b), sizes(LandGroup::Shape).start);
        b.sizes[LandGroup::Shape as usize] = 50.0;
        assert_eq!(
            brush_of(&b),
            Brush {
                tool: LandTool::Raise,
                radius: 25.0,
                strength: 0.5,
                height: None
            }
        );
        b.tool = LandTool::Peak;
        assert_eq!(size_of(&b), sizes(LandGroup::Mountains).start);
        assert_eq!(
            brush_of(&b),
            Brush {
                tool: LandTool::Peak,
                radius: sizes(LandGroup::Mountains).start / 2.0,
                strength: 0.5,
                height: Some(b.height)
            }
        );
        b.tool = LandTool::Lower;
        assert_eq!(size_of(&b), 50.0);
    }

    #[test]
    fn the_ranges() {
        let r = |t| size_range(t);
        let got: Vec<(f64, f64)> = [
            LandTool::Raise,
            LandTool::Lake,
            LandTool::Woods,
            LandTool::Peak,
            LandTool::River,
        ]
        .iter()
        .map(|&t| (r(t).min, r(t).max))
        .collect();
        assert_eq!(
            got,
            [
                (1.0, 120.0),
                (2.0, 120.0),
                (4.0, 120.0),
                (60.0, 400.0),
                (4.0, 30.0)
            ]
        );
    }

    #[test]
    fn a_river_is_4_to_30_m_wide() {
        let b = start_brush(LandTool::River);
        let with = |tool, g: LandGroup, v: f64| {
            let mut s = b;
            s.tool = tool;
            s.sizes[g as usize] = v;
            s
        };
        assert_eq!(
            size_of(&with(LandTool::River, LandGroup::Water, 120.0)),
            30.0
        );
        assert_eq!(size_of(&with(LandTool::River, LandGroup::Water, 2.0)), 4.0);
        assert_eq!(size_of(&with(LandTool::Lake, LandGroup::Water, 2.0)), 2.0);
        assert_eq!(size_of(&with(LandTool::Raise, LandGroup::Shape, 0.2)), 1.0);
        assert_eq!(
            size_of(&with(LandTool::Lake, LandGroup::Water, 120.0)),
            120.0
        );
        assert_eq!(
            size_of(&with(LandTool::Woods, LandGroup::Cover, 1000.0)),
            sizes(LandGroup::Cover).max
        );
        let mut s = b;
        s.strength = 3.0;
        assert_eq!(brush_of(&s).strength, 1.0);
    }

    #[test]
    fn strength_and_height() {
        use LandTool::*;
        assert!(
            [Raise, Lower, Smooth, Flatten, Lake, River, Level]
                .iter()
                .all(|&t| has_strength(t))
        );
        assert!(
            ![Dry, Woods, Meadow, Fields, Clear, Peak, Range]
                .iter()
                .any(|&t| has_strength(t))
        );
        assert!(has_height(Peak) && has_height(Range) && !has_height(Level));
    }

    #[test]
    fn the_cursor() {
        close(falloff(inner() * 10.0, 10.0), 0.5, 1e-6);
        assert_eq!(
            cursor_of(&br(LandTool::Woods, 20.0), 5.0, 6.0, false),
            LandCursor {
                x: 5.0,
                z: 6.0,
                radius: 20.0,
                inner: 20.0 * inner(),
                tone: LandCursorTone::Cover
            }
        );
        assert_eq!(tone_of(LandTool::Raise, false), LandCursorTone::Up);
        assert_eq!(tone_of(LandTool::Lower, false), LandCursorTone::Down);
        assert_eq!(tone_of(LandTool::River, false), LandCursorTone::Water);
        assert_eq!(tone_of(LandTool::Dry, false), LandCursorTone::Water);
        assert_eq!(tone_of(LandTool::Peak, false), LandCursorTone::Up);
        assert_eq!(tone_of(LandTool::Raise, true), LandCursorTone::Bad);
    }

    #[test]
    fn the_size_slider_is_on_a_log_scale() {
        for range in ranges() {
            assert_eq!(size_at(0.0, range), range.min);
            assert_eq!(size_at(1.0, range), range.max);
            assert_eq!(
                size_at(0.5, range),
                js::round((range.min * range.max).sqrt())
            );
            let mut size = range.min;
            while size <= range.max {
                let t = slider_at(size, range);
                assert!((0.0..=1.0).contains(&t));
                assert_eq!(size_at(t, range), size);
                assert_eq!(size_at(js::round(t * 1000.0) / 1000.0, range), size);
                size += 1.0;
            }
            let mut t = 0.0;
            while t <= 1.0 {
                let lim = pmath::log((range.min + 0.5) / range.min)
                    / pmath::log(range.max / range.min)
                    + 1e-9;
                assert!((slider_at(size_at(t, range), range) - t).abs() <= lim);
                t += 0.01;
            }
        }
        assert_eq!(size_at(0.5, sizes(LandGroup::Shape).range()), 11.0);
    }

    #[test]
    fn the_size_is_written_in_words() {
        assert_eq!(POINT, 4.0);
        assert_eq!(
            [1.0, 2.0, 4.0].map(size_text),
            ["one point", "one point", "one point"]
        );
        assert_eq!([5.0, 30.0, 120.0].map(size_text), ["5 m", "30 m", "120 m"]);
    }

    #[test]
    fn the_keyboards_steps() {
        let s = sizes(LandGroup::Shape).range();
        assert_eq!(step_size(1.0, 1, s), 2.0);
        assert_eq!(step_size(2.0, -1, s), 1.0);
        assert_eq!(step_size(1.0, -1, s), 1.0);
        assert_eq!(step_size(50.0, 1, s), 55.0);
        assert_eq!(step_size(55.0, -1, s), 50.0);
        assert_eq!(step_size(118.0, 1, s), 120.0);
        let (mut size, mut n) = (1.0, 0);
        while size < 120.0 {
            size = step_size(size, 1, s);
            n += 1;
        }
        assert!(n < 60);
    }

    #[test]
    fn a_point_brushs_cursor() {
        let c = |tool, r, x, z, bad| cursor_of(&br(tool, r), x, z, bad);
        assert_eq!(
            c(LandTool::Raise, 0.5, 10.9, 13.2, false),
            LandCursor {
                x: 10.0,
                z: 14.0,
                radius: 1.0,
                inner: 0.0,
                tone: LandCursorTone::Up
            }
        );
        assert_eq!(
            c(LandTool::Lake, 1.0, 3.1, 2.9, true),
            LandCursor {
                x: 4.0,
                z: 2.0,
                radius: 1.0,
                inner: 0.0,
                tone: LandCursorTone::Bad
            }
        );
        assert_eq!(
            c(LandTool::Woods, 2.0, 7.9, 8.1, false),
            LandCursor {
                x: 6.0,
                z: 10.0,
                radius: 2.0,
                inner: 0.0,
                tone: LandCursorTone::Cover
            }
        );
        assert_eq!(c(LandTool::Raise, 2.5, 10.9, 13.2, false).x, 10.9);
    }

    #[test]
    fn what_a_stroke_costs() {
        let money = |n: f64| format!("${}", js::group_en_us(n));
        let m: Option<&dyn Fn(f64) -> String> = Some(&money);
        assert_eq!(
            cost_label(5000.0, true, 0.0, m),
            ("Free".to_string(), false)
        );
        assert_eq!(
            cost_label(1234.0, false, 5000.0, m),
            ("$1,234".to_string(), false)
        );
        assert_eq!(
            cost_label(6000.0, false, 5000.0, m),
            ("$1,000 short".to_string(), true)
        );
        assert_eq!(
            cost_label(-300.0, false, 0.0, m),
            ("$300 back".to_string(), false)
        );
        assert_eq!(cost_label(0.0, false, 0.0, m), ("$0".to_string(), false));
        assert_eq!(cost_label(1234.4, false, 5000.0, None).0, "$1,234");
    }

    #[test]
    fn a_stroke_stops_at_the_funds() {
        assert!(!stops_at_funds(900.0, 9.0, 1000.0, false, 1.0));
        assert!(stops_at_funds(950.0, 9.0, 1000.0, false, 1.0));
        assert!(!stops_at_funds(950.0, 9.0, 1000.0, true, 1.0));
        assert!(!stops_at_funds(0.0, 0.0, 0.0, false, 1.0));
        assert!(!stops_at_funds(800.0, 8.0, 1000.0, false, 1.0));
        assert!(stops_at_funds(800.0, 8.0, 1000.0, false, 4.0));
    }
}
