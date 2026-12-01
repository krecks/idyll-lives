//! Garage placement and fit: a port of web/src/game/garage.ts (W0-045).

/// A garage's depth (m) between its wall lines (`render/shared/cars.ts`).
pub const GARAGE_DEPTH: f64 = 5.4;
/// A garage's least width between its wall lines (m): 3 m inside, a single garage's (its door 2.4 m).
#[allow(clippy::approx_constant)] // 3.14 m, not pi
pub const GARAGE_WIDTH: f64 = 3.14;

/// The tiles a garage placed freely takes up: across its door, and deep.
pub const GARAGE_TILES: [f64; 2] = [4.0, 6.0];
/// Half a garage's wall (m), outside its centre lines (sim-core `GARAGE_WALL_HALF`).
const WALL_HALF: f64 = 0.07;

/// A garage to build: its walls' centre lines and the way its door faces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GaragePlan {
    pub x0: f64,
    pub z0: f64,
    pub x1: f64,
    pub z1: f64,
    pub rot: f64,
}

/// A rectangle on the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
}

/// The garage facing `rot` whose tiles' middle is nearest (cx, cz), its walls in the middle of its tiles.
pub fn free_garage(cx: f64, cz: f64, rot: f64) -> GaragePlan {
    let along = rot % 2.0 == 0.0;
    let (w, d) = if along {
        (GARAGE_TILES[0], GARAGE_TILES[1])
    } else {
        (GARAGE_TILES[1], GARAGE_TILES[0])
    };
    let (gw, gd) = if along {
        (GARAGE_WIDTH, GARAGE_DEPTH)
    } else {
        (GARAGE_DEPTH, GARAGE_WIDTH)
    };
    let x = (cx - w / 2.0 + 0.5).floor();
    let z = (cz - d / 2.0 + 0.5).floor();
    let x0 = x + (w - gw) / 2.0;
    let z0 = z + (d - gd) / 2.0;
    GaragePlan {
        x0,
        z0,
        x1: x0 + gw,
        z1: z0 + gd,
        rot,
    }
}

/// The tiles a garage's walls touch (beyond a sliver), as the simulation counts them.
pub fn garage_tiles(g: &GaragePlan) -> Vec<(i32, i32)> {
    let lo = |v: f64| (v - WALL_HALF + 0.02).floor() as i32;
    let hi = |v: f64| (v + WALL_HALF - 0.02).ceil() as i32;
    let mut out = Vec::new();
    for z in lo(g.z0)..hi(g.z1) {
        for x in lo(g.x0)..hi(g.x1) {
            out.push((x, z));
        }
    }
    out
}

/// Whether a point is on a garage (within its walls).
pub fn on_garage(g: &GaragePlan, x: f64, z: f64) -> bool {
    x >= g.x0 - WALL_HALF && x <= g.x1 + WALL_HALF && z >= g.z0 - WALL_HALF && z <= g.z1 + WALL_HALF
}

/// An edge kind of `GarageSite::walled`: `H` along x at line z, `V` along z at line x, `D` a diagonal across tile (x, z).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WallAxis {
    H,
    V,
    D,
}

/// An edge kind of `edge_in_garage`: `H`, `V`, or a door/window diagonal (`Dp`, `Dn`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeAxis {
    H,
    V,
    Dp,
    Dn,
}

/// What a garage on the home lot has to keep clear of (the lot as the view has it).
pub struct GarageSite {
    /// The home plot (its ground rows).
    pub plot: Rect,
    /// The home has a garage already.
    pub has_garage: bool,
    /// Whether a tile is indoors (in a room).
    pub indoors: Box<dyn Fn(i32, i32) -> bool>,
    /// Whether a wall or a fence stands on an edge (`H`: along x at line z; `V`: along z at line x), or a diagonal (`D`) across tile (x, z).
    pub walled: Box<dyn Fn(WallAxis, i32, i32) -> bool>,
    /// The name (lower case) of what stands on a tile, if anything does.
    pub thing_at: Box<dyn Fn(i32, i32) -> Option<String>>,
    /// The driveway, where the car parks (None: none).
    pub drive: Option<Rect>,
    /// Whether the household can pay for it.
    pub affords: bool,
}

