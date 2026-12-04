//! Window, event loop handler and per-frame orchestration.

use crate::camera::OrbitCamera;
use crate::data::land;
use crate::geo;
use crate::layers::climate::ClimateLayer;
use crate::layers::ocean::OceanLayer;
use crate::layers::ships::{test_ships::TestShips, ShipSource};
use crate::layers::wind::{particles, synthetic::SyntheticWind, WindSource};
use crate::projection;
use crate::render::{globe::GlobeFrame, globe::GlobeRenderer, ships::ShipsFrame, ships::ShipsRenderer, wind::WindFrame, wind::WindRenderer, Gpu};
use crate::sim::SimClock;
use crate::ui::{self, UiState, WindChoice};
use anyhow::Result;
use std::sync::Arc;
use web_time::{Instant, SystemTime, UNIX_EPOCH};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowId};

const LAND_TEX_SIZE: (u32, u32) = (2048, 1024);
const DEFAULT_SHIPS: usize = 40;
/// Max cursor travel (physical px) between press and release that still counts as a click.
const CLICK_SLOP_PX: f64 = 5.0;
/// Pick radius around a ship icon, in points.
const PICK_RADIUS_PT: f32 = 14.0;
const SPACE_COLOR: wgpu::Color = wgpu::Color {
    r: 0.008,
    g: 0.01,
    b: 0.02,
    a: 1.0,
};

/// Command-line options (native only; on the web these will come from the URL).
#[derive(Default)]
pub struct Options {
    /// Force the OpenGL backend (`--gl`). `WGPU_BACKEND` env var also works.
    pub force_gl: bool,
    /// Render N frames, print the average FPS and exit (`--bench N`).
    pub bench_frames: Option<u32>,
    /// Save the last benchmark frame as a BMP (`--screenshot file.bmp`, implies `--bench 120`).
    pub screenshot: Option<std::path::PathBuf>,
    /// Initial camera: `--view lat,lon,altitude_km`.
    pub view: Option<(f32, f32, f32)>,
    /// Number of test ships (`--ships N`).
    pub ships: Option<usize>,
    /// Preselect a ship by id (`--select ID`), handy for screenshots.
    pub select: Option<u32>,
    /// Keep the camera on the selected ship from the start (`--follow`, used with `--select`).
    pub follow: bool,
    /// Initial simulation speed (`--time-speed X`).
    pub time_speed: Option<f64>,
    /// Number of wind particles (`--wind-particles N`).
    pub wind_particles: Option<usize>,
    /// Start with the synthetic wind instead of NOAA GFS (`--synthetic-wind`, no network).
    pub synthetic_wind: bool,
    /// No network access at all (`--offline`): synthetic wind, no waves/currents.
    pub offline: bool,
    /// Turn on the wave height overlay at start (`--waves`).
    pub waves: bool,
    /// Turn on current particles at start (`--currents`).
    pub currents: bool,
    /// Turn off wind particles at start (`--no-wind`).
    pub no_wind: bool,
    /// Show the temperature anomaly for a year at start (`--climate YEAR`).
    pub climate_year: Option<i32>,
}

impl Options {
    pub fn from_args() -> Self {
        let mut o = Options::default();
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut args = std::env::args().skip(1);
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--gl" => o.force_gl = true,
                    "--bench" => o.bench_frames = args.next().and_then(|n| n.parse().ok()),
                    "--screenshot" => o.screenshot = args.next().map(Into::into),
                    "--view" => {
                        o.view = args.next().and_then(|v| {
                            let n: Vec<f32> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                            (n.len() == 3).then(|| (n[0], n[1], n[2]))
                        })
                    }
                    "--ships" => o.ships = args.next().and_then(|n| n.parse().ok()),
                    "--select" => o.select = args.next().and_then(|n| n.parse().ok()),
                    "--follow" => o.follow = true,
                    "--synthetic-wind" => o.synthetic_wind = true,
                    "--waves" => o.waves = true,
                    "--currents" => o.currents = true,
                    "--no-wind" => o.no_wind = true,
                    "--climate" => o.climate_year = args.next().and_then(|n| n.parse().ok()),
                    "--offline" => {
                        o.offline = true;
                        o.synthetic_wind = true;
                    }
                    "--wind-particles" => o.wind_particles = args.next().and_then(|n| n.parse().ok()),
                    "--time-speed" => o.time_speed = args.next().and_then(|n| n.parse().ok()),
                    other => log::warn!("unknown argument: {other}"),
                }
            }
            if o.screenshot.is_some() && o.bench_frames.is_none() {
                o.bench_frames = Some(120);
            }
        }
        o
    }
}

