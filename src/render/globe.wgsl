// Globe / flat map (projection.wgsl is prepended). One mesh, one shader: every vertex is computed both on the sphere and on
// the Web Mercator plane (in the local frame around the camera center, see projection.rs)
// and blended with `morph.z` = t (0 = globe, 1 = map).
//
// The mesh stores (longitude RELATIVE to the center, latitude) in radians, so the mesh seam
// is always on the far side (on the map: at the left/right edges, ±180° from the center).

struct Globals {
    view_proj: mat4x4<f32>,
    // xyz = direction to the sun (geographic frame), w = 1 if day/night lighting is on.
    sun: vec4<f32>,
    // x = grid on (0/1), y = grid spacing in degrees, z = encode gamma (0/1), w reserved.
    params: vec4<f32>,
    // x = center lon, y = center lat (radians), z = morph t, w reserved.
    morph: vec4<f32>,
    // x = wave overlay opacity, y = wave height (m) that maps to 1.0 in the texture,
    // z = temperature anomaly overlay opacity, w = anomaly range (°C) mapped to 0..1 as ±w.
    overlay: vec4<f32>,
};

@group(0) @binding(0) var<uniform> globals: Globals;
@group(0) @binding(1) var land_tex: texture_2d<f32>;
@group(0) @binding(2) var land_sampler: sampler;
// R = wave height / overlay.y, G = valid (ocean) mask; bilinear filtering keeps R/G exact.
@group(0) @binding(3) var wave_tex: texture_2d<f32>;
// R = (anomaly + range) / (2 range), G = valid mask.
@group(0) @binding(4) var climate_tex: texture_2d<f32>;

// Temperature anomaly (°C) -> diverging color (linear space): blue = colder, red = warmer.
fn anomaly_color(a: f32) -> vec3<f32> {
    let stops = array<vec4<f32>, 9>(
        vec4<f32>(-4.0, 0.10, 0.15, 0.55),
        vec4<f32>(-2.0, 0.25, 0.45, 0.85),
        vec4<f32>(-1.0, 0.55, 0.75, 0.95),
        vec4<f32>(-0.25, 0.92, 0.95, 0.98),
        vec4<f32>(0.25, 0.98, 0.95, 0.88),
        vec4<f32>(1.0, 1.00, 0.80, 0.45),
        vec4<f32>(2.0, 0.98, 0.50, 0.25),
        vec4<f32>(3.0, 0.85, 0.20, 0.15),
        vec4<f32>(4.5, 0.55, 0.05, 0.10),
    );
    var c = stops[8].yzw;
    if a <= stops[0].x {
        c = stops[0].yzw;
    } else {
        for (var i = 0u; i < 8u; i++) {
            if a < stops[i + 1u].x {
                let f = (a - stops[i].x) / (stops[i + 1u].x - stops[i].x);
                c = mix(stops[i].yzw, stops[i + 1u].yzw, f);
                break;
            }
        }
    }
    return c * c;
}

// Significant wave height (m) -> color (linear space).
fn wave_color(h: f32) -> vec3<f32> {
    let stops = array<vec4<f32>, 8>(
        vec4<f32>(0.0, 0.10, 0.20, 0.45),
        vec4<f32>(1.0, 0.00, 0.40, 0.65),
        vec4<f32>(2.0, 0.00, 0.62, 0.60),
        vec4<f32>(3.0, 0.35, 0.78, 0.25),
        vec4<f32>(4.5, 0.95, 0.85, 0.15),
        vec4<f32>(6.0, 1.00, 0.50, 0.10),
        vec4<f32>(8.0, 0.88, 0.15, 0.12),
        vec4<f32>(11.0, 0.75, 0.15, 0.65),
    );
    var c = stops[7].yzw;
    for (var i = 0u; i < 7u; i++) {
        if h < stops[i + 1u].x {
            let f = clamp((h - stops[i].x) / (stops[i + 1u].x - stops[i].x), 0.0, 1.0);
            c = mix(stops[i].yzw, stops[i + 1u].yzw, f);
            break;
        }
    }
    return c * c; // sRGB-ish -> linear
}

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) geo_normal: vec3<f32>,
    @location(1) uv: vec2<f32>,
    // x = latitude (radians), y = Mercator y. Both are interpolated so the fragment shader can
    // recover the exact latitude on the flat map (Mercator y is not linear in latitude).
    @location(2) lat_merc: vec2<f32>,
};

