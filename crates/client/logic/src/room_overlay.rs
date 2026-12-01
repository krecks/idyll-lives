//! The rooms' scores as words and colours (`game/roomOverlay.ts`' `ROOM_FACTORS`, `scoreColor`, `roomName`,
//! `weakest`): the room tags over the lot (`client_game::overlays`) and Build mode's Home tab read them.

use client_base::content_index::Content;
use client_base::protocol_ui::RoomView;

/// Factor names in `RoomView.scores` order.
pub const ROOM_FACTORS: [&str; 5] = ["size", "light", "decor", "clean", "function"];
/// Below this a factor is worth pointing out.
const WEAK: f64 = 0.6;

/// Red (0) through amber (0.5) to green (1).
pub fn score_color(score: f64) -> [f64; 3] {
    let s = score.clamp(0.0, 1.0);
    let red = [0.9, 0.33, 0.3];
    let amber = [0.95, 0.72, 0.25];
    let green = [0.3, 0.75, 0.47];
    let (a, b, t) = if s < 0.5 {
        (red, amber, s * 2.0)
    } else {
        (amber, green, (s - 0.5) * 2.0)
    };
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

pub fn room_name(content: &Content, r: &RoomView) -> String {
    if r.garden {
        return "Garden".into();
    }
    match r
        .kind
        .filter(|k| *k >= 0.0)
        .and_then(|k| content.room_kinds.get(k as usize))
    {
        Some(kind) => kind.label.clone().unwrap_or_else(|| kind.id.clone()),
        None => "Spare room".into(),
    }
}

/// The factor that would help most (lowest), if it's weak.
pub fn weakest(r: &RoomView) -> Option<&'static str> {
    let mut best = 0;
    for i in 1..ROOM_FACTORS.len() {
        if r.scores[i] < r.scores[best] {
            best = i;
        }
    }
    (r.scores[best] < WEAK).then_some(ROOM_FACTORS[best])
}