pub struct App {
    opts: Options,
    state: Option<Running>,
    pub fatal_error: Option<anyhow::Error>,
}

impl App {
    pub fn new(opts: Options) -> Self {
        Self {
            opts,
            state: None,
            fatal_error: None,
        }
    }
}

struct Running {
    window: Arc<Window>,
    gpu: Gpu,
    globe: GlobeRenderer,
    ships_renderer: ShipsRenderer,
    ship_source: Box<dyn ShipSource>,
    clock: SimClock,
    wind_source: Box<dyn WindSource>,
    wind_choice: WindChoice,
    /// Kept to rebuild the synthetic wind source when switching.
    land_coverage: land::LandTexture,
    particles: particles::Particles,
    wind_segments: Vec<particles::Segment>,
    wind_renderer: WindRenderer,
    ocean: OceanLayer,
    climate: ClimateLayer,
    climate_uploaded: u64,
    waves_uploaded: u64,
    current_particles: particles::Particles,
    current_segments: Vec<particles::Segment>,
    current_renderer: WindRenderer,
    /// Selected ship id.
    selected: Option<u32>,
    egui_ctx: egui::Context,
    egui_state: egui_winit::State,
    egui_renderer: egui_wgpu::Renderer,
    camera: OrbitCamera,
    ui: UiState,
    // Input
    cursor: Option<(f64, f64)>,
    press_pos: Option<(f64, f64)>,
    last_move: Instant,
    // Timing
    last_frame: Instant,
    fps_window_start: Instant,
    fps_window_frames: u32,
    frames: u32,
    bench_start: Option<Instant>,
    can_capture: bool,
}

