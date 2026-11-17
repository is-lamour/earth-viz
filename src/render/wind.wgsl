// Flow particle trails (wind, ocean currents): instanced screen-space segments.
// projection.wgsl is prepended.

struct WindUniform {
    view_proj: mat4x4<f32>,
    // x = center lon, y = center lat (radians), z = morph t, w = camera altitude.
    morph: vec4<f32>,
    // xy = viewport size in physical pixels, z = pixels per point, w = opacity.
    viewport: vec4<f32>,
    // x = speed (m/s) per color stop, y = line width in points.
    style: vec4<f32>,
};

@group(0) @binding(0) var<uniform> wind: WindUniform;

struct SegIn {
    @location(0) a: vec2<f32>,
    @location(1) b: vec2<f32>,
    // x = wind speed (m/s), y = alpha.
    @location(2) speed_alpha: vec2<f32>,
};

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
};

fn to_clip(lonlat: vec2<f32>) -> vec4<f32> {
    let rel = wrap_pi(lonlat.x - wind.morph.x);
    return wind.view_proj * vec4<f32>(morph_local(rel, lonlat.y, wind.morph.y, wind.morph.z), 1.0);
}

fn screen_px(clip: vec4<f32>) -> vec2<f32> {
    return clip.xy / clip.w * wind.viewport.xy * 0.5;
}

// Speed color ramp (m/s): calm blue -> cyan -> green -> yellow -> orange -> magenta.
fn speed_color(s: f32) -> vec3<f32> {
    let stops = array<vec3<f32>, 6>(
        vec3<f32>(0.45, 0.6, 1.0),
        vec3<f32>(0.4, 0.95, 1.0),
        vec3<f32>(0.5, 1.0, 0.5),
        vec3<f32>(1.0, 0.95, 0.4),
        vec3<f32>(1.0, 0.55, 0.25),
        vec3<f32>(1.0, 0.35, 0.8),
    );
    let x = clamp(s / wind.style.x, 0.0, 4.999); // e.g. one stop every 5 m/s for wind
    let i = u32(floor(x));
    return mix(stops[i], stops[i + 1u], fract(x));
}

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, seg: SegIn) -> Out {
    var corner: vec2<f32>;
    switch vi {
        case 0u, 3u: { corner = vec2<f32>(0.0, -1.0); }
        case 1u: { corner = vec2<f32>(1.0, -1.0); }
        case 2u, 4u: { corner = vec2<f32>(1.0, 1.0); }
        default: { corner = vec2<f32>(0.0, 1.0); }
    }
    let ca = to_clip(seg.a);
    let cb = to_clip(seg.b);
    var dir = screen_px(cb) - screen_px(ca);
    if length(dir) < 1e-4 {
        dir = vec2<f32>(1.0, 0.0);
    }
    let normal = normalize(vec2<f32>(-dir.y, dir.x));
    let at_b = corner.x > 0.5;
    let base = select(ca, cb, at_b);
    let lonlat = select(seg.a, seg.b, at_b);
    let width = wind.style.y * wind.viewport.z;
    let off = normal * corner.y * width * 0.5;

    let rel = wrap_pi(lonlat.x - wind.morph.x);
    let vis = surface_visibility(rel, lonlat.y, wind.morph.y, wind.morph.z, wind.morph.w);
    let wraps = abs(wrap_pi(seg.a.x - wind.morph.x) - wrap_pi(seg.b.x - wind.morph.x)) > PI;

    var out: Out;
    let clip = vec4<f32>(base.xy + off / (wind.viewport.xy * 0.5) * base.w, base.zw);
    // Only per-segment conditions may move vertices off screen; per-vertex visibility fades
    // via alpha (moving a single vertex would stretch the quad across the screen).
    out.clip = select(clip, vec4<f32>(2.0, 2.0, 2.0, 1.0), wraps);
    out.color = vec4<f32>(speed_color(seg.speed_alpha.x), seg.speed_alpha.y * vis * wind.viewport.w);
    return out;
}

@fragment
fn fs_main(in: Out) -> @location(0) vec4<f32> {
    return in.color;
}
