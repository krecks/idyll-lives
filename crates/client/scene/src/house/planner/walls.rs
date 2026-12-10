//! An indoor wall face's tone: darker at the foot and into the corners, varied across.

use super::*;

/// An indoor wall face's tone at height `y`, `corner` m from the room's nearest corner, at (`wx`, `wz`).
pub(super) fn wall_tone(y: f64, corner: f64, wx: f64, wz: f64) -> V3 {
    let l = &*HOUSE_LOOK;
    let foot = 1.0 - smoothstep(0.0, l.wall_foot_reach, y);
    let into = 1.0 - smoothstep(0.0, l.wall_corner_reach, corner);
    let vary =
        (value_noise(wx / 2.3 + y / 1.9, wz / 2.3 - y / 1.9, 613.0, 0.0) - 0.5) * 2.0 * l.wall_vary;
    tone_tint(
        (1.0 - l.wall_foot * foot) * (1.0 - l.wall_corner * into) * (1.0 - l.wall_vary + vary),
        0.0,
    )
}

/// A wall face `a0`..`a1` along, `y0`..`y1` high, toned by `tone` at its vertices (rows up the wall, two columns where
/// a corner is near); `cut`: its ends cut across at 45° (an eased outside corner).
pub(super) fn toned_face(
    g: &mut Geo,
    p: &dyn Fn(f64, f64) -> V3,
    a0: f64,
    a1: f64,
    y0: f64,
    y1: f64,
    n: V3,
    tone: &dyn Fn(f64, f64) -> V3,
    split: bool,
    uv: Option<&dyn Fn(V3) -> [f64; 2]>,
    cut: [f64; 2],
) {
    let mut ys = vec![y0];
    ys.extend(
        [WALL_STUB, 0.8, 1.4]
            .into_iter()
            .filter(|y| *y > y0 + 0.01 && *y < y1 - 0.01),
    );
    ys.push(y1);
    let [c0, c1] = cut;
    let r#as = if split && a1 - a0 > 0.3 {
        vec![a0 + c0, (a0 + a1) / 2.0, a1 - c1]
    } else {
        vec![a0 + c0, a1 - c1]
    };
    let o = p(0.0, 0.0);
    let unit = p(1.0, 0.0);
    let along = [unit[0] - o[0], unit[1] - o[1], unit[2] - o[2]];
    let uvs = |pts: &[V3]| uv.map(|f| pts.iter().map(|q| f(*q)).collect::<Vec<_>>());
    for j in 0..ys.len() - 1 {
        for i in 0..r#as.len() - 1 {
            let c = [
                (r#as[i], ys[j]),
                (r#as[i + 1], ys[j]),
                (r#as[i + 1], ys[j + 1]),
                (r#as[i], ys[j + 1]),
            ];
            let pts: Vec<V3> = c.iter().map(|(a, y)| p(*a, *y)).collect();
            let tints: Vec<V3> = c.iter().map(|(a, y)| tone(*a, *y)).collect();
            g.poly(&pts, n, uvs(&pts).as_deref(), None, Some(&tints));
        }
        for (k, end, s) in [(c0, a0, 1.0), (c1, a1, -1.0)] {
            if k == 0.0 {
                continue;
            }
            let mid = |y: f64| -> V3 {
                let q = p(end + (s * k) / 2.0, y);
                [q[0] - (n[0] * k) / 2.0, q[1], q[2] - (n[2] * k) / 2.0]
            };
            let pts = [
                p(end + s * k, ys[j]),
                mid(ys[j]),
                mid(ys[j + 1]),
                p(end + s * k, ys[j + 1]),
            ];
            let m = [
                (n[0] - s * along[0]) * SQRT1_2,
                0.0,
                (n[2] - s * along[2]) * SQRT1_2,
            ];
            let tints: Vec<V3> = [ys[j], ys[j], ys[j + 1], ys[j + 1]]
                .iter()
                .map(|y| tone(end, *y))
                .collect();
            g.poly(&pts, m, uvs(&pts).as_deref(), None, Some(&tints));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::wall_tone;

    #[test]
    fn a_wall_is_darker_at_its_foot_and_in_a_corner_than_high_in_the_open() {
        let open = wall_tone(2.0, 10.0, 0.0, 0.0)[1];
        assert!(wall_tone(0.0, 10.0, 0.0, 0.0)[1] < open);
        assert!(wall_tone(2.0, 0.0, 0.0, 0.0)[1] < open);
    }
}
