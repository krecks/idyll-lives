//! The road port held to the TS: the golden (`golden.ts`, run in bun on web/src) and the ported test files.

mod country_roads;
mod golden;
mod hierarchy;
mod hierarchy_surface;
mod junctions;
mod land_surface;
mod markings;
mod motorway;
mod paving;
mod roads;

use client_base::protocol_town::{CarPark, ParkingBay, PlotInfo, WorldMeta};
use client_base::protocol_world::WorldStructure;
use serde_json::{Value, json};

/// A world with the lots, meta, bays and car parks and the size `golden.ts` gives `streetGround`.
pub fn world_of(
    plots: &[PlotInfo],
    meta: &WorldMeta,
    parking: Option<&[ParkingBay]>,
    car_parks: Option<&[CarPark]>,
    size: &Value,
) -> WorldStructure {
    let m = json!({ "positions": [], "normals": [], "uvs": [], "indices": [] });
    let mut w: WorldStructure = serde_json::from_value(json!({
        "version": 0, "lotVersion": 0, "mode": "living", "width": size["width"], "depth": size["depth"], "storeyDepth": size.get("storeyDepth"),
        "objects": [], "sims": [], "households": [], "plots": [], "exits": [], "rooms": [], "walls": [], "openings": [],
        "meshes": { "walls": m, "wallsLow": m, "floors": m },
    }))
    .expect("a world");
    w.plots = plots.to_vec();
    w.meta = Some(meta.clone());
    w.parking = parking.map(<[ParkingBay]>::to_vec);
    w.car_parks = car_parks.map(<[CarPark]>::to_vec);
    w
}
