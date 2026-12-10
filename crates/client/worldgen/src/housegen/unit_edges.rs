//! The unit-edge model: walls as unit edges, and the tiles things stand on.

use super::*;

/// Walls as unit edges (`h:x:z` along x on line z, `v:x:z` along z on line x).
pub fn unit_edges<'a>(walls: impl IntoIterator<Item = &'a Wall>) -> HashSet<Edge> {
    let mut out = HashSet::new();
    for &[x0, z0, x1, z1] in walls {
        if z0 == z1 {
            let mut x = x0.min(x1);
            while x < x0.max(x1) {
                out.insert(Edge::h(x, z0));
                x += 1.0;
            }
        } else {
            let mut z = z0.min(z1);
            while z < z0.max(z1) {
                out.insert(Edge::v(x0, z));
                z += 1.0;
            }
        }
    }
    out
}

/// The tiles beside (`x`, `z`) and the unit edge between it and each.
pub fn beside_tiles(x: f64, z: f64) -> [(f64, f64, Edge); 4] {
    [
        (x + 1.0, z, Edge::v(x + 1.0, z)),
        (x - 1.0, z, Edge::v(x, z)),
        (x, z + 1.0, Edge::h(x, z + 1.0)),
        (x, z - 1.0, Edge::h(x, z)),
    ]
}

/// The floor tiles walked to from `starts` (`floor`: a tile of the floor; `open`: an edge one walks through).
pub fn walked(
    starts: &[[f64; 2]],
    floor: &dyn Fn(f64, f64) -> bool,
    open: &dyn Fn(Edge) -> bool,
) -> HashSet<Tile> {
    let mut seen: HashSet<Tile> = HashSet::new();
    let mut queue: Vec<[f64; 2]> = Vec::new();
    for &[x, z] in starts {
        if floor(x, z) && seen.insert(key(x, z)) {
            queue.push([x, z]);
        }
    }
    while let Some([x, z]) = queue.pop() {
        for (nx, nz, e) in beside_tiles(x, z) {
            let k = key(nx, nz);
            if seen.contains(&k) || !floor(nx, nz) || !open(e) {
                continue;
            }
            seen.insert(k);
            queue.push([nx, nz]);
        }
    }
    seen
}

/// A thing's footprint as it stands (tiles along x and z: turned a quarter, its width and depth swap).
pub fn thing_size(def: &str, rot: f64, info: &ObjectInfoMap) -> [f64; 2] {
    let [fw, fd] = info.get(def).map_or([1.0, 1.0], |o| o.footprint);
    if rot % 2.0 == 0.0 { [fw, fd] } else { [fd, fw] }
}

/// The tiles a thing takes (its footprint turned).
pub fn thing_tiles(o: &Placement, info: &ObjectInfoMap) -> Vec<Tile> {
    let [w, d] = thing_size(&o.def, o.rot, info);
    tiles_of(o.x, o.z, w, d)
}
