//! earth-viz: a globe that will morph into a flat map, with data layers on top.
//!
//! All code is platform-independent; platform-specific bits are behind
//! `#[cfg(target_arch = "wasm32")]` so the same crate can later be built for the browser.

mod app;
pub mod camera;
pub mod data;
pub mod geo;
pub mod layers;
pub mod projection;
mod render;
pub mod sim;
mod ui;

/// Entry point used by the native binary (and later by the wasm start function).
pub fn run() -> anyhow::Result<()> {
    #[cfg(not(target_arch = "wasm32"))]
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info,wgpu_core=warn,wgpu_hal=warn,naga=warn"))
        .init();

    let event_loop = winit::event_loop::EventLoop::new()?;
    event_loop.set_control_flow(winit::event_loop::ControlFlow::Poll);
    let mut app = app::App::new(app::Options::from_args());
    event_loop.run_app(&mut app)?;
    if let Some(err) = app.fatal_error.take() {
        return Err(err);
    }
    Ok(())
}
