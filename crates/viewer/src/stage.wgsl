// Clip space of positions relative to `origin`. Colours are as they are on screen.
struct Look {
    clip: mat4x4<f32>,
    origin: vec4<f32>,
    // Towards the eye in a flat view; w: whether it is one.
    back: vec4<f32>,
    ink: vec4<f32>,
    // Wire on, then the size of the picture, unused.
    wire: vec4<f32>,
    // Where the plain light stands beside the eye; w: how bright.
    light: vec4<f32>,
    // Faces seen from behind stand out; channel of the vertex colours; the rest unused.
    more: vec4<f32>,
};
@group(0) @binding(0) var<uniform> look: Look;

struct Corner { @location(0) pos: vec3<f32>, @location(1) nrm: u32 };
struct Place { @location(2) x: vec4<f32>, @location(3) y: vec4<f32>, @location(4) z: vec4<f32>, @location(5) tint: vec4<f32> };
struct V {
    @builtin(position) clip: vec4<f32>, @location(0) n: vec3<f32>, @location(1) p: vec3<f32>, @location(2) bary: vec3<f32>,
    @location(3) @interpolate(flat) edges: u32, @location(4) @interpolate(flat) tint: vec4<f32>,
};
fn unpack(v: u32) -> vec3<f32> {
    let e = vec2(f32(v & 0x3fffu), f32((v >> 14u) & 0x3fffu)) / 8191.0 - 1.0;
    var n = vec3(e, 1.0 - abs(e.x) - abs(e.y));
    let t = max(-n.z, 0.0);
    n.x -= select(-t, t, n.x >= 0.0);
    n.y -= select(-t, t, n.y >= 0.0);
    return n;
}
fn corner(i: u32) -> vec3<f32> { return vec3(f32(i % 3u == 0u), f32(i % 3u == 1u), f32(i % 3u == 2u)); }
@vertex fn mesh_vs(c: Corner, m: Place, @builtin(vertex_index) i: u32) -> V { return turned(c, m, i); }
fn turned(c: Corner, m: Place, i: u32) -> V {
    var o: V;
    let p = vec4(c.pos, 1.0);
    o.p = vec3(dot(m.x, p), dot(m.y, p), dot(m.z, p)) - look.origin.xyz;
    o.clip = look.clip * vec4(o.p, 1.0);
    // Rows of the inverse, times a number: right also for uneven scales.
    let n = unpack(c.nrm);
    o.n = vec3(dot(cross(m.y.xyz, m.z.xyz), n), dot(cross(m.z.xyz, m.x.xyz), n), dot(cross(m.x.xyz, m.y.xyz), n));
    o.bary = corner(i);
    o.edges = c.nrm >> 28u;
    o.tint = m.tint;
    return o;
}
fn encode(c: vec3<f32>) -> vec3<f32> {
    let v = max(c, vec3(0.0));
    return select(1.055 * pow(v, vec3(1.0 / 2.4)) - 0.055, v * 12.92, v <= vec3(0.0031308));
}
/// How much of a polygon's edge a pixel shows.
fn edge(bary: vec3<f32>, edges: u32, from_px: f32, to_px: f32, room_px: f32, least: f32) -> f32 {
    let per_px = max(fwidth(bary), vec3(1e-9));
    // Triangles only a few pixels high would turn solid: their lines fade.
    let room = smoothstep(vec3(1.0), vec3(room_px), 1.0 / per_px);
    let real = vec3(f32(edges & 1u), f32((edges >> 1u) & 1u), f32((edges >> 2u) & 1u));
    let l = (1.0 - smoothstep(vec3(from_px), vec3(to_px), bary / per_px)) * real * mix(vec3(least), vec3(1.0), room);
    return max(l.x, max(l.y, l.z));
}
/// The light when there is no panorama.
fn plain(n: vec3<f32>, v: vec3<f32>) -> f32 {
    let key = max(dot(n, normalize(v + look.light.xyz)), 0.0);
    let sky = 0.5 + 0.5 * n.y;
    return (0.12 + 0.18 * sky + 0.75 * key) * look.light.w;
}
/// What lies over every kind of surface: the colour of faces that are seen from behind, and the lines of the polygons.
/// `tint.w` is 1 for a model, -1 if it is mirrored (which turns its faces around), and 0 for the person.
fn over(c: vec3<f32>, n: vec3<f32>, p: vec3<f32>, bary: vec3<f32>, edges: u32, tint: vec4<f32>, front: bool) -> vec3<f32> {
    let v = select(normalize(-p), look.back.xyz, look.back.w > 0.5);
    let red = vec3(0.93, 0.27, 0.22) * (0.55 + 0.45 * abs(dot(normalize(n), v)));
    let o = select(c, red, look.more.x > 0.5 && (tint.w > 0.5 && !front || tint.w < -0.5 && front));
    return mix(o, vec3(0.05, 0.09, 0.13), look.wire.x * abs(tint.w) * 0.85 * edge(bary, edges, 0.4, 1.4, 9.0, 0.15));
}
@fragment fn mesh_fs(i: V, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let v = select(normalize(-i.p), look.back.xyz, look.back.w > 0.5);
    var n = normalize(i.n);
    if (dot(n, v) < 0.0) { n = -n; }
    return vec4(over(encode(i.tint.rgb * plain(n, v)), i.n, i.p, i.bary, i.edges, i.tint, front), 1.0);
}
/// Only how deep it is.
@fragment fn pick_fs(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> { return vec4(p.z, 0.0, 0.0, 1.0); }

struct Grid {
    // Two axes in the plane with their colours, and the middle of the square that is drawn; w: half its side.
    u: vec4<f32>, v: vec4<f32>, u_ink: vec4<f32>, v_ink: vec4<f32>, mid: vec4<f32>,
    // Step, strength, thickness, how many are in use.
    lines: array<vec4<f32>, 5>,
    // Where the middle lies between the lines of each step.
    off: array<vec4<f32>, 5>,
    // Middle in the plane's coordinates, largest step, distance where it ends.
    more: vec4<f32>,
};
@group(0) @binding(1) var<uniform> grid: Grid;
struct G { @builtin(position) clip: vec4<f32>, @location(0) c: vec2<f32>, @location(1) p: vec3<f32> };
// A little farther back, by a share of the distance: what lies on the ground hides it. (The bias of the pipeline
// is as large everywhere as next to the eye, and that is more than all the depth there is from afar.)
fn behind(p: vec4<f32>) -> vec4<f32> {
    return vec4(p.xy, p.z * 0.9998, p.w);
}
@vertex fn grid_vs(@builtin(vertex_index) i: u32) -> G {
    let q = array(vec2(-1., -1.), vec2(1., -1.), vec2(1., 1.), vec2(-1., -1.), vec2(1., 1.), vec2(-1., 1.))[i];
    var o: G;
    o.c = q * grid.mid.w;
    o.p = grid.mid.xyz + grid.u.xyz * o.c.x + grid.v.xyz * o.c.y - look.origin.xyz;
    o.clip = behind(look.clip * vec4(o.p, 1.0));
    return o;
}
fn line(c: vec2<f32>, off: vec2<f32>, s: f32, width: f32, px: vec2<f32>) -> f32 {
    let g = (c + off) / s;
    let d = px / s;
    let a = abs(fract(g - 0.5) - 0.5) / max(d, vec2(1e-7));
    let l = 1.0 - min(a / width, vec2(1.0));
    // Gone where they come too close together, each direction for itself.
    let room = 1.0 - smoothstep(vec2(0.12), vec2(0.45), d);
    return max(l.x * room.x, l.y * room.y);
}
@fragment fn grid_fs(i: G) -> @location(0) vec4<f32> {
    let px = fwidth(i.c);
    var a = 0.0;
    var thick = 0.0;
    for (var k = 0; k < i32(grid.lines[0].w); k++) {
        let l = grid.lines[k];
        let g = line(i.c, grid.off[k].xy, l.x, mix(1.0, 1.25, l.z), px) * l.y;
        if (g > a) { a = g; thick = l.z; }
    }
    var c = look.ink.rgb * (1.0 + 0.35 * thick);
    // Near the horizon an axis would smear into a line along it.
    let far = 1.0 - smoothstep(0.25, 0.6, max(px.x, px.y) / grid.more.z);
    let ax = (1.0 - min(abs(i.c + grid.more.xy) / max(px, vec2(1e-9)) / 1.7, vec2(1.0))) * far;
    // The first axis is where the second coordinate is 0.
    let axis = max(ax.x, ax.y);
    if (axis > 0.0) {
        c = mix(c, select(grid.v_ink.rgb, grid.u_ink.rgb, ax.y >= ax.x), min(axis * 1.5, 1.0));
        a = max(a, axis * 0.9);
    }
    if (look.back.w < 0.5) { a *= 1.0 - smoothstep(grid.more.w * 0.2, grid.more.w, length(i.p)); }
    if (a < 0.003) { discard; }
    return vec4(c, a);
}

@group(0) @binding(2) var letters: texture_2d<f32>;
@group(0) @binding(3) var letters_s: sampler;
struct Letter { @location(0) at: vec3<f32>, @location(1) right: vec3<f32>, @location(2) up: vec3<f32>, @location(3) uv: vec4<f32>, @location(4) a: f32 };
struct T { @builtin(position) clip: vec4<f32>, @location(0) uv: vec2<f32>, @location(1) a: f32 };
@vertex fn text_vs(l: Letter, @builtin(vertex_index) i: u32) -> T {
    let q = array(vec2(0., 0.), vec2(1., 0.), vec2(1., 1.), vec2(0., 0.), vec2(1., 1.), vec2(0., 1.))[i];
    var o: T;
    o.clip = behind(look.clip * vec4(l.at + l.right * q.x + l.up * q.y - look.origin.xyz, 1.0));
    o.uv = vec2(mix(l.uv.x, l.uv.z, q.x), mix(l.uv.w, l.uv.y, q.y));
    o.a = l.a;
    return o;
}
@fragment fn text_fs(i: T) -> @location(0) vec4<f32> {
    let a = textureSample(letters, letters_s, i.uv).r * i.a;
    if (a < 0.004) { discard; }
    return vec4(look.ink.rgb * 2.2, a);
}

// Bones: over everything, as thick from afar as from near.
struct S { @builtin(position) clip: vec4<f32>, @location(0) @interpolate(linear) at: vec2<f32>, @location(1) @interpolate(flat) ends: vec4<f32>, @location(2) @interpolate(flat) half: f32, @location(3) @interpolate(flat) ink: vec4<f32> };
@vertex fn stick_vs(@location(0) a: vec3<f32>, @location(1) b: vec3<f32>, @location(2) half: f32, @location(3) ink: vec4<f32>, @builtin(vertex_index) i: u32) -> S {
    var p = look.clip * vec4(a - look.origin.xyz, 1.0);
    var q = look.clip * vec4(b - look.origin.xyz, 1.0);
    let near = 1e-4;
    var o: S;
    if (max(p.w, q.w) < near) { return o; }
    // Only what is in front of the eye.
    if (p.w < near) { p = mix(p, q, (near - p.w) / (q.w - p.w)); }
    if (q.w < near) { q = mix(q, p, (near - q.w) / (p.w - q.w)); }
    let size = look.wire.yz;
    let s = vec2(0.5, -0.5) * p.xy / p.w * size;
    let e = vec2(0.5, -0.5) * q.xy / q.w * size;
    let l = distance(s, e);
    let along = select(vec2(1.0, 0.0), (e - s) / max(l, 1e-6), l > 1e-3);
    let c = array(vec2(-1., -1.), vec2(1., -1.), vec2(1., 1.), vec2(-1., -1.), vec2(1., 1.), vec2(-1., 1.))[i];
    o.at = select(s, e, c.x > 0.0) + (along * c.x + vec2(-along.y, along.x) * c.y) * (half + 1.0);
    // As near as can be: nothing hides it.
    o.clip = vec4(o.at * vec2(2.0, -2.0) / size, 1.0, 1.0);
    o.ends = vec4(s, e);
    o.half = half;
    o.ink = ink;
    return o;
}
@fragment fn stick_fs(i: S) -> @location(0) vec4<f32> {
    let l = i.ends.zw - i.ends.xy;
    let d = i.at - i.ends.xy;
    let away = length(d - l * clamp(dot(d, l) / max(dot(l, l), 1e-9), 0.0, 1.0));
    return vec4(i.ink.rgb, 1.0 - smoothstep(i.half - 0.5, i.half + 0.5, away));
}

struct Uv { at: vec2<f32>, view: vec2<f32>, zoom: f32, unit: f32 };
@group(0) @binding(0) var<uniform> uv_u: Uv;
struct U { @builtin(position) clip: vec4<f32>, @location(0) bary: vec3<f32>, @location(1) @interpolate(flat) edges: u32 };
@vertex fn uv_vs(@location(1) nrm: u32, @location(0) uv: vec2<f32>, @builtin(vertex_index) i: u32) -> U {
    var o: U;
    // V points up.
    let s = ((uv - 0.5) * vec2(uv_u.unit, -uv_u.unit) - uv_u.at) * uv_u.zoom / (uv_u.view * 0.5);
    o.clip = vec4(s.x, -s.y, 0.0, 1.0);
    o.bary = corner(i);
    o.edges = nrm >> 28u;
    return o;
}
@fragment fn uv_fs(i: U, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    // Mirrored faces stand out; where faces lie on each other the colour gets denser.
    let c = select(vec3(0.95, 0.60, 0.30), vec3(0.42, 0.66, 0.92), front);
    return vec4(c, max(0.16, 0.9 * edge(i.bary, i.edges, 0.3, 1.2, 7.0, 0.2)));
}
