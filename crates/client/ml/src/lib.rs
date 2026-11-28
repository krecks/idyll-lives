//! The speech and language-model runtime on wgpu, the tokenizer and the model files (RUST-PLAN.md 5). Runs in the
//! ML worker with its own GPU device.

pub mod devices;
pub mod files;
pub mod kernels;
pub mod llm;
pub mod schedule;
pub mod service;
pub mod spike;
pub mod tts;
