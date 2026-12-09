//! Camera glue: the game camera (projection, rays) and the play camera's per-frame glue
//! (orbit, director's shot, follow, flights, walk eye, the town view's planes and haze, the datum).

pub mod game;
pub mod play;

pub use game::GameCamera;
pub use play::{CameraFrame, CameraWorld, NoWorld, PlayCamera};