/// Default backend order. On Windows, DX12 first: some Intel Vulkan drivers crash in
/// device creation. Vulkan stays available via `WGPU_BACKEND=vulkan`. GL is the fallback.
fn default_backends() -> wgpu::Backends {
    if cfg!(windows) {
        wgpu::Backends::DX12 | wgpu::Backends::GL
    } else {
        wgpu::Backends::PRIMARY | wgpu::Backends::GL
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        match Running::new(event_loop, &self.opts) {
            Ok(s) => self.state = Some(s),
            Err(e) => {
                self.fatal_error = Some(e);
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(s) = self.state.as_mut() else { return };

        let egui_consumed = s.egui_state.on_window_event(&s.window, &event).consumed;

        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => s.gpu.resize(size.width, size.height),
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => match state {
                ElementState::Pressed if !egui_consumed && !s.egui_ctx.egui_wants_pointer_input() => {
                    s.camera.begin_drag();
                    s.last_move = Instant::now();
                    s.press_pos = s.cursor;
                }
                ElementState::Released => {
                    // If the mouse rested before release, don't fling.
                    s.camera.end_drag(s.last_move.elapsed().as_secs_f32());
                    // A press+release without real movement is a click: pick a ship.
                    if let (Some((px, py)), Some((cx, cy))) = (s.press_pos.take(), s.cursor) {
                        if (cx - px).hypot(cy - py) <= CLICK_SLOP_PX {
                            s.selected = s.pick_ship(cx, cy);
                            if s.selected.is_none() {
                                s.ui.follow_selected = false;
                            }
                        }
                    }
                }
                _ => {}
            },
            WindowEvent::CursorMoved { position, .. } => {
                let now = Instant::now();
                if let Some((px, py)) = s.cursor {
                    if s.camera.is_dragging() {
                        let dt = now.duration_since(s.last_move).as_secs_f32();
                        s.camera.drag(
                            (position.x - px) as f32,
                            (position.y - py) as f32,
                            s.gpu.config.height as f32,
                            dt,
                        );
                    }
                }
                s.cursor = Some((position.x, position.y));
                s.last_move = now;
            }
            WindowEvent::CursorLeft { .. } => s.cursor = None,
            WindowEvent::MouseWheel { delta, .. } if !egui_consumed => {
                let steps = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / 60.0,
                };
                let anchor = s.cursor.map(|(x, y)| {
                    (
                        x as f32 - s.gpu.config.width as f32 / 2.0,
                        y as f32 - s.gpu.config.height as f32 / 2.0,
                    )
                });
                s.camera.zoom(steps, anchor);
            }
            WindowEvent::RedrawRequested => {
                match s.frame(&self.opts) {
                    Ok(true) => event_loop.exit(),
                    Ok(false) => {}
                    Err(e) => {
                        self.fatal_error = Some(e);
                        event_loop.exit();
                    }
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(s) = &self.state {
            s.window.request_redraw();
        }
    }
}

impl Running {
    fn new(event_loop: &ActiveEventLoop, opts: &Options) -> Result<Self> {
        let attrs = Window::default_attributes()
            .with_title("earth-viz")
            .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 800.0));
        let window = Arc::new(event_loop.create_window(attrs)?);

        let backends = if opts.force_gl {
            wgpu::Backends::GL
        } else {
            wgpu::Backends::from_env().unwrap_or_else(default_backends)
        };
        let mut gpu = pollster::block_on(Gpu::new(
            window.clone(),
            event_loop.owned_display_handle(),
            backends,
        ))?;
        let can_capture = gpu.surface_usages.contains(wgpu::TextureUsages::COPY_SRC);
        if opts.screenshot.is_some() {
            if can_capture {
                gpu.config.usage |= wgpu::TextureUsages::COPY_SRC;
                gpu.reconfigure();
            } else {
                log::warn!("this backend can't read back the surface; --screenshot is ignored");
            }
        }

        let t0 = Instant::now();
        let polys = land::land_polygons()?;
        let land_tex = land::rasterize(&polys, LAND_TEX_SIZE.0, LAND_TEX_SIZE.1);
        log::info!(
            "land texture {}x{} rasterized in {:.0} ms",
            land_tex.width,
            land_tex.height,
            t0.elapsed().as_secs_f64() * 1000.0
        );
        let globe = GlobeRenderer::new(
            &gpu.device,
            &gpu.queue,
            gpu.config.format,
            crate::render::DEPTH_FORMAT,
            &land_tex,
        );

        let egui_ctx = egui::Context::default();
        let egui_state = egui_winit::State::new(
            egui_ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            window.theme(),
            Some(gpu.device.limits().max_texture_dimension_2d as usize),
        );
        let egui_renderer =
            egui_wgpu::Renderer::new(&gpu.device, gpu.config.format, Default::default());

        let wind_choice = if opts.synthetic_wind { WindChoice::Synthetic } else { WindChoice::Gfs };
        let wind_source = make_wind_source(wind_choice, &land_tex);
        let wind_renderer =
            WindRenderer::new(&gpu.device, gpu.config.format, crate::render::DEPTH_FORMAT);
        let current_renderer =
            WindRenderer::new(&gpu.device, gpu.config.format, crate::render::DEPTH_FORMAT);
        let ships_renderer =
            ShipsRenderer::new(&gpu.device, gpu.config.format, crate::render::DEPTH_FORMAT);
        let ship_source: Box<dyn ShipSource> =
            Box::new(TestShips::new(opts.ships.unwrap_or(DEFAULT_SHIPS), 0x5EA_5EA));
        let now_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        let mut clock = SimClock::new(now_unix);
        if let Some(speed) = opts.time_speed {
            clock.speed = speed;
        }

        let info = &gpu.adapter_info;
        let backend = format!("{:?} · {}", info.backend, info.name);
        let now = Instant::now();
        Ok(Self {
            window,
            gpu,
            globe,
            ships_renderer,
            ship_source,
            clock,
            wind_source,
            wind_choice,
            land_coverage: land_tex,
            particles: particles::Particles::new(10_000),
            wind_segments: Vec::new(),
            wind_renderer,
            ocean: OceanLayer::new(!opts.offline),
            climate: ClimateLayer::new(!opts.offline),
            climate_uploaded: 0,
            waves_uploaded: 0,
            current_particles: particles::Particles::new(6_000),
            current_segments: Vec::new(),
            current_renderer,
            selected: opts.select,
            egui_ctx,
            egui_state,
            egui_renderer,
            camera: match opts.view {
                Some((lat, lon, km)) => OrbitCamera::looking_at(crate::geo::LatLon::new(lat, lon), km),
                None => OrbitCamera::default(),
            },
            ui: {
                let mut ui = UiState::new(backend);
                ui.wind_choice = wind_choice;
                ui.show_waves = opts.waves;
                ui.show_currents = opts.currents;
                ui.show_wind = !opts.no_wind;
                ui.follow_selected = opts.follow && opts.select.is_some();
                if let Some(y) = opts.climate_year {
                    ui.show_climate = true;
                    ui.climate_year = y;
                }
                if let Some(n) = opts.wind_particles {
                    ui.wind_particles = n;
                }
                ui
            },
            cursor: None,
            press_pos: None,
            last_move: now,
            last_frame: now,
            fps_window_start: now,
            fps_window_frames: 0,
            frames: 0,
            bench_start: None,
            can_capture,
        })
    }

    /// Render one frame. Returns Ok(true) when the app should exit (benchmark finished).
    fn frame(&mut self, opts: &Options) -> Result<bool> {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32().min(0.1);
        self.last_frame = now;
        self.camera.update(dt, self.gpu.config.height as f32);

        // --- Simulation
        let sim_dt = self.clock.advance(dt as f64);
        self.ship_source.update(sim_dt);
        if self.ui.wind_choice != self.wind_choice {
            self.wind_choice = self.ui.wind_choice;
            self.wind_source = make_wind_source(self.wind_choice, &self.land_coverage);
        }
        self.wind_source.update(self.clock.unix);
        if self.ui.show_wind {
            let h = self.gpu.config.height as f32;
            let cap = particles::ViewCap {
                center: self.camera.center,
                radius: self.camera.view_radius(self.gpu.aspect()),
                deg_per_px: self.camera.degrees_per_pixel(h),
                max_lat: geo::MERCATOR_MAX_LAT,
                px_per_sec_per_ms: 4.0,
            };
            self.particles
                .update(self.wind_source.field(), &cap, self.ui.wind_particles, dt);
            self.particles.segments(&mut self.wind_segments);
        } else {
            self.wind_segments.clear();
        }

        // --- Climate: load the selected year on demand
        if self.ui.show_climate {
            self.climate.update(self.ui.climate_year);
        }
        if self.climate.version != self.climate_uploaded {
            self.climate_uploaded = self.climate.version;
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(g) = &self.climate.grid {
                self.globe.set_climate(&self.gpu.queue, &g.values);
            }
        }

        // --- Ocean: waves overlay texture and current particles
        self.ocean.update();
        if self.ocean.waves_version != self.waves_uploaded {
            self.waves_uploaded = self.ocean.waves_version;
            if let Some(w) = &self.ocean.waves {
                self.globe.set_waves(&self.gpu.queue, &w.height);
            }
        }
        match (&self.ocean.currents, self.ui.show_currents) {
            (Some(c), true) => {
                let h = self.gpu.config.height as f32;
                let cap = particles::ViewCap {
                    center: self.camera.center,
                    radius: self.camera.view_radius(self.gpu.aspect()),
                    deg_per_px: self.camera.degrees_per_pixel(h),
                    max_lat: geo::MERCATOR_MAX_LAT,
                    px_per_sec_per_ms: 150.0,
                };
                self.current_particles
                    .update(&c.field, &cap, self.ui.current_particles, dt);
                self.current_particles.segments(&mut self.current_segments);
            }
            _ => self.current_segments.clear(),
        }
        if self.ui.follow_selected {
            if let Some(i) = self.selected_index() {
                let pos = self.ship_source.ships()[i].position;
                self.camera.set_center(pos);
            }
        }

        self.fps_window_frames += 1;
        let win = now.duration_since(self.fps_window_start).as_secs_f32();
        if win >= 0.5 {
            self.ui.fps = self.fps_window_frames as f32 / win;
            self.ui.frame_ms = 1000.0 * win / self.fps_window_frames as f32;
            self.fps_window_start = now;
            self.fps_window_frames = 0;
        }

        // --- UI
        let raw = self.egui_state.take_egui_input(&self.window);
        let (ui_state, camera) = (&mut self.ui, &self.camera);
        let ships_ui = ui::ShipsUi {
            ships: self.ship_source.ships(),
            source_name: self.ship_source.name(),
            wind_source_name: self.wind_source.name(),
            wind_at_center: self.wind_source.field().sample(self.camera.center),
            climate: ui::ClimateUi {
                status: self.climate.status(),
                first_year: self.climate.first_year(),
                last_year: self.climate.last_year(),
                readout: self.climate.readout(self.camera.center.lat, self.camera.center.lon),
            },
            ocean: ui::OceanUi {
                waves_status: self.ocean.waves_status(),
                currents_status: self.ocean.currents_status(),
                wave_at_center: self.ocean.waves.as_ref().map(|w| {
                    let c = self.camera.center;
                    (
                        w.height.sample_nearest(c.lat, c.lon),
                        w.direction.sample_nearest(c.lat, c.lon),
                        w.period.sample_nearest(c.lat, c.lon),
                    )
                }),
                current_at_center: self
                    .ocean
                    .currents
                    .as_ref()
                    .map(|c| c.field.sample(self.camera.center)),
            },
            clock: &mut self.clock,
            selected: &mut self.selected,
        };
        let mut ships_ui = Some(ships_ui);
        let full = self.egui_ctx.run_pass(raw, |ctx| {
            if let Some(su) = ships_ui.take() {
                ui::draw(ctx, ui_state, camera, su);
            }
        });
        self.egui_state
            .handle_platform_output(&self.window, full.platform_output);
        let prims = self.egui_ctx.tessellate(full.shapes, full.pixels_per_point);

        // --- Acquire frame
        let frame = match self.gpu.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) => f,
            wgpu::CurrentSurfaceTexture::Suboptimal(f) => {
                self.gpu.reconfigure();
                f
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.gpu.reconfigure();
                return Ok(false);
            }
            other => {
                log::debug!("skipping frame: {other:?}");
                return Ok(false);
            }
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        // --- Globe
        let view_proj = self.camera.view_proj(self.gpu.aspect());
        self.globe.prepare(
            &self.gpu.queue,
            &GlobeFrame {
                view_proj,
                sun_dir: geo::subsolar_point(self.clock.unix).to_xyz(),
                lighting: self.ui.day_night,
                grid: self.ui.show_grid,
                grid_spacing_deg: self.ui.grid_spacing_deg,
                center: self.camera.center,
                morph: self.camera.morph(),
                waves_opacity: if self.ui.show_waves { self.ui.waves_opacity } else { 0.0 },
                climate_opacity: if self.ui.show_climate { self.ui.climate_opacity } else { 0.0 },
            },
        );

        self.wind_renderer.prepare(
            &self.gpu.device,
            &self.gpu.queue,
            &WindFrame {
                segments: &self.wind_segments,
                view_proj,
                center: self.camera.center,
                morph: self.camera.morph(),
                altitude: self.camera.altitude,
                viewport: [self.gpu.config.width as f32, self.gpu.config.height as f32],
                pixels_per_point: full.pixels_per_point,
                opacity: self.ui.wind_opacity,
                speed_per_stop: 5.0,
                width_pt: 1.4,
            },
        );
        self.current_renderer.prepare(
            &self.gpu.device,
            &self.gpu.queue,
            &WindFrame {
                segments: &self.current_segments,
                view_proj,
                center: self.camera.center,
                morph: self.camera.morph(),
                altitude: self.camera.altitude,
                viewport: [self.gpu.config.width as f32, self.gpu.config.height as f32],
                pixels_per_point: full.pixels_per_point,
                opacity: 0.9,
                speed_per_stop: 0.25,
                width_pt: 2.0,
            },
        );
        let selected_index = self.selected_index();
        let show_ships = self.ui.show_ships;
        self.ships_renderer.prepare(
            &self.gpu.device,
            &self.gpu.queue,
            &ShipsFrame {
                ships: if show_ships { self.ship_source.ships() } else { &[] },
                routes_version: if show_ships { self.ship_source.routes_version() } else { 0 },
                view_proj,
                center: self.camera.center,
                morph: self.camera.morph(),
                altitude: self.camera.altitude,
                viewport: [self.gpu.config.width as f32, self.gpu.config.height as f32],
                pixels_per_point: full.pixels_per_point,
                selected: selected_index,
                show_all_routes: self.ui.show_all_routes,
            },
        );

        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.gpu.config.width, self.gpu.config.height],
            pixels_per_point: full.pixels_per_point,
        };
        for (id, deltas) in &full.textures_delta.set {
            for delta in deltas {
                self.egui_renderer
                    .update_texture(&self.gpu.device, &self.gpu.queue, *id, delta);
            }
        }

        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        let egui_cmds = self.egui_renderer.update_buffers(
            &self.gpu.device,
            &self.gpu.queue,
            &mut encoder,
            &prims,
            &screen,
        );
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("globe"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(SPACE_COLOR),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.gpu.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            self.globe.draw(&mut pass);
            self.current_renderer.draw(&mut pass);
            self.wind_renderer.draw(&mut pass);
            if show_ships {
                self.ships_renderer.draw(&mut pass);
            }
        }
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("egui"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            self.egui_renderer
                .render(&mut pass.forget_lifetime(), &prims, &screen);
        }

        // --- Benchmark / screenshot bookkeeping
        self.frames += 1;
        let bench_done = opts.bench_frames.is_some_and(|n| self.frames >= n);
        if self.frames == 10 {
            self.bench_start = Some(now); // skip warm-up frames
        }
        let capture = if bench_done && opts.screenshot.is_some() && self.can_capture {
            Some(crate::render::capture::copy_to_buffer(
                &self.gpu.device,
                &mut encoder,
                &frame.texture,
            ))
        } else {
            None
        };

        self.gpu
            .queue
            .submit(egui_cmds.into_iter().chain([encoder.finish()]));
        self.window.pre_present_notify();
        self.gpu.queue.present(frame);
        for id in &full.textures_delta.free {
            self.egui_renderer.free_texture(id);
        }

        if bench_done {
            if let Some(start) = self.bench_start {
                let n = self.frames - 10;
                let secs = start.elapsed().as_secs_f64();
                log::info!(
                    "bench: {n} frames in {secs:.2} s = {:.1} FPS ({})",
                    n as f64 / secs,
                    self.ui.backend
                );
            }
            if let (Some(c), Some(path)) = (capture, &opts.screenshot) {
                c.save_bmp(&self.gpu.device, self.gpu.config.format, path)?;
                log::info!("screenshot saved to {}", path.display());
            }
        }
        Ok(bench_done)
    }
}

