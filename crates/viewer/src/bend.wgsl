// Puts each corner where the shapes and the bones of this moment have it.
struct Corner { x: f32, y: f32, z: f32, nrm: u32 };
struct Weight { joint: u32, share: f32 };
struct Push { x: f32, y: f32, z: f32, nrm: u32, more: u32 };
struct Rows { x: vec4<f32>, y: vec4<f32>, z: vec4<f32> };
@group(0) @binding(0) var<storage, read> rest: array<Corner>;
@group(0) @binding(1) var<storage, read_write> now: array<Corner>;
// Which vertex a corner is of; all bits set: it stays.
@group(0) @binding(2) var<storage, read> ids: array<u32>;
@group(0) @binding(3) var<storage, read> links: array<vec2<u32>>;
@group(0) @binding(4) var<storage, read> weights: array<Weight>;
@group(0) @binding(5) var<storage, read> pushes: array<Push>;
@group(0) @binding(6) var<storage, read> joints: array<Rows>;
@group(0) @binding(7) var<storage, read> shapes: array<f32>;

fn unpack(v: u32) -> vec3<f32> {
    let e = vec2(f32(v & 0x3fffu), f32((v >> 14u) & 0x3fffu)) / 8191.0 - 1.0;
    var n = vec3(e, 1.0 - abs(e.x) - abs(e.y));
    let t = max(-n.z, 0.0);
    n.x -= select(-t, t, n.x >= 0.0);
    n.y -= select(-t, t, n.y >= 0.0);
    return n;
}
fn pack(v: vec3<f32>) -> u32 {
    let n = v / max(abs(v.x) + abs(v.y) + abs(v.z), 1e-30);
    let e = select(n.xy, (1.0 - abs(n.yx)) * select(vec2(-1.0), vec2(1.0), n.xy >= vec2(0.0)), n.z < 0.0);
    let q = vec2<u32>(clamp(round(e * 8191.0) + 8191.0, vec2(0.0), vec2(16383.0)));
    return q.x | (q.y << 14u);
}
@compute @workgroup_size(256) fn bend(@builtin(global_invocation_id) at: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = at.x + at.y * groups.x * 256u;
    if (i >= arrayLength(&ids)) { return; }
    let id = ids[i];
    if (id == 0xffffffffu) { return; }
    let c = rest[i];
    var p = vec3(c.x, c.y, c.z);
    var n = normalize(unpack(c.nrm));
    let start = links[id];
    let end = links[id + 1u];
    for (var k = start.y; k < end.y; k++) {
        let s = pushes[k];
        let by = shapes[s.more >> 16u];
        p += by * vec3(s.x, s.y, s.z);
        n += by * 2.0 * vec3(unpack2x16snorm(s.nrm), unpack2x16snorm(s.more).x);
    }
    if (start.x < end.x) {
        var x = vec4(0.0); var y = vec4(0.0); var z = vec4(0.0);
        for (var k = start.x; k < end.x; k++) {
            let w = weights[k];
            let m = joints[w.joint];
            x += m.x * w.share; y += m.y * w.share; z += m.z * w.share;
        }
        let q = vec4(p, 1.0);
        p = vec3(dot(x, q), dot(y, q), dot(z, q));
        // As in stage.wgsl: right also for uneven scales. Scaled up first, since what is measured in centimetres
        // leaves next to nothing here.
        let s = 1.0 / max(max(length(x.xyz), length(y.xyz)), max(length(z.xyz), 1e-30));
        let a = x.xyz * s; let b = y.xyz * s; let d = z.xyz * s;
        // What is mirrored would turn them around.
        n = vec3(dot(cross(b, d), n), dot(cross(d, a), n), dot(cross(a, b), n)) * select(1.0, -1.0, dot(a, cross(b, d)) < 0.0);
    }
    now[i] = Corner(p.x, p.y, p.z, pack(n) | (c.nrm & 0xf0000000u));
}

// The same for where pictures run to the right, once they are needed. Shapes do not say anything about that.
@group(0) @binding(8) var<storage, read> rights: array<u32>;
@group(0) @binding(9) var<storage, read_write> rights_now: array<u32>;
@compute @workgroup_size(256) fn lean(@builtin(global_invocation_id) at: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = at.x + at.y * groups.x * 256u;
    if (i >= arrayLength(&ids)) { return; }
    let id = ids[i];
    if (id == 0xffffffffu) { return; }
    let start = links[id].x;
    let end = links[id + 1u].x;
    if (start >= end) { return; }
    var x = vec3(0.0); var y = vec3(0.0); var z = vec3(0.0);
    for (var k = start; k < end; k++) {
        let w = weights[k];
        let m = joints[w.joint];
        x += m.x.xyz * w.share; y += m.y.xyz * w.share; z += m.z.xyz * w.share;
    }
    let s = 1.0 / max(max(length(x), length(y)), max(length(z), 1e-30));
    let t = unpack(rights[i]);
    let o = vec3(dot(x, t), dot(y, t), dot(z, t)) * s;
    // A joint that mirrors turns around which side is up.
    let turned = select(0u, 0x10000000u, dot(x * s, cross(y * s, z * s)) < 0.0);
    rights_now[i] = pack(o) | ((rights[i] & 0xf0000000u) ^ turned);
}
