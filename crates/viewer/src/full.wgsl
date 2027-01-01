// Together with stage.wgsl and paint.wgsl: surfaces with more than a colour.
struct Full {
    color: vec4<f32>,
    // Has a picture; cut by nothing (0), alpha (1), grey (2) or one channel (3); paints at all; a normal map.
    has: vec4<f32>,
    // Roughness, metal, shade and holes: there, and the other way round.
    on: vec4<f32>,
    flip: vec4<f32>,
    // Shines by itself; green points up (1) or down (-1).
    more: vec4<f32>,
};
@group(0) @binding(9) var env_gloss: texture_2d<f32>;
@group(1) @binding(0) var<uniform> full: Full;
@group(1) @binding(1) var full_s: sampler;
@group(1) @binding(2) var full_base: texture_2d<f32>;
@group(1) @binding(3) var full_cut: texture_2d<f32>;
@group(1) @binding(4) var full_normal: texture_2d<f32>;
@group(1) @binding(5) var full_rough: texture_2d<f32>;
@group(1) @binding(6) var full_metal: texture_2d<f32>;
@group(1) @binding(7) var full_shade: texture_2d<f32>;
@group(1) @binding(8) var full_glow: texture_2d<f32>;

struct FV {
    @builtin(position) clip: vec4<f32>, @location(0) n: vec3<f32>, @location(1) p: vec3<f32>, @location(2) bary: vec3<f32>,
    @location(3) @interpolate(flat) edges: u32, @location(4) @interpolate(flat) tint: vec4<f32>, @location(5) uv: vec2<f32>,
    @location(6) right: vec3<f32>, @location(7) up: vec3<f32>,
};
@vertex fn full_vs(c: Corner, m: Place, @location(6) uv: vec2<f32>, @location(7) right: u32, @builtin(vertex_index) i: u32) -> FV {
    let v = turned(c, m, i);
    let n = normalize(unpack(c.nrm));
    var t = unpack(right);
    // What is pushed by shapes has only taken its normal along.
    t = t - n * dot(n, t);
    // Worked out before the model is put in its place: what is mirrored there takes both along.
    let b = cross(n, t) * select(1.0, -1.0, (right & 0x10000000u) != 0u);
    let out_t = vec3(dot(m.x.xyz, t), dot(m.y.xyz, t), dot(m.z.xyz, t));
    let out_b = vec3(dot(m.x.xyz, b), dot(m.y.xyz, b), dot(m.z.xyz, b));
    return FV(v.clip, v.n, v.p, v.bary, v.edges, v.tint, vec2(uv.x, 1.0 - uv.y), out_t, out_b);
}
fn safe(v: vec3<f32>) -> vec3<f32> { return v / max(length(v), 1e-20); }

/// What a surface of some roughness shows of the panorama. The levels are for 0.1, 0.3, 0.5, 0.7 and 1.
fn gloss(d: vec3<f32>, rough: f32) -> vec3<f32> {
    let at = vec2(atan2(d.x, -d.z) / 6.2831853 + 0.5 - env.more.x, acos(clamp(d.y, -1.0, 1.0)) / 3.1415927);
    let l = select((rough - 0.1) * 5.0, 3.0 + (rough - 0.7) / 0.3, rough > 0.7);
    return textureSampleLevel(env_gloss, env_s, at, clamp(l, 0.0, 4.0)).rgb;
}
/// Without a panorama: a bright sky over a dark floor, which run into each other on rough surfaces.
fn studio(d: vec3<f32>, rough: f32) -> f32 {
    let w = 0.12 + 0.9 * rough;
    return mix(0.10, 0.62, smoothstep(0.15 - w, 0.15 + w, d.y));
}
@fragment fn full_fs(i: FV, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let v = select(normalize(-i.p), look.back.xyz, look.back.w > 0.5);
    var n = normalize(i.n);
    if (dot(n, v) < 0.0) { n = -n; }
    let xy = textureSample(full_normal, full_s, i.uv).rg * 2.0 - 1.0;
    let z = sqrt(max(1.0 - dot(xy, xy), 0.0));
    n = select(n, safe(safe(i.right) * xy.x + safe(i.up) * xy.y * full.more.y + n * max(z, 0.01)), full.has.w > 0.5);
    let base = textureSample(full_base, full_s, i.uv).rgb;
    let cut = textureSample(full_cut, full_s, i.uv);
    var k = vec3(textureSample(full_rough, full_s, i.uv).r, textureSample(full_metal, full_s, i.uv).r, textureSample(full_shade, full_s, i.uv).r);
    k = select(vec3(0.6, 0.0, 1.0), select(k, 1.0 - k, full.flip.xyz > vec3(0.5)), full.on.xyz > vec3(0.5));
    let glow = textureSample(full_glow, full_s, i.uv).rgb * full.more.x;

    let size = vec2<f32>(textureDimensions(full_cut));
    let px = max(length(dpdx(i.uv) * size), length(dpdy(i.uv) * size));
    var a = select(select(dot(cut.rgb, vec3(0.2126, 0.7152, 0.0722)), cut.a, full.has.y < 1.5), select(cut.r, 1.0 - cut.r, full.flip.w > 0.5), full.has.y > 2.5);
    a *= 1.0 + 0.25 * max(log2(max(px, 1e-6)), 0.0);
    a = select(1.0, clamp((a - 0.5) / max(fwidth(a), 1e-3) + 0.5, 0.0, 1.0), full.has.y > 0.5);

    let c = select(i.tint.rgb, select(full.color.rgb, base, full.has.x > 0.5), full.has.z > 0.5);
    let rough = clamp(k.x, 0.05, 1.0);
    let body = c * (1.0 - k.y);
    let f0 = mix(vec3(0.04), c, k.y);
    let nv = max(dot(n, v), 0.0);
    // The approximation by Karis, as in paint.wgsl, for any roughness.
    let r = vec4(-1.0, -0.0275, -0.572, 0.022) * rough + vec4(1.0, 0.0425, 1.04, -0.04);
    let e = vec2(-1.04, 1.04) * (min(r.x * r.x, exp2(-9.28 * nv)) * r.x + r.y) + r.zw;
    let shine = f0 * e.x + e.y;
    let to = reflect(-v, n);
    var out: vec3<f32>;
    if (env.more.z > 0.5) {
        out = (body * (1.0 - shine) * panorama(env_fall, n) + shine * gloss(to, rough)) * k.z * env.more.y;
    } else {
        // The light of stage.wgsl, with its highlight (GGX) and something to be reflected.
        let l = normalize(v + look.light.xyz);
        let h = normalize(v + l);
        let nl = max(dot(n, l), 0.0);
        let nh = max(dot(n, h), 0.0);
        let a2 = pow(rough, 4.0);
        let d = a2 / pow(nh * nh * (a2 - 1.0) + 1.0, 2.0);
        let g = (rough + 1.0) * (rough + 1.0) / 8.0;
        let bounce = f0 + (1.0 - f0) * pow(1.0 - max(dot(v, h), 0.0), 5.0);
        let spot = bounce * d * 0.25 / ((nl * (1.0 - g) + g) * (nv * (1.0 - g) + g));
        let sky = 0.12 + 0.18 * (0.5 + 0.5 * n.y);
        out = (body * sky + shine * studio(to, rough)) * k.z + (body + spot) * 0.75 * nl * mix(1.0, k.z, 0.5);
        out *= look.light.w;
    }
    return vec4(over(film(out + glow), i.n, i.p, i.bary, i.edges, i.tint, front), a);
}
