//! egui panels: view controls, ships layer, selected ship.

use crate::camera::OrbitCamera;
use crate::layers::ships::{Ship, ShipKind};
use crate::sim::{format_duration_hours, format_utc, SimClock};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WindChoice {
    Gfs,
    Synthetic,
}

pub struct UiState {
    pub show_grid: bool,
    pub grid_spacing_deg: f32,
    pub day_night: bool,
    pub show_ships: bool,
    pub show_all_routes: bool,
    pub follow_selected: bool,
    pub show_wind: bool,
    pub wind_choice: WindChoice,
    pub wind_particles: usize,
    pub wind_opacity: f32,
    pub show_waves: bool,
    pub waves_opacity: f32,
    pub show_currents: bool,
    pub current_particles: usize,
    pub show_climate: bool,
    pub climate_year: i32,
    pub climate_opacity: f32,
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
            show_ships: true,
            show_all_routes: true,
            follow_selected: false,
            show_wind: true,
            wind_choice: WindChoice::Gfs,
            wind_particles: 8000,
            wind_opacity: 0.8,
            show_waves: false,
            waves_opacity: 0.75,
            show_currents: false,
            current_particles: 6000,
            show_climate: false,
            climate_year: 2024,
            climate_opacity: 0.8,
            fps: 0.0,
            frame_ms: 0.0,
            backend,
        }
    }
}

pub struct ShipsUi<'a> {
    pub ships: &'a [Ship],
    pub source_name: &'a str,
    pub wind_source_name: &'a str,
    /// (u, v) m/s at the camera center.
    pub wind_at_center: (f32, f32),
    pub ocean: OceanUi,
    pub climate: ClimateUi,
    pub clock: &'a mut SimClock,
    /// Selected ship id.
    pub selected: &'a mut Option<u32>,
}

pub struct ClimateUi {
    pub status: String,
    pub first_year: i32,
    pub last_year: i32,
    /// (year, global mean °C, value at view center °C) of the loaded grid.
    pub readout: Option<(i32, Option<f32>, f32)>,
}

pub struct OceanUi {
    pub waves_status: String,
    pub currents_status: String,
    /// (height m, direction from °, period s) at the view center; NaN over land.
    pub wave_at_center: Option<(f32, f32, f32)>,
    /// (u, v) m/s at the view center; NaN over land.
    pub current_at_center: Option<(f32, f32)>,
}

const TIME_SPEEDS: &[(f64, &str)] = &[
    (0.0, "Pause"),
    (1.0, "×1"),
    (10.0, "×10"),
    (100.0, "×100"),
    (1000.0, "×1000"),
    (10000.0, "×10k"),
];

