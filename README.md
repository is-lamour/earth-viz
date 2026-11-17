# earth-viz

A 3D globe in Rust (wgpu + winit + egui) that will smoothly unfold into a flat
Web Mercator map when zoomed in, with data layers on top (ships, wind, waves, currents, climate).
It targets native Windows now and the browser (WASM/WebGL2) later.

Status: **stage 1 (globe)** and **stage 2 (globe → flat map)** are done. See `TASK.md` for the roadmap.

## Build and run

Requirements:
- Rust stable (MSVC toolchain on Windows).
- Visual Studio Build Tools with the "Desktop development with C++" workload. It provides `link.exe`.

```
cargo run --release
```

Controls: drag with the left mouse button to rotate the globe or pan the map (with inertia).
The wheel zooms toward the cursor. Below zoom 3 you see a globe. Between zoom 3 and 5 it
flattens smoothly, and above zoom 5 it is a flat Web Mercator map (latitude limited to ±85°).
The egui panel toggles the graticule and the day/night terminator and shows the current mode.

Options:

| Flag / env | Meaning |
|---|---|
| `--gl` | Force the OpenGL backend (fallback path for weak or old GPUs) |
| `WGPU_BACKEND=vulkan\|dx12\|gl` | Choose the backend through the environment |
| `--bench N` | Render N frames, log the average FPS and exit |
| `--screenshot out.bmp` | Render 120 frames, save the last one as BMP and exit |
| `--view LAT,LON,KM` | Start the camera above a point at the given altitude in km |
| `RUST_LOG=debug` | More logging |

Default backend order on Windows is DX12, then OpenGL. Vulkan is opt-in (`WGPU_BACKEND=vulkan`)
because the Intel UHD Vulkan driver on the dev machine crashes during device creation.

Measured on Intel UHD Graphics (integrated), 1600×1000: about 60 FPS (vsync) on both DX12 and GL.

## Code layout

- `src/lib.rs`: `run()` entry point. `src/main.rs` is a thin wrapper.
- `src/app.rs`: window, event loop (`winit` 0.30 `ApplicationHandler`), frame orchestration.
- `src/render/`: wgpu context (`mod.rs`), globe pipeline and shader (`globe.rs`, `globe.wgsl`).
  One mesh, one shader: each vertex is computed on the sphere and on the Mercator plane and blended by `t`.
- `src/projection.rs`: globe ↔ map morph math (CPU mirror of the vertex shader).
  Positions are in a local frame around the camera center, so the sphere and the map agree
  near the center and the transition has no jumps.
- `src/camera.rs`: camera above the center point. Drag/inertia, smoothed zoom anchored at the cursor.
- `src/geo.rs`: lat/lon ↔ xyz ↔ Mercator, subsolar point.
- `src/data/land.rs`: GeoJSON parsing and anti-aliased scanline rasterization into a 2048×1024 land-coverage mask.
  The shader thresholds the filtered mask, so coastlines stay smooth when zoomed in.
- `src/ui.rs`: egui panel.

Dependencies: wgpu 30, winit 0.30.13, egui/egui-wgpu/egui-winit 0.37. These versions are mutually compatible.

## Data sources and licenses

| Data | Source | License |
|---|---|---|
| Land polygons `assets/ne_110m_land.geojson` | [Natural Earth](https://www.naturalearthdata.com/) 1:110m | Public domain |

The data is embedded into the binary with `include_str!`. No network access is needed at runtime.
