//! A grid of boxes: a port of web/src/render/shared/boxGrid.ts (W0-053).

//! Boxes (x0, z0, x1, z1) bucketed on a square grid, for finding the box a point is in without testing every box: the
//! night's scans of who is up in which house (`PlayCanvasRenderer` `findDarkRooms`, `findTownUp`), every resident
//! against every house before.

use std::collections::HashMap;

/// A box: x0, z0, x1, z1 (m), edges in.
pub type Box = [f64; 4];

pub struct BoxGrid {
    /// Each cell's boxes, by index, in the list's order (keyed by the bits of the cell key, a JS number).
    cells: HashMap<u64, Vec<usize>>,
    cell: f64,
}

impl BoxGrid {
    /// `cell`: the grid's square (m). The TS default is 32.
    pub fn new(boxes: &[Box], cell: f64) -> Self {
        let mut grid = BoxGrid {
            cells: HashMap::new(),
            cell,
        };
        for (i, b) in boxes.iter().enumerate() {
            let mut cx = (b[0] / cell).floor();
            while cx <= (b[2] / cell).floor() {
                let mut cz = (b[1] / cell).floor();
                while cz <= (b[3] / cell).floor() {
                    grid.cells
                        .entry(Self::key(cx, cz).to_bits())
                        .or_default()
                        .push(i);
                    cz += 1.0;
                }
                cx += 1.0;
            }
        }
        grid
    }

    /// The first box in the list's order that holds (`x`, `z`), edges in (as testing them all in order finds), or -1.
    pub fn find(&self, boxes: &[Box], x: f64, z: f64) -> i32 {
        let key = Self::key((x / self.cell).floor(), (z / self.cell).floor());
        let Some(list) = self.cells.get(&key.to_bits()) else {
            return -1;
        };
        for &i in list {
            let b = &boxes[i];
            if x >= b[0] && x <= b[2] && z >= b[1] && z <= b[3] {
                return i as i32;
            }
        }
        -1
    }

    fn key(cx: f64, cz: f64) -> f64 {
        // (Cells from -2^20 to 2^20 each way: a world is a few kilometres.)
        (cx + 1048576.0) * 2097152.0 + (cz + 1048576.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_box_in_order_holding_a_point_edges_in_as_testing_them_all_finds_none_where_none_holds_it()
     {
        let boxes: Vec<Box> = vec![
            [0.0, 0.0, 10.0, 8.0],
            [5.0, 5.0, 70.0, 40.0],
            [64.0, 0.0, 64.0, 64.0],
            [-20.0, -20.0, -1.0, -1.0],
            [30.0, 30.0, 35.0, 36.0],
            [100.0, 100.0, 140.0, 101.0],
        ];
        let grid = BoxGrid::new(&boxes, 32.0);
        let mut seed: f64 = 7.0;
        let mut rand = || {
            seed = (seed * 16807.0) % 2147483647.0;
            (seed / 2147483647.0) * 180.0 - 30.0
        };
        let mut points: Vec<(f64, f64)> = vec![
            (10.0, 8.0),
            (64.0, 64.0),
            (64.0, 10.0),
            (-1.0, -1.0),
            (32.0, 32.0),
            (140.0, 101.0),
            (5.0, 5.0),
        ];
        for _ in 0..2000 {
            let x = rand();
            let z = rand();
            points.push((x, z));
        }
        for (x, z) in points {
            let first = boxes
                .iter()
                .position(|b| x >= b[0] && x <= b[2] && z >= b[1] && z <= b[3])
                .map_or(-1, |i| i as i32);
            assert_eq!(grid.find(&boxes, x, z), first);
        }
    }
}
