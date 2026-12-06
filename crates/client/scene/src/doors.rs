//! Door swing timing: a port of web/src/render/shared/doors.ts (W0-054).

use std::collections::HashSet;

// Doors and gates that swing for residents going through them, engine-neutral (the renderers
// turn the leaves and the resident puts a hand to the handle): whether a resident's way crosses a
// doorway, and how near they are to it.

/// Seconds a door or a gate takes to swing open or shut at speed 1 (quicker as the game runs
/// faster, up to 10x, as walkers' turns are). It starts when the walker's hand could be on it, and
/// it is timed so the leaf is open by the time they are: the lead is `PACE` x the game's rate x
/// `DOOR_SWING`, or `DOOR_HAND` where that is less (a slow walk, where the hand is nearer than the
/// swing needs). At speed 1 that is a hand's reach, and the leaf is open as the walker arrives; the
/// quickest walkers (1.38x: traits and perks) push it the rest of the way through, as a hand on a
/// swinging door does. Open, it waits to shut until nobody walking is within `DOOR_CLEAR` of it (a
/// leaf is 0.83 m long).
pub const DOOR_SWING: f64 = 0.45;
/// The doors and gates opening or falling shut kept for the world's sound between its looks (`doorSounds`).
pub const DOOR_SOUNDS: usize = 16;

/// A leaf moved from `was` to `open` (0 shut; `centre` its doorway's middle, lot rows): one leaving its frame or
/// coming back to it is kept in `heard` for the world's sound (`doorHeard`), at most `DOOR_SOUNDS`.
pub fn door_heard(
    heard: &mut Vec<client_base::render_types::DoorSound>,
    was: f64,
    open: f64,
    centre: [f64; 2],
    gate: bool,
) {
    let opened = was == 0.0 && open > 0.0;
    if (!opened && !(was > 0.0 && open == 0.0)) || heard.len() >= DOOR_SOUNDS {
        return;
    }
    heard.push(client_base::render_types::DoorSound {
        x: centre[0],
        row: centre[1],
        shut: !opened,
        gate,
    });
}
/// How fast residents walk at 1x (m/s; sim-core `WALK_SPEED`, 1.5 m a second).
pub const PACE: f64 = 1.5;
/// The nearest a leaf starts for: a walker's hand reaching it (m).
const DOOR_HAND: f64 = 0.75;
/// The reach the hand comes out over, once the leaf starts (m of the walker's way).
const HAND_FADE: f64 = 0.5;
const DOORWAY: f64 = 0.35;
const DOOR_CLEAR: f64 = 1.1;
/// Floats per resident in `movers`: where they are, where their way is the snapshot's `ahead` on,
/// and which resident they are (their row, for `hand`; only walkers are in it).
pub const MOVER: usize = 5;

/// How far ahead of a doorway a leaf starts to swing, for a game running `rate` times as fast: far
/// enough that the swing (`DOOR_SWING` of the sim's real time) finishes as the walker arrives, and
/// never less than a hand's reach, so a slow walk opens the door at the hand.
pub fn door_lead(rate: f64) -> f64 {
    DOOR_HAND.max(PACE * rate.max(1.0) * DOOR_SWING)
}

/// How far off (m) someone can be and still be going through a doorway (`going_through`), the lead `lead`: past it nobody is.
fn door_reach(lead: f64) -> f64 {
    DOOR_CLEAR.max(lead + 0.5)
}

/// Cells (m) the residents on the move are sorted into (`mover_cells`), at least.
const GATE_CELL: f64 = 8.0;

/// The cells (m) to sort the movers into for a lead `lead` (`mover_cells`): `GATE_CELL`, wider at a speed whose lead reaches further.
pub fn door_cell(lead: f64) -> f64 {
    GATE_CELL.max(door_reach(lead))
}

/// A cell's key (`mover_cells`): the bits of the number the TS uses.
fn cell_key(cx: f64, cz: f64) -> u64 {
    ((cx + 1024.0) * 4096.0 + cz + 1024.0).to_bits()
}

/// The cells `size` m square the `movers` (`MOVER` floats each) are in, into `out`: with `size` at least `door_reach`,
/// anyone a doorway's `going_through` would count is in its cell or one beside it (`anyone_near`).
pub fn mover_cells(movers: &[f64], size: f64, out: &mut HashSet<u64>) {
    out.clear();
    let mut i = 0;
    while i < movers.len() {
        out.insert(cell_key(
            (movers[i] / size).floor(),
            (movers[i + 1] / size).floor(),
        ));
        i += MOVER;
    }
}

