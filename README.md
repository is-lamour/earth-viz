<div align="center">

# 🌍 earth-viz

**A live 3D globe that unfolds into a flat map, with real wind, waves, ocean currents,
climate data and shipping traffic on top.**

Written in Rust with `wgpu`. Runs at 60 FPS on integrated graphics. Uses only free, open data.

![Rust](https://img.shields.io/badge/Rust-stable-orange?logo=rust)
![wgpu](https://img.shields.io/badge/wgpu-30-blue)
![Platform](https://img.shields.io/badge/platform-Windows-lightgrey?logo=windows)
![License](https://img.shields.io/badge/license-MIT-green)

<img src="docs/screenshots/globe-wind.png" alt="Globe with real NOAA GFS wind particles and shipping lanes over the Atlantic" width="900">

</div>

---

## What it is

earth-viz is an interactive Earth viewer that brings global weather, the ocean and maritime
traffic into one smooth view. Spin the globe, zoom toward any point, and it unrolls into a
Web Mercator map with no jumps or reloads. Then turn on the layers you care about:

| Layer | What you see | Data |
|---|---|---|
| 💨 **Wind** | Thousands of flowing particles colored by speed, trails included | NOAA GFS 10 m analysis, refreshed every 6 h |
| 🌊 **Waves** | Significant wave height heatmap, plus direction and period at any point | NOAA GFS-Wave (WAVEWATCH III) |
| 🌀 **Currents** | Surface current particles that show eddies and the Gulf Stream | NOAA CoastWatch satellite altimetry |
| 🌡️ **Climate** | Annual surface temperature anomaly for any year from 1880 to today | NASA GISTEMP v4 |
| 🚢 **Ships** | Vessels sailing real sea lanes through Suez and Panama, with routes, speed and ETA | Simulated fleet, built for a live AIS feed |
| 🌗 **Day / night** | Terminator that follows the simulated clock | Computed |

Without a network connection it still works: it switches to a synthetic wind model
(trade winds, westerlies, drifting cyclones) and keeps everything else that is local.

## Screenshots

<table>
<tr>
<td width="50%"><img src="docs/screenshots/ship-selected.png" alt="Selected container ship on its Shanghai to New York route through the Panama Canal"></td>
<td width="50%"><img src="docs/screenshots/waves.png" alt="Wave height over the North Atlantic"></td>
</tr>
<tr>
<td><b>Ships.</b> Click any vessel to see its route, speed, course, distance sailed and ETA. The camera can follow it.</td>
<td><b>Waves.</b> Significant wave height from NOAA WAVEWATCH III. Here the North Atlantic winter storms show up clearly.</td>
</tr>
<tr>
<td><img src="docs/screenshots/currents.png" alt="Gulf Stream meanders and eddies shown with current particles"></td>
<td><img src="docs/screenshots/globe-to-map.png" alt="Globe halfway through unfolding into a flat map over the South China Sea"></td>
</tr>
<tr>
<td><b>Currents.</b> Gulf Stream meanders and eddies from satellite altimetry.</td>
<td><b>Globe → map.</b> Halfway through the unfold (t = 0.56) over the South China Sea, with wind on.</td>
</tr>
<tr>
<td><img src="docs/screenshots/climate-1910.png" alt="Temperature anomaly in 1910, mostly blue"></td>
<td><img src="docs/screenshots/climate-2024.png" alt="Temperature anomaly in 2024, mostly red"></td>
</tr>
<tr>
<td><b>Climate, 1910.</b> Annual anomaly vs the 1951–1980 baseline.</td>
<td><b>Climate, 2024.</b> The same view, 114 years later.</td>
</tr>
</table>

## Highlights

- **A seamless globe ↔ map morph.** Every vertex is computed both on the sphere and on the
  Mercator plane, and one shader blends them. Picking runs through a CPU copy of the same math,
  so clicks land correctly at any stage of the transition.
- **Built for weak GPUs.** Ships, routes and wind trails are each drawn in one instanced draw call.
  Particles run on the CPU because WebGL2 has no compute shaders, so the browser port stays
  possible. DX12 and OpenGL backends are both supported.
- **No paid APIs and no C dependencies.** GRIB2 (including JPEG2000) and OPeNDAP are decoded in
  pure Rust. Downloads run in background threads and are cached on disk, and the app falls back
  gracefully when a server is down.
- **Stays fast.** It holds 60 FPS with 30,000 wind particles on Intel UHD integrated graphics,
  and about 48 FPS with 20,000 ships plus 15,000 particles.

## Quick start

Requirements:
- [Rust](https://rustup.rs/) stable (MSVC toolchain on Windows)
- Visual Studio Build Tools with the **Desktop development with C++** workload, which provides `link.exe`

```sh
git clone https://github.com/is-lamour/earth-viz.git
cd earth-viz
cargo run --release
```

The first launch downloads about 2 MB of wind and wave data. Currents and climate data load
when you turn those layers on. Everything is cached in `%LOCALAPPDATA%\earth-viz\cache`.

## Controls

| Action | How |
|---|---|
| Rotate the globe / pan the map | Drag with the left mouse button (with inertia) |
| Zoom | Mouse wheel, toward the cursor. Below zoom 3 you see a globe, between 3 and 5 it flattens, above 5 it is a flat map |
| Select a ship | Click it. The **Ship** panel shows details and a *Follow with camera* option |
| Layers, time speed | The main panel: graticule, day/night, wind, ocean, climate, ships, simulation speed from pause to ×10k |

## Command-line options

| Flag / env | Meaning |
|---|---|
| `--offline` | No network access: synthetic wind, no waves or currents |
| `--waves`, `--currents`, `--no-wind` | Turn layers on or off at start |
| `--climate YEAR` | Show the temperature anomaly for YEAR at start |
| `--synthetic-wind` | Start with the synthetic wind model |
| `--view LAT,LON,KM` | Start the camera above a point at the given altitude in km |
| `--ships N` | Number of simulated ships (default 40) |
| `--select ID` / `--follow` | Preselect a ship / keep the camera on it |
| `--wind-particles N` | Number of wind particles (default 8000, up to 30000 in the UI) |
| `--time-speed X` | Initial simulation speed (simulated seconds per real second) |
| `--gl` | Force the OpenGL backend (for old or weak GPUs) |
| `WGPU_BACKEND=vulkan\|dx12\|gl` | Choose the backend through the environment |
| `--bench N` | Render N frames, log the average FPS and exit |
| `--screenshot out.bmp` | Render 120 frames (or `--bench N`), save the last one and exit |
| `RUST_LOG=debug` | More logging |

The screenshots above were made with these flags, for example:

```sh
cargo run --release -- --select 7 --follow --view 0,0,5000 --bench 600 --screenshot ship.bmp
```

The default backend order on Windows is DX12, then OpenGL. Vulkan is opt-in because some
Intel UHD Vulkan drivers crash during device creation.

## Under the hood

```
src/
├── app.rs          window, event loop, frame orchestration, ship picking
├── camera.rs       orbit camera: drag, inertia, zoom anchored at the cursor
├── projection.rs   CPU mirror of the globe ↔ map morph
├── geo.rs          lat/lon ↔ xyz ↔ Mercator, great circles, subsolar point
├── render/         wgpu pipelines and WGSL shaders (globe, ships, particles)
├── data/           HTTP fetch + disk cache, GFS / GFS-Wave / CoastWatch / GISTEMP decoders
├── layers/         wind (real + synthetic + particles), ocean, climate, ships + sea-lane graph
├── sim.rs          simulation clock
└── ui.rs           egui panels
```

Stack: **wgpu 30**, **winit 0.30**, **egui 0.37**, `glam`, `grib` (pure-Rust GRIB2), `ureq`.

More documentation:
- [docs/code-layout.md](docs/code-layout.md): a module-by-module map of the code (English)
- [docs/](docs/README.md): product overview, user guide, data sources, architecture and
  development notes (Russian)

## Data sources and licenses

| Data | Source | License |
|---|---|---|
| Land polygons | [Natural Earth](https://www.naturalearthdata.com/) 1:110m (embedded) | Public domain |
| Wind | [NOAA NCEP GFS](https://www.nco.ncep.noaa.gov/pmb/products/gfs/) 1° analysis, 10 m, via [NOMADS](https://nomads.ncep.noaa.gov/) | Public domain (US Gov) |
| Waves | [NOAA GFS-Wave / WAVEWATCH III](https://polar.ncep.noaa.gov/waves/) 0.25° via NOMADS | Public domain (US Gov) |
| Currents | [NOAA CoastWatch](https://coastwatch.noaa.gov/) ERDDAP `nesdisSSH1day` (geostrophic, from altimetry) | Public domain (US Gov) |
| Temperature anomalies | [NASA GISS GISTEMP v4](https://data.giss.nasa.gov/gistemp/) via [NOAA PSL](https://psl.noaa.gov/data/gridded/data.gistemp.html) | Public domain (US Gov) |
| Ports and sea lanes | Approximate positions entered by hand | — |
| Ships | Simulated (fictional names and movement) | — |

Notes: the wind is the latest analysis cycle, so the simulated clock does not change it.
The currents dataset lags real time by several weeks.

## Roadmap

- [x] Globe with land mask, graticule, day/night
- [x] Smooth globe → flat map transition
- [x] Ships and routes on a real sea-lane network
- [x] Wind particles (real NOAA GFS + synthetic fallback)
- [x] Waves and ocean currents
- [x] Climate anomalies by year
- [ ] Browser build (WASM / WebGL2)
- [ ] Live AIS ship positions (the `ShipSource` trait is ready for it)

## License

The code is released under the [MIT License](LICENSE). The data used at runtime comes from the
public-domain sources listed above.