// Linear-space colors (squares of the sRGB-ish values 22,58,102 / 86,128,70 / 225,232,238).
const OCEAN_COLOR: vec3<f32> = vec3<f32>(0.0074, 0.0517, 0.1600);
const LAND_COLOR: vec3<f32> = vec3<f32>(0.1137, 0.2520, 0.0754);
const ICE_COLOR: vec3<f32> = vec3<f32>(0.7785, 0.8277, 0.8711);
@vertex
fn vs_main(@location(0) rel_lonlat: vec2<f32>) -> VsOut {
    let rel = rel_lonlat.x;
    let lat = rel_lonlat.y;
    let lonc = globals.morph.x;
    let latc = globals.morph.y;
    let t = globals.morph.z;

    let pos = morph_local(rel, lat, latc, t); // see projection.wgsl

    let lon = rel + lonc; // may leave [-π, π]; the texture repeats horizontally
    var out: VsOut;
    out.clip = globals.view_proj * vec4<f32>(pos, 1.0);
    // Geographic normal (same convention as geo.rs) for day/night lighting.
    out.geo_normal = vec3<f32>(cos(lat) * sin(lon), sin(lat), cos(lat) * cos(lon));
    out.uv = vec2<f32>(lon / (2.0 * PI) + 0.5, 0.5 - lat / PI);
    out.lat_merc = vec2<f32>(lat, mercator_y(lat));
    return out;
}

fn to_gamma(c: vec3<f32>) -> vec3<f32> {
    return sqrt(c);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    // On the map, take latitude from the interpolated Mercator y (exact), on the globe from
    // the interpolated latitude; blend in between like the geometry does.
    let lat_map = 2.0 * atan(exp(in.lat_merc.y)) - PI / 2.0;
    let lat = mix(in.lat_merc.x, lat_map, globals.morph.z);
    let uv = vec2<f32>(in.uv.x, 0.5 - lat / PI);
    // Land coverage (bilinear) thresholded at 0.5 with a ~1px soft edge: smooth coastlines
    // at any magnification instead of blocky texels.
    let cov = textureSample(land_tex, land_sampler, uv).r;
    let aa = max(fwidth(cov), 1e-4);
    let land = smoothstep(0.5 - aa, 0.5 + aa, cov);
    // Ice: Antarctica and the high Arctic.
    let lat_deg = degrees(lat);
    let ice = max(smoothstep(-58.0, -64.0, lat_deg), smoothstep(73.0, 78.0, lat_deg));
    let land_color = mix(LAND_COLOR, ICE_COLOR, ice);
    var color = mix(OCEAN_COLOR, land_color, land);

    // Day / night terminator.
    let n = normalize(in.geo_normal);
    let ndl = dot(n, globals.sun.xyz);
    let day = smoothstep(-0.12, 0.12, ndl);
    let lit = mix(0.18, 1.0, day) * (0.85 + 0.15 * max(ndl, 0.0));
    color = color * mix(1.0, lit, globals.sun.w);
    // Data overlays are dimmed only slightly at night so their colors stay readable.
    let overlay_lit = mix(1.0, max(lit, 0.7), globals.sun.w);

    // Wave height overlay over the ocean.
    let wv = textureSample(wave_tex, land_sampler, uv).rg;
    let wave_h = select(0.0, wv.r / max(wv.g, 1e-3) * globals.overlay.y, wv.g > 0.01);
    let wave_a = globals.overlay.x * smoothstep(0.15, 0.6, wv.g) * (1.0 - land);
    color = mix(color, wave_color(wave_h) * overlay_lit, wave_a);

    // Temperature anomaly overlay (land and ocean). Nearest-looking 2° cells are fine here;
    // bilinear filtering gives smooth transitions.
    let cv = textureSample(climate_tex, land_sampler, uv).rg;
    let anom = (cv.r / max(cv.g, 1e-3) * 2.0 - 1.0) * globals.overlay.w;
    let clim_a = globals.overlay.z * smoothstep(0.2, 0.7, cv.g);
    color = mix(color, anomaly_color(anom) * overlay_lit, clim_a);
    // Thin dark coastline under data overlays, so geography stays readable.
    let coast = 1.0 - smoothstep(0.0, 1.5 * aa, abs(cov - 0.5));
    color = color * (1.0 - 0.6 * coast * max(clim_a, wave_a));


    // Graticule, anti-aliased with screen-space derivatives (computed unconditionally:
    // derivatives must be in uniform control flow). 360 is a multiple of every allowed
    // spacing, so longitudes outside [-180, 180] still land on the right lines.
    let deg = vec2<f32>((uv.x - 0.5) * 360.0, lat_deg);
    let spacing = globals.params.y;
    let cell = abs(fract(deg / spacing + 0.5) - 0.5) * spacing; // distance to nearest line, deg
    let width = fwidth(deg);
    let lines = 1.0 - smoothstep(vec2<f32>(0.0), width * 1.2, cell);
    // Meridians converge at the poles on the globe: fade them out there.
    let lon_line = lines.x * smoothstep(88.0, 75.0, abs(deg.y));
    let grid = max(lon_line, lines.y) * globals.params.x;
    color = mix(color, vec3<f32>(0.85, 0.9, 1.0), grid * 0.45);

    // params.z = 1 when the target is a non-sRGB (gamma) surface and we must encode ourselves.
    return vec4<f32>(mix(color, to_gamma(color), globals.params.z), 1.0);
}
