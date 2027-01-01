struct MeshCam { mvp: mat4x4<f32>, eye: vec4<f32>, wire: vec4<f32>, dots: vec4<f32> };
@group(0) @binding(0) var<uniform> cam: MeshCam;
struct V {
    @builtin(position) clip: vec4<f32>, @location(0) n: vec3<f32>, @location(1) p: vec3<f32>,
    @location(2) bary: vec3<f32>, @location(3) @interpolate(flat) edges: u32,
};
@vertex fn mesh_vs(@location(0) pos: vec3<f32>, @location(1) nrm: vec3<f32>, @location(2) edges: u32, @builtin(vertex_index) i: u32) -> V {
    var o: V;
    o.clip = cam.mvp * vec4(pos, 1.0);
    o.n = nrm;
    o.p = pos;
    o.bary = vec3(f32(i % 3u == 0u), f32(i % 3u == 1u), f32(i % 3u == 2u));
    o.edges = edges;
    return o;
}
fn encode(c: vec3<f32>) -> vec3<f32> {
    let v = max(c, vec3(0.0));
    return select(1.055 * pow(v, vec3(1.0 / 2.4)) - 0.055, v * 12.92, v <= vec3(0.0031308));
}
fn decode(v: vec3<f32>) -> vec3<f32> {
    return select(pow((v + 0.055) / 1.055, vec3(2.4)), v / 12.92, v <= vec3(0.04045));
}
@fragment fn mesh_fs(i: V) -> @location(0) vec4<f32> {
    let v = normalize(cam.eye.xyz - i.p);
    var n = normalize(i.n);
    if (dot(n, v) < 0.0) { n = -n; }
    let key = max(dot(n, normalize(v + vec3(0.4, 0.7, 0.0))), 0.0);
    let sky = 0.5 + 0.5 * n.y;
    var c = encode(vec3(0.62, 0.60, 0.57) * (0.12 + 0.18 * sky + 0.75 * key));
    let per_px = max(fwidth(i.bary), vec3(1e-9));
    let d = i.bary / per_px;
    // Triangles only a few pixels high would turn solid black: fade their lines out.
    let room = smoothstep(vec3(1.0), vec3(9.0), 1.0 / per_px);
    let real = vec3(f32(i.edges & 1u), f32((i.edges >> 1u) & 1u), f32((i.edges >> 2u) & 1u));
    let line = (1.0 - smoothstep(vec3(0.4), vec3(1.4), d)) * real * mix(vec3(0.15), vec3(1.0), room);
    c = mix(c, vec3(0.05, 0.09, 0.13), cam.wire.x * 0.85 * max(line.x, max(line.y, line.z)));
    return vec4(c, 1.0);
}

@vertex fn curve_vs(@location(0) a: vec3<f32>, @location(1) b: vec3<f32>, @builtin(vertex_index) i: u32) -> S {
    var o = stick(cam.mvp * vec4(a, 1.0), cam.mvp * vec4(b, 1.0), cam.wire.yz, 0.9, vec4(CURVE, 1.0), i);
    // Not hidden where it lies on the mesh.
    o.clip.z = clamp(o.clip.z - ahead(o.half, cam.wire.z), 0.0, 1.0);
    return o;
}

@vertex fn dot_vs(@location(0) a: vec3<f32>, @location(1) ink: vec4<f32>, @builtin(vertex_index) i: u32) -> S {
    var o = speck(cam.mvp * vec4(a, 1.0), cam.wire.yz, cam.dots, ink, distance(a, cam.eye.xyz), i);
    o.clip.z = clamp(o.clip.z - ahead(o.half, cam.wire.z), 0.0, 1.0);
    return o;
}

