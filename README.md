# earth-viz

A 3D globe in Rust (wgpu + winit + egui) that will smoothly unfold into a flat
Web Mercator map when zoomed in, with data layers on top (ships, wind, waves, currents, climate).
It targets native Windows now and the browser (WASM/WebGL2) later.

Status: stages 1–6 are done: **globe**, **globe → flat map**, **test ships and routes**,
**wind particles** (real NOAA GFS wind, or a synthetic field offline), **waves and currents**
(NOAA data), **climate** (NASA GISTEMP temperature anomalies by year). See `TASK.md` for the roadmap.

Detailed documentation (in Russian) is in [`docs/`](docs/README.md): product overview,
user guide, data sources, architecture and development notes.

## Build and run

Requirements:
- Rust stable (MSVC toolchain on Windows).
- Visual Studio Build Tools with the "Desktop development with C++" workload. It provides `link.exe`.

```
cargo run --release
```

Controls:
- Drag with the left mouse button to rotate the globe or pan the map (with inertia).
- The wheel zooms toward the cursor. Below zoom 3 you see a globe. Between zoom 3 and 5 it
  flattens smoothly, and above zoom 5 it is a flat Web Mercator map (latitude limited to ±85°).
- Click a ship to select it. Its route is highlighted and the "Ship" panel shows name, speed,
  course, sailed distance and ETA. "Follow with camera" keeps the ship centered.
- The main panel toggles the graticule, day/night, wind particles, ships and routes, and sets
  the simulation speed (pause, ×1 … ×10k). Day/night and the wind field follow the simulated clock.
  The Wind section shows wind speed and direction at the view center and the color scale.
- The Ocean section turns on the wave height overlay and current particles, and shows waves
  (height, direction, period) and current at the view center. Both are off by default.
- The Climate section shows the annual surface temperature anomaly vs 1951–1980 for a year from
  1880 to the latest one (slider plus `<` `>` buttons), the global mean and the value at the view
  center. Each year is downloaded on first use (10–20 s, the server is slow) and then cached.

Options:

| Flag / env | Meaning |
|---|---|
| `--gl` | Force the OpenGL backend (fallback path for weak or old GPUs) |
| `WGPU_BACKEND=vulkan\|dx12\|gl` | Choose the backend through the environment |
| `--bench N` | Render N frames, log the average FPS and exit |
| `--screenshot out.bmp` | Render 120 frames, save the last one as BMP and exit |
| `--view LAT,LON,KM` | Start the camera above a point at the given altitude in km |
| `--ships N` | Number of test ships (default 40) |
| `--select ID` | Preselect a ship by id |
| `--offline` | No network access: synthetic wind, no waves or currents |
| `--waves`, `--currents`, `--no-wind` | Layers on/off at start |
| `--climate YEAR` | Show the temperature anomaly for YEAR at start |
| `--synthetic-wind` | Start with the synthetic wind (no network access) |
| `--wind-particles N` | Number of wind particles (default 8000, up to 30000 in the UI) |
| `--time-speed X` | Initial simulation speed (simulated seconds per real second) |
| `RUST_LOG=debug` | More logging |

Default backend order on Windows is DX12, then OpenGL. Vulkan is opt-in (`WGPU_BACKEND=vulkan`)
because the Intel UHD Vulkan driver on the dev machine crashes during device creation.

Measured on Intel UHD Graphics (integrated), 1600×1000, about 60 FPS (vsync) on both DX12 and GL
with the defaults (40 ships, 8000 wind particles). DX12 holds 60 FPS up to 30,000 particles.
GL drops to about 57 FPS at 15–20k particles and 42 FPS at 30k. 20,000 ships plus 15,000 particles
run at about 48 FPS. All layers together (wind, waves, currents, 40 ships) run at 60 FPS on DX12
and about 58 FPS on GL.

## Code layout

- `src/lib.rs`: `run()` entry point. `src/main.rs` is a thin wrapper.
- `src/app.rs`: window, event loop (`winit` 0.30 `ApplicationHandler`), frame orchestration, ship picking.
- `src/render/`:
  - `mod.rs`: wgpu context.
  - `projection.wgsl`: the globe ↔ map morph, shared by all shaders.
  - `globe.rs` / `globe.wgsl`: one mesh, one shader; each vertex is computed on the sphere and on
    the Mercator plane and blended by `t`.
  - `ships.rs` / `ships.wgsl`: ships as instanced arrows (one draw call), routes as instanced
    screen-space line segments (one draw call). Sailed distance per ship comes from a small
    texture. Points behind the globe's horizon are hidden analytically.
- `src/projection.rs`: CPU mirror of the morph (used for picking). Positions are in a local frame
  around the camera center, so the sphere and the map agree near the center and the transition
  has no jumps.
- `src/camera.rs`: camera above the center point. Drag/inertia, smoothed zoom anchored at the cursor.
- `src/geo.rs`: lat/lon ↔ xyz ↔ Mercator, great-circle distance/interpolation/bearing, subsolar point.
- `src/data/land.rs`: GeoJSON parsing and anti-aliased scanline rasterization into a 2048×1024
  land-coverage mask. The shader thresholds the filtered mask, so coastlines stay smooth when zoomed in.