pub fn draw(ctx: &egui::Context, state: &mut UiState, camera: &OrbitCamera, ships: ShipsUi) {
    egui::Window::new("earth-viz")
        .default_pos([12.0, 12.0])
        .resizable(false)
        .vscroll(true)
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
            ui.checkbox(&mut state.day_night, "Day / night (simulated UTC)");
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
                "globe -> map"
            };
            ui.label(format!("View: {mode} (t = {t:.2})"));
            ui.small("LMB drag: rotate / pan · wheel: zoom to cursor · click: select ship");

            ui.separator();
            ui.heading("Wind");
            ui.horizontal(|ui| {
                ui.checkbox(&mut state.show_wind, "Particles");
                ui.selectable_value(&mut state.wind_choice, WindChoice::Gfs, "Real (NOAA GFS)");
                ui.selectable_value(&mut state.wind_choice, WindChoice::Synthetic, "Synthetic");
            });
            ui.small(ships.wind_source_name);
            ui.add_enabled(
                state.show_wind,
                egui::Slider::new(&mut state.wind_particles, 1000..=30000)
                    .logarithmic(true)
                    .text("count"),
            );
            ui.add_enabled(
                state.show_wind,
                egui::Slider::new(&mut state.wind_opacity, 0.1..=1.0).text("opacity"),
            );
            let (u, v) = ships.wind_at_center;
            let (speed, from) = crate::layers::wind::speed_and_direction(u, v);
            ui.label(format!(
                "At center: {speed:.1} m/s ({:.0} kn) from {from:.0}°",
                speed * 1.943_844
            ));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (label, [r, g, b]) in [
                    ("0", [115, 153, 255]),
                    ("5", [102, 242, 255]),
                    ("10", [128, 255, 128]),
                    ("15", [255, 242, 102]),
                    ("20", [255, 140, 64]),
                    ("25+ m/s", [255, 89, 204]),
                ] {
                    ui.colored_label(egui::Color32::from_rgb(r, g, b), label);
                }
            });

            ui.separator();
            ui.heading("Ocean");
            let o = &ships.ocean;
            ui.horizontal(|ui| {
                ui.checkbox(&mut state.show_waves, "Wave height");
                ui.add_enabled(
                    state.show_waves,
                    egui::Slider::new(&mut state.waves_opacity, 0.1..=1.0).text("opacity"),
                );
            });
            ui.small(&o.waves_status);
            if state.show_waves {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for (label, [r, g, b]) in [
                        ("0", [26, 51, 115]),
                        ("1", [0, 102, 166]),
                        ("2", [0, 158, 153]),
                        ("3", [89, 199, 64]),
                        ("4.5", [242, 217, 38]),
                        ("6", [255, 128, 26]),
                        ("8", [224, 38, 31]),
                        ("11+ m", [191, 38, 166]),
                    ] {
                        ui.colored_label(egui::Color32::from_rgb(r, g, b), label);
                    }
                });
            }
            match o.wave_at_center {
                Some((h, d, p)) if h.is_finite() => {
                    ui.label(format!("Waves at center: {h:.1} m from {d:.0}°, period {p:.0} s"));
                }
                Some(_) => {
                    ui.label("Waves at center: — (land)");
                }
                None => {}
            }
            ui.horizontal(|ui| {
                ui.checkbox(&mut state.show_currents, "Currents");
                ui.add_enabled(
                    state.show_currents,
                    egui::Slider::new(&mut state.current_particles, 1000..=20000)
                        .logarithmic(true)
                        .text("count"),
                );
            });
            ui.small(&o.currents_status);
            if let Some((u, v)) = o.current_at_center {
                if u.is_finite() && v.is_finite() {
                    let speed = u.hypot(v);
                    let towards = u.atan2(v).to_degrees().rem_euclid(360.0);
                    ui.label(format!(
                        "Current at center: {speed:.2} m/s ({:.1} kn) towards {towards:.0}°",
                        speed * 1.943_844
                    ));
                }
            }

            ui.separator();
            ui.heading("Climate");
            let cl = &ships.climate;
            ui.checkbox(&mut state.show_climate, "Temperature anomaly (vs 1951–1980)");
            ui.add_enabled_ui(state.show_climate, |ui| {
                state.climate_year = state.climate_year.clamp(cl.first_year, cl.last_year);
                ui.add(egui::Slider::new(&mut state.climate_year, cl.first_year..=cl.last_year).text("year"));
                ui.horizontal(|ui| {
                    if ui.button("<").clicked() {
                        state.climate_year = (state.climate_year - 1).max(cl.first_year);
                    }
                    if ui.button(">").clicked() {
                        state.climate_year = (state.climate_year + 1).min(cl.last_year);
                    }
                    ui.add(egui::Slider::new(&mut state.climate_opacity, 0.1..=1.0).text("opacity"));
                });
            });
            if state.show_climate {
                ui.small(&cl.status);
                if let Some((year, global, here)) = cl.readout {
                    let global = global.map(|g| format!("{g:+.2} °C")).unwrap_or("—".into());
                    let here = if here.is_finite() { format!("{here:+.1} °C") } else { "no data".into() };
                    ui.label(format!("{year}: global mean {global}, at center {here}"));
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for (label, [r, g, b]) in [
                        ("-4", [26, 38, 140]),
                        ("-2", [64, 115, 217]),
                        ("-1", [140, 191, 242]),
                        ("0", [242, 242, 230]),
                        ("+1", [255, 204, 115]),
                        ("+2", [250, 128, 64]),
                        ("+3", [217, 51, 38]),
                        ("+4.5 °C", [140, 13, 26]),
                    ] {
                        ui.colored_label(egui::Color32::from_rgb(r, g, b), label);
                    }
                });
            }

            ui.separator();
            ui.heading("Ships");
            ui.label(format!("{} ships · source: {}", ships.ships.len(), ships.source_name));
            ui.horizontal(|ui| {
                ui.checkbox(&mut state.show_ships, "Show");
                ui.add_enabled(
                    state.show_ships,
                    egui::Checkbox::new(&mut state.show_all_routes, "All routes"),
                );
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Time:");
                for &(speed, label) in TIME_SPEEDS {
                    ui.selectable_value(&mut ships.clock.speed, speed, label);
                }
            });
            ui.label(format_utc(ships.clock.unix));
            ui.horizontal_wrapped(|ui| {
                for kind in ShipKind::ALL {
                    let [r, g, b] = kind.color();
                    ui.colored_label(egui::Color32::from_rgb(r, g, b), kind.label());
                }
            });
        });

    let Some(id) = *ships.selected else { return };
    let Some(ship) = ships.ships.iter().find(|s| s.id == id) else {
        *ships.selected = None;
        return;
    };
    let mut open = true;
    egui::Window::new("Ship")
        .anchor(egui::Align2::RIGHT_TOP, [-12.0, 12.0])
        .resizable(false)
        .open(&mut open)
        .show(ctx, |ui| {
            ui.heading(&ship.name);
            ui.label(ship.kind.label());
            ui.separator();
            egui::Grid::new("ship info").num_columns(2).show(ui, |ui| {
                ui.label("Route");
                ui.label(format!("{} -> {}", ship.from, ship.to));
                ui.end_row();
                ui.label("Position");
                ui.label(format!("{:.3}°, {:.3}°", ship.position.lat, ship.position.lon));
                ui.end_row();
                ui.label("Speed");
                ui.label(format!("{:.1} kn", ship.speed_kn));
                ui.end_row();
                ui.label("Course");
                ui.label(format!("{:.0}°", ship.heading_deg));
                ui.end_row();
                ui.label("Sailed");
                ui.label(format!(
                    "{:.0} / {:.0} nm ({:.0}%)",
                    ship.sailed_nm(),
                    ship.route_length_nm(),
                    ship.progress * 100.0
                ));
                ui.end_row();
                ui.label("ETA");
                match ship.eta_hours() {
                    Some(h) => ui.label(format!(
                        "{} (in {})",
                        format_utc(ships.clock.unix + h as f64 * 3600.0),
                        format_duration_hours(h)
                    )),
                    None => ui.label(format!(
                        "in port, departs in {}",
                        format_duration_hours(ship.dwell_hours)
                    )),
                };
                ui.end_row();
            });
            ui.checkbox(&mut state.follow_selected, "Follow with camera");
        });
    if !open {
        *ships.selected = None;
        state.follow_selected = false;
    }
}
