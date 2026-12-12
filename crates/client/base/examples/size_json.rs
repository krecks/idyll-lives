use client_base::{
    protocol_build::ItemPlacement, protocol_ui::UiUpdate, protocol_world::WorldUpdate,
};
/// # Safety
/// `p` points at `n` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn a(p: *const u8, n: usize, k: u32) -> u32 {
    let s = unsafe { core::slice::from_raw_parts(p, n) };
    (match k {
        0 => serde_json::from_slice::<WorldUpdate>(s).is_ok(),
        1 => serde_json::from_slice::<UiUpdate>(s).is_ok(),
        2 => serde_json::from_slice::<Vec<ItemPlacement>>(s).is_ok(),
        _ => serde_json::from_slice::<Vec<f64>>(s).is_ok(),
    }) as u32
}