fn make_wind_source(choice: WindChoice, land: &land::LandTexture) -> Box<dyn WindSource> {
    let synthetic = SyntheticWind::new(land);
    match choice {
        WindChoice::Synthetic => Box::new(synthetic),
        #[cfg(not(target_arch = "wasm32"))]
        WindChoice::Gfs => Box::new(crate::layers::wind::gfs_source::GfsWind::new(synthetic)),
        #[cfg(target_arch = "wasm32")]
        WindChoice::Gfs => Box::new(synthetic),
    }
}

impl Running {
    fn selected_index(&self) -> Option<usize> {
        let id = self.selected?;
        self.ship_source.ships().iter().position(|s| s.id == id)
    }

    /// Nearest visible ship to a cursor position (physical pixels), within the pick radius.
    fn pick_ship(&self, x: f64, y: f64) -> Option<u32> {
        if !self.ui.show_ships {
            return None;
        }
        let (w, h) = (self.gpu.config.width as f32, self.gpu.config.height as f32);
        let vp = self.camera.view_proj(self.gpu.aspect());
        let (center, t, alt) = (self.camera.center, self.camera.morph(), self.camera.altitude);
        let radius = PICK_RADIUS_PT * self.egui_ctx.pixels_per_point();
        let mut best: Option<(f32, u32)> = None;
        for s in self.ship_source.ships() {
            if projection::visibility(s.position, center, t, alt) < 0.5 {
                continue;
            }
            let clip = vp * projection::project(s.position, center, t).extend(1.0);
            if clip.w <= 0.0 {
                continue;
            }
            let sx = (clip.x / clip.w + 1.0) * 0.5 * w;
            let sy = (1.0 - clip.y / clip.w) * 0.5 * h;
            let d = (sx - x as f32).hypot(sy - y as f32);
            if d <= radius && best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, s.id));
            }
        }
        best.map(|(_, id)| id)
    }
}
