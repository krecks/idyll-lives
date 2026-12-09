//! The language model: LFM2.5's tokenizer over its binary rank table (`tokenizer`), the
//! decode on our own kernels with tokens chained on the GPU and kept prompt prefixes (`gpu`), and the
//! generation loop on it (`generate`).

pub mod generate;
pub mod gpu;
mod prefill;
pub mod tokenizer;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod check;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
