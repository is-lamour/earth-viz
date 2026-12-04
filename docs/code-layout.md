# Code layout

A module-by-module map of the source tree. For a deeper walkthrough (in Russian) see [architecture.md](architecture.md).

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