/// Whether anyone is in the cell (`mover_cells`, `size` m) of (x, z) or one beside it.
pub fn anyone_near(cells: &HashSet<u64>, size: f64, x: f64, z: f64) -> bool {
    if cells.is_empty() {
        return false;
    }
    let cx = (x / size).floor();
    let cz = (z / size).floor();
    for dz in -1..=1 {
        for dx in -1..=1 {
            if cells.contains(&cell_key(cx + dx as f64, cz + dz as f64)) {
                return true;
            }
        }
    }
    false
}

/// The direction a doorway's wall runs: along x (`H`), along z (`V`), or a diagonal's unit direction (x, z).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Axis {
    H,
    V,
    Diagonal([f64; 2]),
}

/// Whether someone in `movers` (`MOVER` floats each) goes through the 1 m doorway whose middle is
/// `centre`, in a wall or fence along x (`axis` H) or z (V), or a diagonal wall (`axis` its unit
/// direction, x and z): their way crosses it before `lead`
/// metres on, or they're in it. Walking past, or up to it and away, isn't. One that stands `open`
/// also stays so while anyone on the move is still within `DOOR_CLEAR` of it (the leaf would sweep
/// through them shutting). Returns the way they go across (+1 towards +z of an 'h' edge or +x of a
/// 'v' one, or the side (-uz, ux) of a diagonal's direction (ux, uz); -1 the other), 0 for nobody. `hand`: one float a resident, filled with how far out the
/// hand reaches for the handle, 1 as they come to it and 0 further off (the leaf's swing is timed
/// to it; the furthest any doorway they're going through gets).
pub fn going_through(
    movers: &[f64],
    axis: Axis,
    centre: [f64; 2],
    open: bool,
    lead: f64,
    mut hand: Option<&mut [f32]>,
) -> f64 {
    // In the doorway's own terms: `a` along the edge from its middle (direction (ax, az)), `n` across it (nx, nz).
    let (ax, az) = match axis {
        Axis::H => (1.0, 0.0),
        Axis::V => (0.0, 1.0),
        Axis::Diagonal(d) => (d[0], d[1]),
    };
    let (nx, nz) = match axis {
        Axis::H => (0.0, 1.0),
        Axis::V => (1.0, 0.0),
        Axis::Diagonal(d) => (-d[1], d[0]),
    };
    let [cx, cz] = centre;
    // (Further off than `lead` and half the doorway, or than `DOOR_CLEAR`, nobody is going through it.)
    let reach = door_reach(lead);
    let mut way = 0.0;
    let mut i = 0;
    while i < movers.len() {
        let m = &movers[i..];
        i += MOVER;
        let dx = m[0] - cx;
        let dz = m[1] - cz;
        if dx * dx + dz * dz > reach * reach {
            continue;
        }
        let pa = dx * ax + dz * az;
        let pn = dx * nx + dz * nz;
        // Where their way is `lead` m on: along the direction the snapshot gives (its ahead point, which
        // follows the path round corners), never past it.
        let ex = m[2] - cx;
        let ez = m[3] - cz;
        let mut wa = ex * ax + ez * az;
        let mut wn = ex * nx + ez * nz;
        let far = libm::hypot(wa - pa, wn - pn);
        if far > 0.0 {
            let f = (lead / far).min(1.0);
            wa = pa + (wa - pa) * f;
            wn = pn + (wn - pn) * f;
        }
        let here = pa.abs() <= 0.5 && pn.abs() < DOORWAY;
        let across = if here || (open && pa * pa + pn * pn < DOOR_CLEAR * DOOR_CLEAR) {
            if wn >= pn { 1.0 } else { -1.0 }
        } else {
            crosses(pa, pn, wa, wn)
        };
        if across == 0.0 {
            continue;
        }
        if way == 0.0 {
            way = across;
        }
        // (With no hands to fill, the first one through is all that's asked.)
        let Some(hand) = hand.as_deref_mut() else {
            return way;
        };
        let w = hand_at(pn.abs(), lead);
        let who = client_base::js::to_int32(m[4]);
        if let Some(slot) = usize::try_from(who).ok().and_then(|k| hand.get_mut(k))
            && w > f64::from(*slot)
        {
            *slot = w as f32;
        }
    }
    way
}

