// Globe: a lat/lon grid mesh. The vertex carries (lon, lat) in radians so that the
// position can later be blended between sphere and Web Mercator plane (stage 2).

struct Globals {
    view_proj: mat4x4<f32>,
    // xyz = direction to the sun (world space), w = 1 if day/night lighting is on.
    sun: vec4<f32>,
    // x = grid on (0/1), y = grid spacing in degrees, z = encode gamma (0/1), w reserved.
    params: vec4<f32>,
};

@group(0) @binding(0) var<uniform> globals: Globals;
@group(0) @binding(1) var land_tex: texture_2d<f32>;
@group(0) @binding(2) var land_sampler: sampler;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) uv: vec2<f32>,
};

const PI: f32 = 3.14159265358979;

@vertex
fn vs_main(@location(0) lonlat: vec2<f32>) -> VsOut {
    let lon = lonlat.x;
    let lat = lonlat.y;
    // Same convention as geo.rs: +Y north, lon 0 at +Z, east towards +X.
    let p = vec3<f32>(cos(lat) * sin(lon), sin(lat), cos(lat) * cos(lon));
    var out: VsOut;
    out.clip = globals.view_proj * vec4<f32>(p, 1.0);
    out.normal = p;
    out.uv = vec2<f32>(lon / (2.0 * PI) + 0.5, 0.5 - lat / PI);
    return out;
}

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    return c * c; // cheap gamma 2.0 approximation
}

fn to_gamma(c: vec3<f32>) -> vec3<f32> {
    return sqrt(c);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    var color = to_linear(textureSample(land_tex, land_sampler, in.uv).rgb);

    // Day / night terminator.
    let n = normalize(in.normal);
    let ndl = dot(n, globals.sun.xyz);
    let day = smoothstep(-0.12, 0.12, ndl);
    let lit = mix(0.18, 1.0, day) * (0.85 + 0.15 * max(ndl, 0.0));
    color = color * mix(1.0, lit, globals.sun.w);

    // Graticule, anti-aliased with screen-space derivatives (computed unconditionally:
    // derivatives must be in uniform control flow).
    let deg = vec2<f32>((in.uv.x - 0.5) * 360.0, (0.5 - in.uv.y) * 180.0);
    let spacing = globals.params.y;
    let cell = abs(fract(deg / spacing + 0.5) - 0.5) * spacing; // distance to nearest line, deg
    let width = fwidth(deg);
    let lines = 1.0 - smoothstep(vec2<f32>(0.0), width * 1.2, cell);
    // Meridians converge at the poles: fade them out there.
    let lon_line = lines.x * smoothstep(88.0, 75.0, abs(deg.y));
    let grid = max(lon_line, lines.y) * globals.params.x;
    color = mix(color, vec3<f32>(0.85, 0.9, 1.0), grid * 0.45);

    // params.z = 1 when the target is a non-sRGB (gamma) surface and we must encode ourselves.
    return vec4<f32>(mix(color, to_gamma(color), globals.params.z), 1.0);
}