- `src/layers/ships/`:
  - `mod.rs`: `Ship` and the `ShipSource` trait. A live AIS source (e.g. AISStream.io) can
    implement the same trait instead of the generator.
  - `sea_routes.rs`: a hand-made sea-lane network (ports, capes, straits, Suez and Panama canals).
    Routes are shortest paths over great-circle edges. A test checks that no open-water edge
    crosses land in the Natural Earth mask.
  - `test_ships.rs`: `TestShips`, fictional ships on 29 real lanes. They sail, wait 12 h in port
    and sail back.
- `src/layers/wind/`:
  - `mod.rs`: `WindField`, a 1°×1° u/v grid in the same shape as GFS / Open-Meteo data, with
    bilinear sampling. Also the `WindSource` trait, which a real data source will implement.
  - `synthetic.rs`: `SyntheticWind` with trade winds, westerlies, polar easterlies, drifting
    meanders and six cyclones (counter-clockwise in the north, clockwise in the south), and
    weaker wind over land. The grid is recomputed every 15 simulated minutes.
  - `gfs_source.rs`: `GfsWind`, the latest NOAA GFS analysis. It downloads in a background thread,
    shows the synthetic field until the data arrives (or if the download fails), and checks for a
    newer cycle every 30 minutes.
  - `particles.rs`: flow particles with trails, simulated on the CPU (WebGL2 has no compute
    shaders). Particles live in a cap that covers the current view, so density and on-screen
    speed don't depend on zoom.
- `src/render/wind.rs` / `wind.wgsl`: all particle trail segments in one instanced draw, colored by speed.
- `src/data/fetch.rs`: shared HTTP GET (gzip, timeout, size limit), cache directory, and
  `Fetcher`, a background job that refreshes periodically and retries after errors.
- `src/data/waves.rs`: NOAA GFS-Wave (WAVEWATCH III) 0.25° analysis: significant wave height,
  peak direction and period. GRIB2 with JPEG2000 packing, decoded in pure Rust (`hayro`), binned
  to 0.5°, ~1.8 MB per 6-hourly cycle.
- `src/data/currents.rs`: geostrophic surface currents (ugos/vgos) from the NOAA CoastWatch
  ERDDAP dataset `nesdisSSH1day`. The query uses stride 4 (~1°), and u and v are fetched in
  parallel. The dataset lags real time by several weeks. The server is slow (~40 s on first
  load), so data is cached for 12 h.
- `src/data/climate.rs`: NASA GISTEMP v4 (1200 km, land+ocean, 2°) through the NOAA PSL OPeNDAP
  mirror (data.giss.nasa.gov was unreachable from the dev machine). It requests only the 12 months
  of a year (~780 KB, binary `.dods`, parsed by hand), averages them per cell, and caches the
  annual grid on disk.
- `src/layers/climate.rs`: loads the selected year on demand (one request at a time, the latest
  wish wins); the globe shader draws it as a diverging blue–red overlay with a thin coastline.
- `src/data/grid.rs`: scalar lat/lon grid and binning of scattered points (circular mean for directions).
- `src/layers/ocean.rs`: ocean layer state; waves go to the globe shader as an overlay texture
  (height + ocean mask, so coastlines blend cleanly), and currents reuse the particle system.
- `src/data/gfs.rs`: picks the GFS cycle (runs every 6 h, published ~4 h later, falls back to
  older cycles) and downloads only 10 m UGRD/VGRD at 1° through the NOMADS GRIB filter
  (~150 KB per cycle). It keeps the file in a disk cache and decodes GRIB2 with the `grib` crate
  (pure Rust, no C libraries). Cache: `%LOCALAPPDATA%\earth-viz\cache` on Windows; only the
  current cycle is kept.
- `src/sim.rs`: simulation clock and UTC formatting.
- `src/ui.rs`: egui panels.

With many ships (over 100k route segments) identical routes are drawn once, and only the selected
ship's route shows the sailed/remaining split. With few ships every route shows it.

Dependencies: wgpu 30, winit 0.30.13, egui/egui-wgpu/egui-winit 0.37. These versions are mutually compatible.

## Data sources and licenses

| Data | Source | License |
|---|---|---|
| Land polygons `assets/ne_110m_land.geojson` | [Natural Earth](https://www.naturalearthdata.com/) 1:110m | Public domain |
| Port and sea-lane coordinates | Approximate positions entered by hand | — |
| Ships | Generated (fictional names, simulated movement) | — |
| Wind (real) | [NOAA NCEP GFS](https://www.nco.ncep.noaa.gov/pmb/products/gfs/) 1° analysis, 10 m wind, via [NOMADS](https://nomads.ncep.noaa.gov/) | Public domain (US government work) |
| Wind (offline) | Synthetic, generated at runtime | — |
| Waves | [NOAA NCEP GFS-Wave (WAVEWATCH III)](https://polar.ncep.noaa.gov/waves/) 0.25° analysis via NOMADS | Public domain (US government work) |
| Temperature anomalies | [NASA GISS GISTEMP v4](https://data.giss.nasa.gov/gistemp/), distributed by [NOAA PSL](https://psl.noaa.gov/data/gridded/data.gistemp.html) | Public domain (US government work) |
| Currents | [NOAA CoastWatch](https://coastwatch.noaa.gov/) ERDDAP `nesdisSSH1day`, geostrophic currents from satellite altimetry | Public domain (US government work) |

Land and routes are embedded into the binary. Network access is used only for wind, waves,
currents and climate data (native build, HTTPS via `ureq`). Without network the app falls back to the synthetic
wind and shows waves/currents as unavailable.
Wind is the analysis for the latest cycle; the simulated clock does not change it.
