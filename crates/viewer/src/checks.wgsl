// Together with stage.wgsl: what helps to look a shape over.
struct CV {
    @builtin(position) clip: vec4<f32>, @location(0) n: vec3<f32>, @location(1) p: vec3<f32>, @location(2) bary: vec3<f32>,
    @location(3) @interpolate(flat) edges: u32, @location(4) @interpolate(flat) tint: vec4<f32>, @location(5) color: vec4<f32>,
};
@vertex fn color_vs(c: Corner, m: Place, @location(6) color: vec4<f32>, @builtin(vertex_index) i: u32) -> CV {
    let v = turned(c, m, i);
    return CV(v.clip, v.n, v.p, v.bary, v.edges, v.tint, color);
}
// The numbers of the file as they are, without any light.
@fragment fn color_fs(i: CV, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let k = i32(look.more.y);
    let c = select(vec3(i.color[max(k - 1, 0)]), i.color.rgb, k == 0);
    return vec4(over(c, i.n, i.p, i.bary, i.edges, i.tint, front), 1.0);
}

@vertex fn solid_vs(c: Corner, m: Place, @builtin(vertex_index) i: u32) -> V {
    var v = turned(c, m, i);
    // A hair in front of a surface at the same place.
    v.clip.z *= 1.0002;
    return v;
}
fn solid(i: V, face: f32, line: f32) -> vec4<f32> {
    let v = select(normalize(-i.p), look.back.xyz, look.back.w > 0.5);
    let light = 0.55 + 0.45 * abs(dot(normalize(i.n), v));
    let l = edge(i.bary, i.edges, 0.4, 1.4, 9.0, 0.15);
    return vec4(i.tint.rgb * mix(light, 1.0, l), mix(face, line, l));
}
@fragment fn solid_fs(i: V) -> @location(0) vec4<f32> { return solid(i, 0.28, 0.9); }
// Behind or inside of the model.
@fragment fn solid_behind_fs(i: V) -> @location(0) vec4<f32> { return solid(i, 0.05, 0.3); }

struct N { @builtin(position) clip: vec4<f32>, @location(0) @interpolate(flat) a: f32 };
// Here `tint` has the length, how far vertices are apart, nothing, and 1 or -1 for what is mirrored.
@vertex fn normal_vs(c: Corner, m: Place, @builtin(vertex_index) i: u32) -> N {
    let v = turned(c, m, 0u);
    let n = v.n * m.tint.w / max(length(v.n), 1e-30);
    var o: N;
    o.clip = look.clip * vec4(v.p + n * m.tint.x * f32(i), 1.0);
    // Where they would run together they fade, so that the model stays to be seen.
    let px = length(vec3(look.clip[0].y, look.clip[1].y, look.clip[2].y)) * look.wire.z * 0.5 / max(v.clip.w, 1e-6);
    o.a = clamp(m.tint.y * px / 6.0, 0.08, 1.0);
    return o;
}
@fragment fn normal_fs(i: N) -> @location(0) vec4<f32> { return vec4(0.40, 0.86, 1.0, i.a); }