/// How far out the hand reaches `dist` m short of the doorway: 0 at `lead`, 1 within `HAND_FADE` of it.
fn hand_at(dist: f64, lead: f64) -> f64 {
    let fade = HAND_FADE.min(lead);
    0f64.max(1f64.min((lead - dist) / fade))
}

/// Whether a step from `s` to `e` (along, across) crosses a 1 m doorway at the origin: its way across (±1), or 0.
fn crosses(sa: f64, sn: f64, ea: f64, en: f64) -> f64 {
    if sn * en > 0.0 || sn == en {
        return 0.0;
    }
    if (sa + ((ea - sa) * sn) / (sn - en)).abs() <= 0.5 {
        let d = en - sn;
        if d > 0.0 {
            1.0
        } else if d < 0.0 {
            -1.0
        } else {
            0.0
        }
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::lens::PLAYBACK_RATE;

    /// A leaf leaving its frame or coming back to it is heard; one swinging on, or a full list, is not.
    #[test]
    fn a_leaf_is_heard_as_it_opens_and_as_it_falls_shut() {
        let mut heard = Vec::new();
        door_heard(&mut heard, 0.0, 0.2, [3.0, 4.5], false);
        door_heard(&mut heard, 0.2, 0.6, [3.0, 4.5], false);
        door_heard(&mut heard, 0.3, 0.0, [7.5, 1.0], true);
        door_heard(&mut heard, -1.0, 0.0, [3.0, 4.5], false);
        let got: Vec<_> = heard.iter().map(|d| (d.x, d.row, d.shut, d.gate)).collect();
        assert_eq!(got, [(3.0, 4.5, false, false), (7.5, 1.0, true, true)]);
        for _ in 0..DOOR_SOUNDS {
            door_heard(&mut heard, 0.0, 1.0, [0.0, 0.0], false);
        }
        assert_eq!(heard.len(), DOOR_SOUNDS);
    }

    /// Walkers at (x, z) heading for (wx, wz), as the renderer packs them: where they are, the point `ahead` m on
    /// towards it, their row.
    fn movers(who: &[[f64; 5]]) -> Vec<f64> {
        let mut out = Vec::new();
        for (i, &[x, z, wx, wz, ahead]) in who.iter().enumerate() {
            let len = {
                let l = libm::hypot(wx - x, wz - z);
                if l == 0.0 { 1.0 } else { l }
            };
            out.extend([
                x,
                z,
                x + ((wx - x) / len) * ahead,
                z + ((wz - z) / len) * ahead,
                i as f64,
            ]);
        }
        out
    }

    fn near(a: f64, x: f64, d: i32) -> bool {
        (a - x).abs() < 0.5 * 10f64.powi(-d)
    }

    const DOOR: [f64; 2] = [0.0, 0.0];

    fn gt(m: &[[f64; 5]], axis: Axis, open: bool, lead: f64) -> f64 {
        going_through(&movers(m), axis, DOOR, open, lead, None)
    }

    #[test]
    fn a_hand_reaches_the_leaf() {
        let lead = door_lead(1.0);
        assert!(near(lead, 0.75, 6));
        assert!(lead / PACE >= DOOR_SWING);
        let fast = lead / (PACE * 1.38);
        assert!(fast / DOOR_SWING > 0.75);
    }

    #[test]
    fn at_every_game_speed_the_swing_finishes_before_the_walker_arrives() {
        for s in [1usize, 2, 3, 4] {
            let rate = PLAYBACK_RATE[s];
            let l = door_lead(rate);
            let arrive = l / (PACE * rate);
            let swing = DOOR_SWING / rate.max(1.0).min(10.0);
            assert!(swing <= arrive + 1e-9);
            assert!(near(l, 0.75f64.max(PACE * rate * DOOR_SWING), 6));
        }
    }

    #[test]
    fn the_leaf_swings_for_one_going_through_it_not_for_one_walking_past() {
        let lead = door_lead(1.0);
        assert_eq!(gt(&[[0.0, -0.7, 0.0, 2.0, 1.5]], Axis::H, false, lead), 1.0);
        assert_eq!(
            gt(&[[0.0, 0.7, 0.0, -2.0, 1.5]], Axis::H, false, lead),
            -1.0
        );
        assert_eq!(gt(&[[2.0, -0.7, 2.0, 2.0, 1.5]], Axis::H, false, lead), 0.0);
        assert_eq!(
            gt(&[[0.0, -2.5, 0.0, -1.2, 1.5]], Axis::H, false, lead),
            0.0
        );
        assert_eq!(gt(&[[0.0, -1.4, 0.0, 2.0, 1.5]], Axis::H, false, lead), 0.0);
        assert_eq!(
            gt(
                &[[0.0, -1.4, 0.0, 2.0, 1.5]],
                Axis::H,
                false,
                door_lead(3.0)
            ),
            1.0
        );
    }

    #[test]
    fn the_hand_comes_out_as_the_leaf_starts_and_is_at_the_handle_when_they_are() {
        let lead = door_lead(1.0);
        let mut hand = [0f32; 2];
        let run = |z: f64, hand: &mut [f32; 2]| {
            hand.fill(0.0);
            going_through(
                &movers(&[[0.0, z, 0.0, 2.0, 1.5]]),
                Axis::H,
                DOOR,
                false,
                lead,
                Some(hand),
            );
        };
        run(-2.0, &mut hand);
        assert_eq!(hand[0], 0.0);
        run(-0.74, &mut hand);
        assert!(hand[0] < 0.1);
        run(-0.6, &mut hand);
        assert!(hand[0] > 0.2);
        run(-0.1, &mut hand);
        assert_eq!(hand[0], 1.0);
        run(0.6, &mut hand);
        assert!(hand[0] < 0.5);
    }

    #[test]
    fn a_door_that_stands_open_keeps_clear_of_anyone_still_walking_near_it() {
        let lead = door_lead(1.0);
        assert_ne!(gt(&[[0.0, -0.9, 0.0, -3.0, 1.5]], Axis::H, true, lead), 0.0);
        assert_eq!(gt(&[[0.0, -3.0, 0.0, -5.0, 1.5]], Axis::H, true, lead), 0.0);
    }

    #[test]
    fn a_doorway_in_a_wall_along_z_works_the_same_across_x() {
        let lead = door_lead(1.0);
        assert_eq!(gt(&[[-0.7, 0.0, 2.0, 0.0, 1.5]], Axis::V, false, lead), 1.0);
        assert_eq!(
            gt(&[[0.7, 0.0, -2.0, 0.0, 1.5]], Axis::V, false, lead),
            -1.0
        );
    }

    #[test]
    fn anyone_going_through_a_doorway_at_any_speed_is_in_its_cell_or_one_beside_it() {
        let mut cells = HashSet::new();
        let gate = [40.1, 7.9];
        let mut asked = 0;
        for rate in [1.0, 10.0, 30.0, 60.0] {
            let l = door_lead(rate);
            let size = door_cell(l);
            for k in 0..16 {
                let a = (f64::from(k) / 16.0) * std::f64::consts::PI * 2.0;
                let off = l - 0.2;
                let (x, z) = (gate[0] + libm::sin(a) * off, gate[1] + libm::cos(a) * off);
                let one = movers(&[[x, z, gate[0], gate[1], l + 2.0]]);
                if going_through(&one, Axis::H, gate, false, l, None) == 0.0 {
                    continue;
                }
                mover_cells(&one, size, &mut cells);
                assert!(anyone_near(&cells, size, gate[0], gate[1]));
                asked += 1;
            }
        }
        assert!(asked > 32);
        let lead = door_lead(1.0);
        mover_cells(
            &movers(&[[200.0, 200.0, 201.0, 200.0, 1.0]]),
            door_cell(lead),
            &mut cells,
        );
        assert!(!anyone_near(&cells, door_cell(lead), gate[0], gate[1]));
    }

    #[test]
    fn the_pace_is_how_fast_sim_core_walks_them() {
        // (`rustConst('WALK_SPEED')`: the text between `=` and `;` as sim-core writes it.)
        let src = include_str!("../../../sim-core/src/world/sim.rs");
        let found: Vec<&str> = src
            .lines()
            .filter_map(|l| l.trim_start().split_once("const WALK_SPEED: "))
            .filter_map(|(_, rest)| rest.split_once("= ")?.1.split_once(';'))
            .map(|(v, _)| v.trim())
            .collect();
        assert_eq!(found.len(), 1);
        let walk = found[0].strip_suffix(" / TICKS_PER_SECOND as f32").unwrap();
        assert_eq!(PACE, walk.parse::<f64>().unwrap());
    }

    // not ported: shutDoors (all cases) need HousePlanner (render/shared/house)
}
