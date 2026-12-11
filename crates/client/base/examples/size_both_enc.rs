use client_base::{
    protocol_build::ItemPlacement, protocol_ui::UiUpdate, protocol_world::WorldUpdate,
};
#[unsafe(no_mangle)]
pub extern "C" fn a(
    w: &WorldUpdate,
    u: &UiUpdate,
    i: &Vec<ItemPlacement>,
    l: &Vec<f64>,
    k: u32,
) -> usize {
    let _ = serde_json::from_slice::<Vec<f64>>(&[]);
    match k {
        0 => serde_json::to_vec(w).map_or(0, |v| v.len()),
        1 => serde_json::to_vec(u).map_or(0, |v| v.len()),
        2 => serde_json::to_vec(i).map_or(0, |v| v.len()),
        3 => serde_json::to_vec(l).map_or(0, |v| v.len()),
        4 => postcard::to_allocvec(w).map_or(0, |v| v.len()),
        5 => postcard::to_allocvec(u).map_or(0, |v| v.len()),
        6 => postcard::to_allocvec(i).map_or(0, |v| v.len()),
        _ => postcard::to_allocvec(l).map_or(0, |v| v.len()),
    }
}