fn across(lo: f64, hi: f64, a: f64, b: f64) -> bool {
    const EPS: f64 = 0.01;
    hi > a + EPS && lo < b - EPS
}

/// Whether a wall, a fence or a diagonal stands in garage `g` (its walls' thickness, and the wall's,
/// counted), as the simulation has it: one along its outline a little way off is no matter (a garage
/// beside the house, as the town builds them).
fn walled_in(g: &GaragePlan, site: &GarageSite) -> bool {
    let t = WALL_HALF;
    let (a0, b0, a1, b1) = (g.x0 - t, g.z0 - t, g.x1 + t, g.z1 + t);
    let (x0, z0, x1, z1) = (
        a0.floor() as i32,
        b0.floor() as i32,
        a1.ceil() as i32,
        b1.ceil() as i32,
    );
    for z in z0..=z1 {
        for x in x0..x1 {
            let (xf, zf) = (x as f64, z as f64);
            if (site.walled)(WallAxis::H, x, z)
                && across(zf - t, zf + t, b0, b1)
                && across(xf, xf + 1.0, a0, a1)
            {
                return true;
            }
        }
    }
    for z in z0..z1 {
        for x in x0..=x1 {
            let (xf, zf) = (x as f64, z as f64);
            if (site.walled)(WallAxis::V, x, z)
                && across(xf - t, xf + t, a0, a1)
                && across(zf, zf + 1.0, b0, b1)
            {
                return true;
            }
        }
    }
    garage_tiles(g)
        .iter()
        .any(|&(x, z)| (site.walled)(WallAxis::D, x, z))
}

/// Whether a wall, a fence, a door or a window on edge (`axis`, x, z) would stand in garage `g` (Build mode keeps them out: sim-core `garage_across`).
pub fn edge_in_garage(g: &GaragePlan, axis: EdgeAxis, x: f64, z: f64) -> bool {
    let t = WALL_HALF;
    let (a0, b0, a1, b1) = (g.x0 - t, g.z0 - t, g.x1 + t, g.z1 + t);
    match axis {
        EdgeAxis::H => across(z - t, z + t, b0, b1) && across(x, x + 1.0, a0, a1),
        EdgeAxis::V => across(x - t, x + t, a0, a1) && across(z, z + 1.0, b0, b1),
        _ => across(x, x + 1.0, a0, a1) && across(z, z + 1.0, b0, b1),
    }
}

