// Lines as thick from afar as from near. Each is six corners around its ends, which come as places in clip space.
struct S { @builtin(position) clip: vec4<f32>, @location(0) @interpolate(linear) at: vec2<f32>, @location(1) @interpolate(flat) ends: vec4<f32>, @location(2) @interpolate(flat) half: f32, @location(3) @interpolate(flat) ink: vec4<f32> };
fn stick(a: vec4<f32>, b: vec4<f32>, size: vec2<f32>, half: f32, ink: vec4<f32>, i: u32) -> S {
    var p = a;
    var q = b;
    let near = 1e-4;
    var o: S;
    if (max(p.w, q.w) < near) { return o; }
    // Only what is in front of the eye.
    if (p.w < near) { p = mix(p, q, (near - p.w) / (q.w - p.w)); }
    if (q.w < near) { q = mix(q, p, (near - q.w) / (p.w - q.w)); }
    let s = vec2(0.5, -0.5) * p.xy / p.w * size;
    let e = vec2(0.5, -0.5) * q.xy / q.w * size;
    let l = distance(s, e);
    let along = select(vec2(1.0, 0.0), (e - s) / max(l, 1e-6), l > 1e-3);
    let c = array(vec2(-1., -1.), vec2(1., -1.), vec2(1., 1.), vec2(-1., -1.), vec2(1., 1.), vec2(-1., 1.))[i];
    o.at = select(s, e, c.x > 0.0) + (along * c.x + vec2(-along.y, along.x) * c.y) * (half + 1.0);
    // The depth goes on past the ends as it does between them.
    let more = (half + 1.0) / max(l, half + 1.0);
    let z = vec2(p.z / p.w, q.z / q.w);
    o.clip = vec4(o.at * vec2(2.0, -2.0) / size, mix(z.x, z.y, select(-more, 1.0 + more, c.x > 0.0)), 1.0);
    o.ends = vec4(s, e);
    o.half = half;
    o.ink = ink;
    return o;
}
// A line that lies on a slope is not hidden by it, as wide as it is. In shares of a picture of that height.
fn ahead(half: f32, height: f32) -> f32 { return 1.5 * (half + 1.0) / height; }
@fragment fn stick_fs(i: S) -> @location(0) vec4<f32> {
    let l = i.ends.zw - i.ends.xy;
    let d = i.at - i.ends.xy;
    let away = length(d - l * clamp(dot(d, l) / max(dot(l, l), 1e-9), 0.0, 1.0));
    let a = 1.0 - smoothstep(i.half - 0.5, i.half + 0.5, away);
    if (a < 0.004) { discard; }
    return vec4(i.ink.rgb, a);
}
// Of curves, as it is seen on the screen.
const CURVE = vec3<f32>(0.43, 0.75, 1.0);
// A point, by what `Dots::look` tells; `away`: how far it is from the eye. Ink as on the screen.
fn speck(at: vec4<f32>, size: vec2<f32>, dots: vec4<f32>, ink: vec4<f32>, away: f32, i: u32) -> S {
    let deep = clamp((away - dots.z) / (2.0 * dots.w) + 0.5, 0.0, 1.0);
    return stick(at, at, size, dots.x, vec4(ink.rgb * mix(1.0, 0.6, deep * dots.y), 1.0), i);
}
