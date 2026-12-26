struct Cam { mvp: mat4x4<f32>, eye: vec4<f32> };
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
