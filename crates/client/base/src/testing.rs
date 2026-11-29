//! What the ported tests share: the game's files as they ship. Built for this crate's own tests and, for the other
//! client crates' tests, with the `test-support` feature (their dev-dependency turns it on).

use std::path::PathBuf;
use std::sync::OnceLock;

/// A file under `web/public`, as text: `public_file("content/housegen.json")`.
pub fn public_file(path: &str) -> String {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../web/public")
        .join(path);
    std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()))
}

/// The shipped content, `content/base.json` merged with the files it includes: the JSON text the content index is
/// made from (`web/tests/support/content.ts` `loadContent`). Merged by the simulation's own merge, which sorts every
/// object's keys: a test that depends on the order of the keys of a content object cannot use it.
pub fn merged_content() -> &'static str {
    static MERGED: OnceLock<String> = OnceLock::new();
    MERGED.get_or_init(|| {
        let base = public_file("content/base.json");
        let includes: Vec<String> = serde_json::from_str::<serde_json::Value>(&base)
            .ok()
            .and_then(|file| file.get("include").cloned())
            .and_then(|list| serde_json::from_value(list).ok())
            .unwrap_or_default();
        let parts: Vec<String> = includes
            .iter()
            .map(|name| public_file(&format!("content/{name}")))
            .collect();
        let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
        sim_core::pack::merge_content(&base, &parts).expect("the shipped content merges")
    })
}

/// The snapshot's layout as sim-core writes it, from its own constants (`snapshot.rs` `layout_json`): the header, the
/// cars with their trails and the signal heads (`web/tests/snapshotLayout.ts`'s `layout` for the renderer's tests). A
/// layout that moves fails there rather than reading the wrong floats.
pub fn sim_layout() -> crate::snapshot_layout::SnapshotLayout {
    use sim_core::snapshot as s;
    let json = serde_json::json!({
        "capacity": s::CAPACITY, "headerLen": s::HEADER_LEN, "simStride": s::SIM_STRIDE, "maxSims": sim_core::world::MAX_SIMS,
        "maxStaff": sim_core::staff::MAX_STAFF,
        "header": { "tick": 0, "day": 1, "minute": 2, "speed": 3, "simCount": 4, "structureVersion": 5, "carCount": s::header::CAR_COUNT, "lightCount": s::header::LIGHT_COUNT },
        "carBase": s::CAR_BASE, "carStride": s::CAR_STRIDE,
        "car": { "shown": s::car::SHOWN, "x": s::car::X, "z": s::car::Z, "yaw": s::car::YAW, "doors": s::car::DOORS, "kind": s::car::KIND, "kinds": { "household": s::car::HOUSEHOLD, "taxi": s::car::TAXI }, "trail": s::car::TRAIL, "trailLen": s::car::TRAIL_LEN },
        "trailBase": s::TRAIL_BASE, "trailStride": s::TRAIL_STRIDE,
        "trail": { "t": s::trail::T, "x": s::trail::X, "z": s::trail::Z, "yaw": s::trail::YAW },
        "lightBase": s::LIGHT_BASE, "lightStride": s::LIGHT_STRIDE, "maxLights": s::MAX_LIGHTS,
        "light": { "shown": s::light::SHOWN, "x": s::light::X, "z": s::light::Z, "yaw": s::light::YAW, "state": s::light::STATE, "states": { "red": s::light::RED, "amber": s::light::AMBER, "green": s::light::GREEN, "walk": s::light::WALK } },
    });
    serde_json::from_value(json).expect("the layout reads")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_content_merges() {
        let content: serde_json::Value = serde_json::from_str(merged_content()).unwrap();
        assert!(
            content["needs"]
                .as_array()
                .is_some_and(|needs| !needs.is_empty())
        );
        assert!(
            content["objects"]
                .as_array()
                .is_some_and(|objects| objects.len() > 100)
        );
        assert!(content.get("include").is_none());
    }

    #[test]
    fn the_sim_layout_reads() {
        let l = sim_layout();
        assert!(l.light.is_some() && l.car.is_some() && l.header.light_count.is_some());
    }
}