/// Whether garage `g` can go on the home lot (`site`): `Ok(())`, or why not (a short hint).
pub fn garage_fits(g: &GaragePlan, site: &GarageSite) -> Result<(), String> {
    if site.has_garage {
        return Err("Your home has a garage already".to_string());
    }
    let p = site.plot;
    let (a0, b0, a1, b1) = (
        g.x0 - WALL_HALF,
        g.z0 - WALL_HALF,
        g.x1 + WALL_HALF,
        g.z1 + WALL_HALF,
    );
    if a0 < p.x - 0.01 || b0 < p.z - 0.01 || a1 > p.x + p.w + 0.01 || b1 > p.z + p.d + 0.01 {
        return Err("Has to go on your lot".to_string());
    }
    let tiles = garage_tiles(g);
    if tiles.iter().any(|&(x, z)| (site.indoors)(x, z)) {
        return Err("Goes outdoors, not in a room".to_string());
    }
    if walled_in(g, site) {
        return Err("A wall or a fence is in the way".to_string());
    }
    for &(x, z) in &tiles {
        if let Some(thing) = (site.thing_at)(x, z).filter(|t| !t.is_empty()) {
            return Err(format!("The {thing} is in the way"));
        }
    }
    // (Its door may stand just on the driveway's end, where the town builds them.)
    if let Some(d) = site.drive {
        let m = 0.1;
        if a0 + m < d.x + d.w && a1 - m > d.x && b0 + m < d.z + d.d && b1 - m > d.z {
            return Err("That's where the car parks".to_string());
        }
    }
    if !site.affords {
        return Err("Not enough money".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, x: f64) -> bool {
        (a - x).abs() < 0.5e-5
    }

    /// A lot with nothing on it (x 0..30, z 0..22), its driveway (x 23..25, z 15.5..22) where the car parks.
    fn site() -> GarageSite {
        GarageSite {
            plot: Rect {
                x: 0.0,
                z: 0.0,
                w: 30.0,
                d: 22.0,
            },
            has_garage: false,
            indoors: Box::new(|_, _| false),
            walled: Box::new(|_, _, _| false),
            thing_at: Box::new(|_, _| None),
            drive: Some(Rect {
                x: 23.0,
                z: 15.5,
                w: 2.0,
                d: 6.5,
            }),
            affords: true,
        }
    }

    fn err(r: Result<(), String>) -> String {
        r.unwrap_err()
    }

    #[test]
    fn snaps_to_whole_tiles_and_turns_with_its_door() {
        let g = free_garage(10.2, 10.7, 0.0);
        assert_eq!(g.rot, 0.0);
        assert!(close(g.x0, 8.43) && close(g.x1, 11.57) && close(g.z0, 8.3) && close(g.z1, 13.7));
        let tiles = garage_tiles(&g);
        assert_eq!(tiles.len(), (GARAGE_TILES[0] * GARAGE_TILES[1]) as usize);
        assert_eq!(tiles.iter().map(|t| t.0).min().unwrap(), 8);
        assert_eq!(tiles.iter().map(|t| t.1).max().unwrap(), 13);
        let t = free_garage(10.2, 10.7, 1.0);
        assert!(close(t.x1 - t.x0, 5.4));
        assert!(close(t.z1 - t.z0, GARAGE_WIDTH));
        assert_eq!(garage_tiles(&t).len(), 24);
        assert!(on_garage(&g, 10.0, 10.0));
        assert!(!on_garage(&g, 12.5, 10.0));
    }

    #[test]
    fn whether_a_garage_fits_on_the_home_lot() {
        let g = free_garage(10.0, 10.0, 0.0);
        assert!(garage_fits(&g, &site()).is_ok());
        let mut s = site();
        s.has_garage = true;
        assert_eq!(err(garage_fits(&g, &s)), "Your home has a garage already");
        assert_eq!(
            err(garage_fits(&free_garage(1.0, 10.0, 0.0), &site())),
            "Has to go on your lot"
        );
        assert_eq!(
            err(garage_fits(&free_garage(10.0, 20.0, 0.0), &site())),
            "Has to go on your lot"
        );
        let mut s = site();
        s.indoors = Box::new(|x, z| x == 9 && z == 12);
        assert_eq!(err(garage_fits(&g, &s)), "Goes outdoors, not in a room");
        let walled = |f: fn(WallAxis, i32, i32) -> bool| {
            let mut s = site();
            s.walled = Box::new(f);
            garage_fits(&g, &s)
        };
        assert_eq!(
            err(walled(|a, x, z| a == WallAxis::V && x == 10 && z == 12)),
            "A wall or a fence is in the way"
        );
        assert!(walled(|a, x, z| a == WallAxis::H && x == 9 && z == 7).is_ok());
        assert_eq!(
            err(walled(|a, x, z| a == WallAxis::D && x == 9 && z == 9)),
            "A wall or a fence is in the way"
        );
        assert!(walled(|a, x, _| a == WallAxis::V && x == 8).is_ok());
        let mut s = site();
        s.thing_at = Box::new(|x, z| {
            if x == 10 && z == 9 {
                Some("potted plant".to_string())
            } else {
                None
            }
        });
        assert_eq!(err(garage_fits(&g, &s)), "The potted plant is in the way");
        let mut s = site();
        s.affords = false;
        assert_eq!(err(garage_fits(&g, &s)), "Not enough money");
        assert_eq!(
            err(garage_fits(&free_garage(24.0, 15.0, 0.0), &site())),
            "That's where the car parks"
        );
        let end = GaragePlan {
            x0: 22.43,
            z0: 10.1 - 0.06,
            x1: 25.57,
            z1: 15.5 - 0.06,
            rot: 0.0,
        };
        assert!(garage_fits(&end, &site()).is_ok());
    }

    // not ported: garage.test.ts "the garage at the end of the driveway" (3 cases) needs render/shared/street `drivewayGarage`
}
