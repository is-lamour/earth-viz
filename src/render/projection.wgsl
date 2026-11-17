// Shared globe <-> map projection (prepended to other shaders). Mirrors src/projection.rs.
// Local frame around the camera center: x east, y north, z up; the center is at the origin.

const PI: f32 = 3.14159265358979;
const MAX_LAT: f32 = 1.48442223; // 85.0511° in radians, Web Mercator limit

fn mercator_y(lat: f32) -> f32 {
    let l = clamp(lat, -MAX_LAT, MAX_LAT);
    return log(tan(PI / 4.0 + l / 2.0));
}

// Wrap an angle (radians) to [-π, π).
fn wrap_pi(x: f32) -> f32 {
    return x - 2.0 * PI * floor((x + PI) / (2.0 * PI));
}

// Unit sphere rotated so the center (rel lon 0, lat latc) is at (0,0,1), shifted to the origin.
fn sphere_local(rel: f32, lat: f32, latc: f32) -> vec3<f32> {
    let x = cos(lat) * sin(rel);
    let y = sin(lat);
    let z = cos(lat) * cos(rel);
    return vec3<f32>(x, y * cos(latc) - z * sin(latc), y * sin(latc) + z * cos(latc) - 1.0);
}

// Web Mercator relative to the center, scaled by cos(latc) to match the sphere near it.
fn map_local(rel: f32, lat: f32, latc: f32) -> vec3<f32> {
    let k = cos(latc);
    return vec3<f32>(rel * k, (mercator_y(lat) - mercator_y(latc)) * k, 0.0);
}

fn morph_local(rel: f32, lat: f32, latc: f32, t: f32) -> vec3<f32> {
    return mix(sphere_local(rel, lat, latc), map_local(rel, lat, latc), t);
}

// 1 when the surface point faces the camera, fading to 0 at the globe's horizon.
fn surface_visibility(rel: f32, lat: f32, latc: f32, t: f32, altitude: f32) -> f32 {
    let s = sphere_local(rel, lat, latc);
    let p = mix(s, map_local(rel, lat, latc), t);
    let n = normalize(mix(s + vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(0.0, 0.0, 1.0), t));
    let v = normalize(vec3<f32>(0.0, 0.0, altitude) - p);
    return smoothstep(0.0, 0.03, dot(n, v));
}
