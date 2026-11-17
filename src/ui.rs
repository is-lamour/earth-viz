//! egui control panel.

use crate::camera::OrbitCamera;

pub struct UiState {
    pub show_grid: bool,
    pub grid_spacing_deg: f32,
    pub day_night: bool,
    pub fps: f32,
    pub frame_ms: f32,
    pub backend: String,
}

impl UiState {
    pub fn new(backend: String) -> Self {
        Self {
            show_grid: true,
            grid_spacing_deg: 15.0,
            day_night: true,
            fps: 0.0,
            frame_ms: 0.0,
            backend,
        }
    }
}

pub fn draw(ctx: &egui::Context, state: &mut UiState, camera: &OrbitCamera) {
    egui::Window::new("earth-viz")
        .default_pos([12.0, 12.0])
        .resizable(false)
        .show(ctx, |ui| {
            ui.label(format!(
                "{:.0} FPS ({:.1} ms) · {}",
                state.fps, state.frame_ms, state.backend
            ));
            ui.separator();
            ui.checkbox(&mut state.show_grid, "Graticule");
            ui.add_enabled(
                state.show_grid,
                egui::Slider::new(&mut state.grid_spacing_deg, 5.0..=30.0)
                    .step_by(5.0)
                    .text("step, °"),
            );
            ui.checkbox(&mut state.day_night, "Day / night (current UTC)");
            ui.separator();
            ui.label(format!(
                "Center: {:.2}°, {:.2}°",
                camera.center.lat, camera.center.lon
            ));
            ui.label(format!(
                "Altitude: {:.0} km · zoom {:.1}",
                camera.altitude * crate::geo::EARTH_RADIUS_KM,
                camera.zoom_level()
            ));
            let t = camera.morph();
            let mode = if t <= 0.0 {
                "globe"
            } else if t >= 1.0 {
                "flat map (Web Mercator)"
            } else {
                "globe → map"
            };
            ui.label(format!("View: {mode} (t = {t:.2})"));
            ui.small("LMB drag: rotate / pan · wheel: zoom to cursor");
        });
}
