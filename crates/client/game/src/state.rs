//! The game's state as the interface reads it. The structs are in `client_logic::game_state` and the controls in
//! `client_logic::game_controls`, where `client-ui`'s screens can see them (`client-game` builds on `client-ui`, so
//! the screens cannot read this crate); the session writes them (`session::Session`).

pub use client_logic::game_controls::*;
pub use client_logic::game_state::*;
