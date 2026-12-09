//! The roads' tests: the golden (`golden.json`) and the cases by module.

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

/// A world with the lots, meta, bays and car parks and the size the golden's street ground was recorded with.
pub fn world_of(
    plots: &[PlotInfo],
    meta: &WorldMeta,
    parking: Option<&[ParkingBay]>,
    car_parks: Option<&[CarPark]>,
    size: &Value,
) -> WorldStructure {
    let mut w = client_base::testing::world(
        json!({ "width": size["width"], "depth": size["depth"], "storeyDepth": size.get("storeyDepth") }),
    );
    w.plots = plots.to_vec();
    w.meta = Some(meta.clone());
    w.parking = parking.map(<[ParkingBay]>::to_vec);
    w.car_parks = car_parks.map(<[CarPark]>::to_vec);
    w
}
