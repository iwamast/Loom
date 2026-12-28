// Together with stage.wgsl: surfaces with materials, or lit by a panorama.
struct Env {
    // The picture's right and up, as far as its edges, and towards the eye.
    right: vec4<f32>, up: vec4<f32>, back: vec4<f32>,
    // How far the panorama is turned (in turns), brightness, whether it lights the model.
    more: vec4<f32>,
};
@group(0) @binding(4) var<uniform> env: Env;
@group(0) @binding(5) var env_s: sampler;
// All of it; what a rough surface shows of it; and the light that falls on a surface.
@group(0) @binding(6) var env_all: texture_2d<f32>;
@group(0) @binding(7) var env_shine: texture_2d<f32>;
@group(0) @binding(8) var env_fall: texture_2d<f32>;

struct Mat {
    color: vec4<f32>,
    // Has a picture; cut by nothing (0), alpha (1) or grey (2); paints at all; lit by the panorama if there is one.
    has: vec4<f32>,
};
@group(1) @binding(0) var<uniform> mat: Mat;
@group(1) @binding(1) var mat_s: sampler;
@group(1) @binding(2) var mat_base: texture_2d<f32>;
@group(1) @binding(3) var mat_cut: texture_2d<f32>;

/// The middle of a panorama is what one sees behind the model from the front, that is towards -Z.
fn panorama(t: texture_2d<f32>, d: vec3<f32>) -> vec3<f32> {
    let at = vec2(atan2(d.x, -d.z) / 6.2831853 + 0.5 - env.more.x, acos(clamp(d.y, -1.0, 1.0)) / 3.1415927);
    return textureSampleLevel(t, env_s, at, 0.0).rgb;
}
/// Bright light runs into white slowly; below that colours are as they are.
fn film(c: vec3<f32>) -> vec3<f32> {
    return encode(select(c, 1.0 - 0.2 * exp(-(c - 0.8) / 0.2), c > vec3(0.8)));
}

struct P { @builtin(position) clip: vec4<f32>, @location(0) at: vec2<f32> };
@vertex fn sky_vs(@builtin(vertex_index) i: u32) -> P {
    let at = vec2(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0);
    return P(vec4(at, 0.0, 1.0), at);
}
@fragment fn sky_fs(p: P) -> @location(0) vec4<f32> {
    let d = normalize(env.right.xyz * p.at.x + env.up.xyz * p.at.y - env.back.xyz);
    return vec4(film(panorama(env_all, d) * env.more.y), 1.0);
}

struct MV {
    @builtin(position) clip: vec4<f32>, @location(0) n: vec3<f32>, @location(1) p: vec3<f32>, @location(2) bary: vec3<f32>,
    @location(3) @interpolate(flat) edges: u32, @location(4) @interpolate(flat) tint: vec4<f32>, @location(5) uv: vec2<f32>,
};
@vertex fn mat_vs(c: Corner, m: Place, @location(6) uv: vec2<f32>, @builtin(vertex_index) i: u32) -> MV {
    let v = turned(c, m, i);
    return MV(v.clip, v.n, v.p, v.bary, v.edges, v.tint, vec2(uv.x, 1.0 - uv.y));
}
@fragment fn mat_fs(i: MV) -> @location(0) vec4<f32> {
    let v = select(normalize(-i.p), look.back.xyz, look.back.w > 0.5);
    var n = normalize(i.n);
    if (dot(n, v) < 0.0) { n = -n; }
    let base = textureSample(mat_base, mat_s, i.uv).rgb;
    let cut = textureSample(mat_cut, mat_s, i.uv);
    let px = max(length(dpdx(i.uv) * vec2<f32>(textureDimensions(mat_cut))), length(dpdy(i.uv) * vec2<f32>(textureDimensions(mat_cut))));
    var a = select(1.0, select(dot(cut.rgb, vec3(0.2126, 0.7152, 0.0722)), cut.a, mat.has.y < 1.5), mat.has.y > 0.5);
    // Leaves would get thinner with the distance, as their edges run together.
    a *= 1.0 + 0.25 * max(log2(max(px, 1e-6)), 0.0);
    a = select(1.0, clamp((a - 0.5) / max(fwidth(a), 1e-3) + 0.5, 0.0, 1.0), mat.has.y > 0.5);

    let c = select(i.tint.rgb, select(mat.color.rgb, base, mat.has.x > 0.5), mat.has.z > 0.5);
    var out: vec3<f32>;
    if (env.more.z > 0.5) {
        // Not a metal, and rather rough: 0.04 and 0.6 in the approximation by Karis.
        let nv = max(dot(n, v), 0.0);
        let r = vec4(-1.0, -0.0275, -0.572, 0.022) * 0.6 + vec4(1.0, 0.0425, 1.04, -0.04);
        let k = min(r.x * r.x, exp2(-9.28 * nv)) * r.x + r.y;
        let ab = vec2(-1.04, 1.04) * k + r.zw;
        let shine = 0.04 * ab.x + ab.y;
        out = film((c * (1.0 - shine) * panorama(env_fall, n) + shine * panorama(env_shine, reflect(-v, n))) * env.more.y);
    } else {
        out = encode(c * plain(n, v));
    }
    out = mix(out, vec3(0.05, 0.09, 0.13), look.wire.x * i.tint.w * 0.85 * edge(i.bary, i.edges, 0.4, 1.4, 9.0, 0.15));
    return vec4(out, a);
}
