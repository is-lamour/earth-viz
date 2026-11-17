// Ships (instanced arrows) and their routes (instanced screen-space line segments).
// projection.wgsl is prepended. Both are placed with the same morph as the globe surface,
// and hidden behind the globe's horizon analytically (no depth test needed).

struct Layer {
    view_proj: mat4x4<f32>,
    // x = center lon, y = center lat (radians), z = morph t, w = camera altitude.
    morph: vec4<f32>,
    // xy = viewport size in physical pixels, z = pixels per point, w = heading probe (radians).
    viewport: vec4<f32>,
    // x = selected ship index (-1 = none), y = show all routes (0/1), zw unused.
    selection: vec4<f32>,
};

@group(0) @binding(0) var<uniform> layer: Layer;
// Sailed distance (nm) per ship, laid out 1024 ships per row.
@group(0) @binding(1) var sailed_tex: texture_2d<f32>;

const OFFSCREEN: vec4<f32> = vec4<f32>(2.0, 2.0, 2.0, 1.0);

fn to_clip(lonlat: vec2<f32>) -> vec4<f32> {
    let rel = wrap_pi(lonlat.x - layer.morph.x);
    return layer.view_proj * vec4<f32>(morph_local(rel, lonlat.y, layer.morph.y, layer.morph.z), 1.0);
}

fn visibility(lonlat: vec2<f32>) -> f32 {
    let rel = wrap_pi(lonlat.x - layer.morph.x);
    return surface_visibility(rel, lonlat.y, layer.morph.y, layer.morph.z, layer.morph.w);
}

// Offset a clip-space position by a vector in physical pixels.
fn offset_px(clip: vec4<f32>, px: vec2<f32>) -> vec4<f32> {
    return vec4<f32>(clip.xy + px / (layer.viewport.xy * 0.5) * clip.w, clip.zw);
}

fn screen_px(clip: vec4<f32>) -> vec2<f32> {
    return clip.xy / clip.w * layer.viewport.xy * 0.5;
}

struct ColorOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
};

// ---------------------------------------------------------------- ships

struct ShipIn {
    @location(0) lonlat: vec2<f32>,
    @location(1) heading: f32,
    @location(2) size: f32,
    @location(3) color: vec4<f32>,
};

// Arrow pointing along +y: tip, left wing, notch, right wing (two triangles).
fn arrow_vertex(i: u32) -> vec2<f32> {
    switch i {
        case 0u, 3u: { return vec2<f32>(0.0, 1.0); }
        case 1u: { return vec2<f32>(-0.65, -0.8); }
        case 2u, 4u: { return vec2<f32>(0.0, -0.35); }
        default: { return vec2<f32>(0.65, -0.8); }
    }
}

@vertex
fn vs_ship(@builtin(vertex_index) vi: u32, inst: ShipIn) -> ColorOut {
    // 12 vertices per ship: a dark outline arrow (0..5), then the colored arrow (6..11).
    let outline = vi < 6u;
    let shape = arrow_vertex(vi % 6u);

    let c = to_clip(inst.lonlat);
    // Screen direction of the heading: project a point a little ahead along the course.
    let d = layer.viewport.w;
    let ahead = inst.lonlat + vec2<f32>(
        d * sin(inst.heading) / max(cos(inst.lonlat.y), 0.01),
        d * cos(inst.heading),
    );
    var dir = screen_px(to_clip(ahead)) - screen_px(c);
    if length(dir) < 1e-4 {
        dir = vec2<f32>(0.0, 1.0);
    }
    dir = normalize(dir);
    let right = vec2<f32>(dir.y, -dir.x);

    let size = inst.size * layer.viewport.z + select(0.0, 2.5 * layer.viewport.z, outline);
    let px = (dir * shape.y + right * shape.x) * size;

    var out: ColorOut;
    let vis = visibility(inst.lonlat);
    out.clip = select(offset_px(c, px), OFFSCREEN, vis < 0.01);
    let rgb = select(inst.color.rgb, vec3<f32>(0.02, 0.03, 0.05), outline);
    out.color = vec4<f32>(rgb, inst.color.a * vis * select(1.0, 0.85, outline));
    return out;
}

@fragment
fn fs_color(in: ColorOut) -> @location(0) vec4<f32> {
    return in.color;
}

// ---------------------------------------------------------------- routes

struct SegIn {
    @location(0) a: vec2<f32>,
    @location(1) b: vec2<f32>,
    // Distance along the route at a and b, nm.
    @location(2) dist: vec2<f32>,
    @location(3) ship: u32,
};

struct RouteOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) dist: f32,
    @location(1) @interpolate(flat) sailed: f32,
    @location(2) @interpolate(flat) selected: f32,
    @location(3) alpha: f32,
};

@vertex
fn vs_route(@builtin(vertex_index) vi: u32, seg: SegIn) -> RouteOut {
    // Quad corners: x picks the endpoint (0 = a, 1 = b), y the side of the line.
    var corner: vec2<f32>;
    switch vi {
        case 0u, 3u: { corner = vec2<f32>(0.0, -1.0); }
        case 1u: { corner = vec2<f32>(1.0, -1.0); }
        case 2u, 4u: { corner = vec2<f32>(1.0, 1.0); }
        default: { corner = vec2<f32>(0.0, 1.0); }
    }

    let selected = f32(seg.ship != 0xFFFFFFFFu && i32(seg.ship) == i32(layer.selection.x));
    let shown = max(layer.selection.y, selected);

    let ca = to_clip(seg.a);
    let cb = to_clip(seg.b);
    var dir = screen_px(cb) - screen_px(ca);
    if length(dir) < 1e-4 {
        dir = vec2<f32>(1.0, 0.0);
    }
    let normal = normalize(vec2<f32>(-dir.y, dir.x));
    let width = mix(1.5, 3.0, selected) * layer.viewport.z;

    let at_b = corner.x > 0.5;
    let base = select(ca, cb, at_b);
    let lonlat = select(seg.a, seg.b, at_b);

    // A segment that wraps around the map's left/right edge would span the whole map: hide it.
    let ra = wrap_pi(seg.a.x - layer.morph.x);
    let rb = wrap_pi(seg.b.x - layer.morph.x);
    let wraps = abs(ra - rb) > PI;

    var out: RouteOut;
    out.clip = select(offset_px(base, normal * corner.y * width * 0.5), OFFSCREEN, wraps || shown < 0.5);
    out.dist = select(seg.dist.x, seg.dist.y, at_b);
    // Shared (deduplicated) segments have no owner ship: nothing is drawn as sailed.
    let unowned = seg.ship == 0xFFFFFFFFu;
    let owner = select(seg.ship, 0u, unowned);
    let texel = vec2<i32>(i32(owner % 1024u), i32(owner / 1024u));
    out.sailed = select(textureLoad(sailed_tex, texel, 0).x, -1.0, unowned);
    out.selected = selected;
    out.alpha = visibility(lonlat);
    return out;
}

@fragment
fn fs_route(in: RouteOut) -> @location(0) vec4<f32> {
    let sailed = in.dist <= in.sailed;
    var color: vec4<f32>;
    if in.selected > 0.5 {
        color = select(vec4<f32>(1.0, 0.9, 0.45, 0.45), vec4<f32>(1.0, 0.85, 0.3, 1.0), sailed);
    } else {
        color = select(vec4<f32>(0.6, 0.75, 0.95, 0.16), vec4<f32>(0.75, 0.9, 1.0, 0.5), sailed);
    }
    return vec4<f32>(color.rgb, color.a * in.alpha);
}
