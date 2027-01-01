struct Cam { mvp: mat4x4<f32>, eye: vec4<f32>, dots: vec4<f32> };
@group(0) @binding(0) var<uniform> cam: Cam;
struct V { @builtin(position) clip: vec4<f32>, @location(0) n: vec3<f32>, @location(1) p: vec3<f32> };
@vertex fn vs(@location(0) pos: vec3<f32>, @location(1) nrm: vec3<f32>) -> V {
    var o: V;
    o.clip = cam.mvp * vec4(pos, 1.0);
    o.n = nrm;
    o.p = pos;
    return o;
}
@fragment fn fs(i: V) -> @location(0) vec4<f32> {
    let v = normalize(cam.eye.xyz - i.p);
    var n = normalize(i.n);
    if (dot(n, v) < 0.0) { n = -n; }
    let key = max(dot(n, normalize(v + vec3(0.4, 0.7, 0.0))), 0.0);
    let sky = 0.5 + 0.5 * n.y;
    return vec4(vec3(0.62, 0.60, 0.57) * (0.12 + 0.18 * sky + 0.75 * key), 1.0);
}

// Lines in a picture of that many pixels a side. It is made smaller when it is seen.
@vertex fn curve_vs(@location(0) a: vec3<f32>, @location(1) b: vec3<f32>, @builtin(vertex_index) i: u32) -> S {
    let c = pow((CURVE + 0.055) / 1.055, vec3(2.4));
    var o = stick(cam.mvp * vec4(a, 1.0), cam.mvp * vec4(b, 1.0), vec2(cam.eye.w), cam.eye.w * 0.0045, vec4(c, 1.0), i);
    o.clip.z = clamp(o.clip.z - ahead(o.half, cam.eye.w), 0.0, 1.0);
    return o;
}

@vertex fn dot_vs(@location(0) a: vec3<f32>, @location(1) ink: vec4<f32>, @builtin(vertex_index) i: u32) -> S {
    var o = speck(cam.mvp * vec4(a, 1.0), vec2(cam.eye.w), cam.dots, ink, distance(a, cam.eye.xyz), i);
    o.ink = vec4(select(pow((o.ink.rgb + 0.055) / 1.055, vec3(2.4)), o.ink.rgb / 12.92, o.ink.rgb <= vec3(0.04045)), 1.0);
    o.clip.z = clamp(o.clip.z - ahead(o.half, cam.eye.w), 0.0, 1.0);
    return o;
}

// Has a picture; is cut by nothing (0), the alpha channel (1) or the brightness (2) of the other one.
struct Mat { color: vec4<f32>, has: vec4<f32> };
@group(1) @binding(0) var<uniform> mat: Mat;
@group(1) @binding(1) var smooth_s: sampler;
@group(1) @binding(2) var base_t: texture_2d<f32>;
@group(1) @binding(3) var cut_t: texture_2d<f32>;
struct W { @builtin(position) clip: vec4<f32>, @location(0) n: vec3<f32>, @location(1) p: vec3<f32>, @location(2) uv: vec2<f32> };
@vertex fn worn_vs(@location(0) pos: vec3<f32>, @location(1) nrm: vec3<f32>, @location(2) uv: vec2<f32>) -> W {
    return W(cam.mvp * vec4(pos, 1.0), nrm, pos, vec2(uv.x, 1.0 - uv.y));
}
@fragment fn worn_fs(i: W) -> @location(0) vec4<f32> {
    let base = textureSample(base_t, smooth_s, i.uv).rgb;
    let cut = textureSample(cut_t, smooth_s, i.uv);
    let a = select(dot(cut.rgb, vec3(0.2126, 0.7152, 0.0722)), cut.a, mat.has.y < 1.5);
    if (mat.has.y > 0.5 && a < 0.4) { discard; }
    let v = normalize(cam.eye.xyz - i.p);
    var n = normalize(i.n);
    if (dot(n, v) < 0.0) { n = -n; }
    let key = max(dot(n, normalize(v + vec3(0.4, 0.7, 0.0))), 0.0);
    let sky = 0.5 + 0.5 * n.y;
    return vec4(select(mat.color.rgb, base, mat.has.x > 0.5) * (0.12 + 0.18 * sky + 0.75 * key), 1.0);
}