struct UvCam { at: vec2<f32>, view: vec2<f32>, zoom: f32, unit: f32 };
@group(0) @binding(0) var<uniform> uv_u: UvCam;
struct U {
    @builtin(position) clip: vec4<f32>, @location(0) bary: vec3<f32>, @location(1) @interpolate(flat) edges: u32,
};
@vertex fn uv_vs(@location(2) edges: u32, @location(0) uv: vec2<f32>, @builtin(vertex_index) i: u32) -> U {
    var o: U;
    // V points up.
    let p = (uv - 0.5) * vec2(uv_u.unit, -uv_u.unit);
    let s = (p - uv_u.at) * uv_u.zoom / (uv_u.view * 0.5);
    o.clip = vec4(s.x, -s.y, 0.0, 1.0);
    o.bary = vec3(f32(i % 3u == 0u), f32(i % 3u == 1u), f32(i % 3u == 2u));
    o.edges = edges;
    return o;
}
@fragment fn uv_fs(i: U, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let per_px = max(fwidth(i.bary), vec3(1e-9));
    let room = smoothstep(vec3(1.0), vec3(7.0), 1.0 / per_px);
    let real = vec3(f32(i.edges & 1u), f32((i.edges >> 1u) & 1u), f32((i.edges >> 2u) & 1u));
    let line = (1.0 - smoothstep(vec3(0.3), vec3(1.2), i.bary / per_px)) * real * mix(vec3(0.2), vec3(1.0), room);
    // Mirrored faces stand out; where faces lie on each other the colour gets denser.
    let c = select(vec3(0.95, 0.60, 0.30), vec3(0.42, 0.66, 0.92), front);
    return vec4(c, max(0.16, 0.9 * max(line.x, max(line.y, line.z))));
}
@fragment fn grid_fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let u = uv_u;
    let p = ((pos.xy - u.view * 0.5) / u.zoom + u.at) / u.unit + 0.5;
    let inside = all(p >= vec2(0.0)) && all(p <= vec2(1.0));
    var c = select(0.075, 0.115, inside);
    let px = vec2(1.0 / (u.unit * u.zoom));
    // Distance to the nearest line, in pixels: every tenth inside the square, and every whole number.
    let fine = abs(p * 10.0 - round(p * 10.0)) / (10.0 * px);
    if (inside && min(fine.x, fine.y) < 0.5 && 0.1 / px.x > 8.0) { c = 0.16; }
    let whole = abs(p - round(p)) / px;
    if (min(whole.x, whole.y) < 0.5) { c = max(c, 0.17); }
    let q = abs(p - 0.5) - 0.5;
    if (abs(max(q.x, q.y)) / px.x < 1.0) { c = 0.38; }
    return vec4(vec3(c), 1.0);
}

struct Flat {
    at: vec2<f32>, view: vec2<f32>, size: vec2<f32>, zoom: f32, gain: f32,
    channel: u32, tiles: f32, mode: u32, texel: f32,
};
@group(0) @binding(0) var<uniform> flat_u: Flat;
@group(0) @binding(1) var tex: texture_2d<f32>;
@group(0) @binding(2) var smooth_s: sampler;
@group(0) @binding(3) var sharp_s: sampler;
@vertex fn full_vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4(f32(i32(i & 1u) * 4 - 1), f32(i32(i >> 1u) * 4 - 1), 0.0, 1.0);
}
@fragment fn flat_fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let u = flat_u;
    let whole = u.size * u.tiles;
    let p = (pos.xy - u.view * 0.5) / u.zoom + u.at + whole * 0.5;
    if (any(p < vec2(0.0)) || any(p >= whole)) { return vec4(0.075, 0.075, 0.075, 1.0); }
    let uv = p / u.size;
    // `texel` is how many image pixels one stored pixel covers.
    let on_screen = u.zoom * u.texel;
    var c: vec4<f32>;
    if (on_screen >= 2.0) {
        c = textureSampleLevel(tex, sharp_s, uv, 0.0);
    } else {
        c = textureSampleLevel(tex, smooth_s, uv, max(-log2(on_screen), 0.0));
    }
    var rgb = c.rgb;
    if (u.channel > 0u) { rgb = vec3(c[u.channel - 1u]); }
    // Mode 0: sRGB colour, 1: linear colour, 2: data shown as stored. Alpha is always data.
    if (u.mode == 2u || u.channel == 4u) { return vec4(rgb * u.gain, 1.0); }
    if (u.mode == 1u) { return vec4(encode(rgb * u.gain), 1.0); }
    if (u.gain != 1.0) { rgb = encode(decode(rgb) * u.gain); }
    return vec4(rgb, 1.0);
}

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var src_s: sampler;
@fragment fn mip_fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let to = vec2<f32>(max(textureDimensions(src) / 2u, vec2(1u)));
    return textureSampleLevel(src, src_s, pos.xy / to, 0.0);
}
