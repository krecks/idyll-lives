//! Every browser API the client uses, through web-sys: storage, IndexedDB, fetch, workers, events, the shared
//! buffers, the audio worklet (RUST-PLAN.md 1.1, 1.2).

pub mod audio;
pub mod bundle;
pub mod cache;
pub mod events;
pub mod fetch;
pub mod idb;
pub mod image;
pub mod jobs;
pub mod sab;
pub mod storage;
pub mod stream;
pub mod text;
pub mod worker;
