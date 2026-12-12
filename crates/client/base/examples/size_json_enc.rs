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
    (match k {
        0 => serde_json::to_vec(w),
        1 => serde_json::to_vec(u),
        2 => serde_json::to_vec(i),
        _ => serde_json::to_vec(l),
    })
    .map_or(0, |v| v.len())
}
