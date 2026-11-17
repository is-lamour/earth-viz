//! Data loading. Startup data is embedded with `include_str!`; network/caching comes later.

pub mod land;
#[cfg(not(target_arch = "wasm32"))]
pub mod gfs;
