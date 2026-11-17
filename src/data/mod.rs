//! Data loading: embedded startup data (land) and downloaded weather/ocean data with a disk cache.

pub mod land;
pub mod grid;

// Network data sources (native only; the browser build will fetch differently).
#[cfg(not(target_arch = "wasm32"))]
pub mod climate;
#[cfg(not(target_arch = "wasm32"))]
pub mod currents;
#[cfg(not(target_arch = "wasm32"))]
pub mod fetch;
#[cfg(not(target_arch = "wasm32"))]
pub mod gfs;
#[cfg(not(target_arch = "wasm32"))]
pub mod waves;
