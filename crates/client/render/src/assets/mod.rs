//! The loaders (R-04): model files (`glb`: the container and meshopt decode; `model`: the file as the game reads
//! it, and its vertices in the static format), textures (`ktx2`: GPU-ready BC7, OD-10 (a); `textures`: the arrays
//! by size class; `sky`: the sky file, T-04); `cpu_copy`: which meshes keep their vertices on the CPU. The model file policy is
//! `client_scene::model_files`.

pub mod cpu_copy;
pub mod glb;
pub mod ktx2;
pub mod model;
pub mod sky;
pub mod textures;
