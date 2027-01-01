//! Houdini's geometry: polygons, curves, loose points, and the height of landscapes. Other things are only named.
mod curve;
mod data;

use anyhow::{Context, Result, bail};
use curve::Curve;
use data::Data;
use glam::Vec3;
use rayon::prelude::*;
use std::collections::BTreeMap;
use std::path::Path;

pub fn is_geo(p: &Path) -> bool {
    let n = p.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    [".bgeo", ".bgeo.sc", ".geo"].iter().any(|e| n.ends_with(e))
}

/// A point by itself.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Dot {
    pub pos: [f32; 3],
    /// As on the screen.
    pub ink: [u8; 4],
}

#[derive(Clone, Debug, Default)]
pub struct Dots {
    pub all: Vec<Dot>,
    /// The colours are from the file, and not the same one for all.
    pub own: bool,
}

const INK: [u8; 4] = [110, 191, 255, 255];

impl Dots {
    /// Half of the width of each in pixels, which is smaller the more there are; and 1 if those farther away are darker.
    /// The shaders also want to know how far the middle of the model is from the eye, and its radius.
    pub fn look(&self) -> [f32; 2] {
        [(4.0 - 0.5 * (self.all.len().max(1) as f32).log10()).clamp(1.0, 3.0), !self.own as u32 as f32]
    }
}

/// Faces with any number of corners. They turn to the left, seen from the front.
#[derive(Default)]
pub struct Geo {
    pub points: Vec<[f32; 3]>,
    /// For each corner its point.
    pub at: Vec<u32>,
    /// The first corner of each face, and where the last one ends.
    pub faces: Vec<u32>,
    /// What follows has one for each corner.
    pub nrm: Vec<[f32; 3]>,
    /// Or nothing at all.
    pub uvs: Vec<[f32; 2]>,
    pub colors: Vec<[u8; 4]>,
    pub materials: Vec<String>,
    /// The material of each face, if there are any. Faces with the same one stand together.
    pub slots: Vec<u32>,
    pub parts: u32,
    /// Curves, in straight pieces.
    pub lines: Vec<[[f32; 3]; 2]>,
    pub curves: u32,
    /// Points that belong to nothing.
    pub dots: Dots,
}

/// Numbers that come in groups of `size`.
struct Attr {
    size: usize,
    v: Vec<f32>,
}

impl Attr {
    fn at<const N: usize>(&self, i: usize) -> Option<[f32; N]> {
        let v = self.v.get(i.checked_mul(self.size)?..)?;
        (self.size >= N).then(|| v.first_chunk().copied()).flatten()
    }
}

fn named<'a>(all: Option<&'a Data>, names: &[&str]) -> Option<&'a Data> {
    all?.list().iter().find(|a| a.list().first().and_then(|h| h.get(&["name"])).and_then(Data::text).is_some_and(|n| names.contains(&n)))?.list().get(1)
}

/// Numbers that are written page by page, where a page on which all are the same has only one.
fn numbers(v: &Data, count: usize) -> Option<Attr> {
    let size = v.get(&["size"])?.int().filter(|n| (1..=64).contains(n))? as usize;
    if let Some(all) = v.get(&["arrays"]) {
        let all: Vec<Vec<f32>> = all.list().iter().map(Data::floats).collect::<Option<_>>().or_else(|| Some(vec![all.floats()?]))?;
        let n = all.first()?.len();
        return (all.len() == size && all.iter().all(|a| a.len() == n)).then(|| Attr { size, v: (0..n).flat_map(|i| all.iter().map(move |a| a[i])).collect() });
    }
    if let Some(all) = v.get(&["tuples"]) {
        let v: Vec<f32> = all.list().iter().map(Data::floats).collect::<Option<Vec<_>>>()?.concat();
        return (v.len() >= count * size).then_some(Attr { size, v });
    }
    let raw = v.get(&["rawpagedata"])?.floats()?;
    let page = v.get(&["pagesize"])?.int().filter(|n| *n > 0)? as usize;
    let packs: Vec<usize> = match v.get(&["packing"]) {
        Some(p) => p.ints()?.into_iter().map(|n| n.max(0) as usize).collect(),
        None => vec![size],
    };
    if packs.iter().sum::<usize>() != size {
        return None;
    }
    let same: Vec<Vec<i32>> = v.get(&["constantpageflags"]).map(|f| f.list().iter().map(|x| x.ints().unwrap_or_default()).collect()).unwrap_or_default();
    if same.iter().all(|s| s.iter().all(|x| *x == 0)) && packs.len() == 1 {
        return (raw.len() >= count * size).then_some(Attr { size, v: raw });
    }
    let (mut out, mut from) = (vec![0.0; count.checked_mul(size)?], 0);
    for (p, to) in out.chunks_mut(page * size).enumerate() {
        let (n, mut first) = (to.len() / size, 0);
        for (k, pack) in packs.iter().enumerate() {
            let one = same.get(k).and_then(|s| s.get(p)).is_some_and(|x| *x != 0);
            let v = raw.get(from..from + if one { *pack } else { pack * n })?;
            from += v.len();
            for (i, t) in to.chunks_exact_mut(size).enumerate() {
                t[first..first + pack].copy_from_slice(if one { v } else { &v[i * pack..][..*pack] });
            }
            first += pack;
        }
    }
    Some(Attr { size, v: out })
}

fn attribute(all: Option<&Data>, names: &[&str], count: usize) -> Option<Attr> {
    numbers(named(all, names)?.get(&["values"]).or_else(|| named(all, names))?, count)
}

/// For each one its word.
fn words<'a>(all: Option<&'a Data>, names: &[&str], count: usize) -> Option<Vec<Option<&'a str>>> {
    let a = named(all, names)?;
    let known: Vec<&str> = a.get(&["strings"])?.list().iter().filter_map(Data::text).collect();
    let ix = numbers(a.get(&["indices"])?, count)?;
    Some((0..count).map(|i| ix.at::<1>(i).filter(|n| n[0] >= 0.0).and_then(|n| known.get(n[0] as usize).copied())).collect())
}

/// Kinds of things, in the order in which they are in the file. Long names and short ones are the same.
enum Prim<'a> {
    /// First corner, and how many each has.
    Polygons(usize, Vec<u32>),
    /// The corners of one.
    Polygon(Vec<i32>),
    Curves(usize, Vec<u32>),
    Curve(Vec<i32>, Curve),
    Volume(Vec<(&'a str, &'a Data)>),
    Other(String, usize),
}

/// How many corners each of `n` has.
fn sizes(v: &Data, n: usize) -> Option<Vec<u32>> {
    let natural = |v: Vec<i32>| v.into_iter().map(|x| u32::try_from(x).ok()).collect::<Option<Vec<u32>>>();
    if let Some(r) = v.get(&["r_v", "nvertices_rle"]) {
        let r = natural(r.ints()?)?;
        if r.chunks_exact(2).map(|c| c[1] as usize).sum::<usize>() != n {
            return None;
        }
        return Some(r.chunks_exact(2).flat_map(|c| std::iter::repeat_n(c[0], c[1] as usize)).collect());
    }
    natural(v.get(&["n_v", "nvertices"])?.ints()?).filter(|v| v.len() == n)
}

fn prims<'a>(all: &'a Data, count: usize) -> Result<Vec<Prim<'a>>> {
    let pairs = |d: &'a Data| d.list().chunks_exact(2).filter_map(|c| Some((c[0].text()?, &c[1]))).collect::<Vec<_>>();
    let closed = |d: Option<&Data>| d.and_then(Data::int).unwrap_or(1) != 0;
    let curve = |v: &[(&str, &Data)]| -> Result<Prim<'a>> {
        let get = |k: &str| v.iter().find(|x| x.0 == k).map(|x| x.1);
        Ok(Prim::Curve(get("vertex").and_then(Data::ints).context("bad curve")?, Curve::read(get)?))
    };
    let mut out = vec![];
    for p in all.list() {
        let [head, body] = p.list() else { bail!("bad primitive") };
        let kind = head.get(&["type"]).and_then(Data::text).context("bad primitive")?;
        match kind {
            "p_r" | "Polygon_run" | "c_r" | "PolygonCurve_run" => {
                let n = body.get(&["n_p", "nprimitives"]).and_then(Data::int).filter(|n| (0..=count as i64).contains(n)).context("bad run")? as usize;
                let sizes = sizes(body, n).context("bad run")?;
                // Those without any corners begin at -1.
                let s = body.get(&["s_v", "startvertex"]).and_then(Data::int).filter(|n| *n >= 0 || sizes.iter().all(|s| *s == 0)).context("bad run")?.max(0) as usize;
                out.push(if kind.starts_with('P') && kind != "PolygonCurve_run" || kind == "p_r" { Prim::Polygons(s, sizes) } else { Prim::Curves(s, sizes) });
            }
            "run" => {
                let kind = head.get(&["runtype"]).and_then(Data::text).context("bad run")?;
                let names: Vec<&str> = head.get(&["varyingfields"]).map(|v| v.list().iter().filter_map(Data::text).collect()).unwrap_or_default();
                let same = head.get(&["uniformfields"]).map(pairs).unwrap_or_default();
                // A list of nothing but numbers is kept in another way.
                let rows = body.list();
                if kind == "Volume" {
                    out.extend(rows.iter().map(|r| Prim::Volume(same.iter().copied().chain(names.iter().copied().zip(r.list())).collect())));
                } else if kind == "Poly" || kind == "Polygon" {
                    let shut = closed(same.iter().find(|s| s.0 == "closed").map(|s| s.1));
                    let at = names.iter().position(|n| *n == "vertex").context("bad run")?;
                    for r in rows {
                        let v = r.list().get(at).or((names.len() == 1).then_some(r)).and_then(Data::ints).context("bad run")?;
                        out.push(if shut { Prim::Polygon(v) } else { Prim::Curve(v, Curve::Straight) });
                    }
                } else if kind == "NURBCurve" || kind == "BezierCurve" {
                    for r in rows {
                        out.push(curve(&same.iter().copied().chain(names.iter().copied().zip(r.list())).collect::<Vec<_>>())?);
                    }
                } else {
                    out.push(Prim::Other(kind.into(), rows.len()));
                }
            }
            "Volume" => out.push(Prim::Volume(pairs(body))),
            "NURBCurve" | "BezierCurve" => out.push(curve(&pairs(body))?),
            "Poly" | "Polygon" => match body.get(&["vertex"]).and_then(Data::ints) {
                Some(v) => out.push(if closed(body.get(&["closed"])) { Prim::Polygon(v) } else { Prim::Curve(v, Curve::Straight) }),
                None => bail!("bad polygon"),
            },
            _ => out.push(Prim::Other(kind.into(), 1)),
        }
    }
    Ok(out)
}

/// A number for each place in a flat volume, row by row.
fn heights(v: &Data, (w, h): (usize, usize)) -> Result<Vec<f32>> {
    let v = match v.list() {
        [k, v] if k.text() == Some("tiledarray") => v,
        [k, v] if k.text() == Some("constantarray") => return Ok(vec![v.floats().and_then(|v| v.first().copied()).context("bad height")?; w * h]),
        [k, v] if k.text() == Some("rawarray") || k.text() == Some("rawfullarray") => return v.floats().filter(|v| v.len() == w * h).context("bad height"),
        _ => bail!("高さの保存形式に対応していません"),
    };
    let kinds: Vec<&str> = v.get(&["compressiontypes"]).map(|v| v.list().iter().filter_map(Data::text).collect()).unwrap_or_default();
    let tiles = v.get(&["tiles"]).context("bad height")?.list();
    if tiles.len() != w.div_ceil(16) * h.div_ceil(16) {
        bail!("bad height");
    }
    let mut out = vec![0.0; w * h];
    for (n, t) in tiles.iter().enumerate() {
        let (x, y) = (n % w.div_ceil(16) * 16, n / w.div_ceil(16) * 16);
        let (tw, th) = (16.min(w - x), 16.min(h - y));
        let kind = match t.get(&["compression"]) {
            Some(Data::Text(t)) => &**t,
            Some(n) => n.int().and_then(|n| kinds.get(n as usize).copied()).unwrap_or(""),
            None => "raw",
        };
        let all = t.get(&["data"]).and_then(Data::floats).context("bad height")?;
        for row in 0..th {
            let to = &mut out[(y + row) * w + x..][..tw];
            match kind {
                "constant" => to.fill(*all.first().context("bad height")?),
                "raw" | "rawfull" | "fpreal16" | "FP32Range" if all.len() == tw * th => to.copy_from_slice(&all[row * tw..][..tw]),
                _ => bail!("高さの圧縮形式「{kind}」には対応していません"),
            }
        }
    }
    Ok(out)
}

const ROOM: usize = 1 << 29;

pub fn load(path: &Path) -> Result<Geo> {
    build(&data::read(std::fs::read(path)?)?)
}

fn build(d: &Data) -> Result<Geo> {
    let number = |k: &str| d.get(&[k]).and_then(Data::int).filter(|n| (0..=ROOM as i64).contains(n)).map(|n| n as usize).with_context(|| format!("{k} がありません"));
    let (np, nv, nf) = (number("pointcount")?, number("vertexcount")?, number("primitivecount")?);
    let of = |k: &str| d.get(&["attributes"]).and_then(|a| a.get(&[k]));
    let (of_point, of_corner, of_face) = (of("pointattributes"), of("vertexattributes"), of("primitiveattributes"));
    let places = attribute(of_point, &["P"], np).context("座標がありません")?;
    let index = d.get(&["topology"]).and_then(|t| t.get(&["pointref"])).and_then(|p| p.get(&["indices"])).and_then(Data::ints).or((nv == 0).then(Vec::new)).filter(|v| v.len() >= nv).context("頂点がありません")?;
    if index.iter().any(|i| *i < 0 || *i as usize >= np) {
        bail!("bad index");
    }
    let all = prims(d.get(&["primitives"]).context("中身がありません")?, nf)?;

    // Corners of the file, turned round: there the front is where they turn to the right.
    let (mut from, mut faces, mut numbers_of) = (Vec::<u32>::new(), vec![0u32], vec![]);
    let (mut other, mut volumes, mut at) = (BTreeMap::<String, usize>::new(), vec![], 0);
    let mut add = |v: &mut dyn DoubleEndedIterator<Item = usize>, n: usize| -> Result<()> {
        let first = from.len();
        for c in v.rev() {
            from.push(if c < nv { c as u32 } else { bail!("bad index") });
        }
        if from.len() - first < 3 {
            from.truncate(first);
            return Ok(());
        }
        faces.push(from.len() as u32);
        numbers_of.push(n as u32);
        Ok(())
    };
    let (mut lines, mut curves) = (vec![], 0);
    let mut draw = |v: &mut dyn Iterator<Item = usize>, how: &Curve| -> Result<()> {
        let hull = v.map(|c| places.at::<3>(*index[..nv].get(c)? as usize)).collect::<Option<Vec<_>>>().context("bad index")?;
        curves += 1;
        how.draw(&hull, &mut lines)
    };
    for p in &all {
        match p {
            Prim::Polygons(s, sizes) => {
                let mut c = *s;
                for (i, n) in sizes.iter().enumerate() {
                    let to = c.checked_add(*n as usize).filter(|to| *to <= nv).context("bad run")?;
                    add(&mut (c..to), at + i)?;
                    c = to;
                }
                at += sizes.len();
            }
            Prim::Polygon(v) => {
                add(&mut v.iter().map(|i| *i as usize), at)?;
                at += 1;
            }
            Prim::Curves(s, sizes) => {
                let mut c = *s;
                for n in sizes {
                    let to = c.checked_add(*n as usize).filter(|to| *to <= nv).context("bad run")?;
                    draw(&mut (c..to), &Curve::Straight)?;
                    c = to;
                }
                at += sizes.len();
            }
            Prim::Curve(v, how) => {
                draw(&mut v.iter().map(|i| *i as usize), how)?;
                at += 1;
            }
            Prim::Volume(v) => {
                volumes.push((at, v));
                at += 1;
            }
            Prim::Other(k, n) => {
                *other.entry(k.clone()).or_default() += n;
                at += n;
            }
        }
    }

    let mut used = vec![false; np];
    index[..nv].iter().for_each(|i| used[*i as usize] = true);
    let mut dots = Dots::default();
    if used.iter().any(|u| !u) {
        let colors = attribute(of_point, &["Cd"], np).filter(|a| a.size >= 3);
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let ink = |i: usize| colors.as_ref().and_then(|c| c.at::<3>(i)).map_or(INK, |c| [byte(c[0]), byte(c[1]), byte(c[2]), 255]);
        dots.all = (0..np).filter(|i| !used[*i]).map(|i| Some(Dot { pos: places.at(i)?, ink: ink(i) })).collect::<Option<_>>().context("座標がありません")?;
        dots.own = dots.all.iter().any(|d| d.ink != dots.all[0].ink);
        if !dots.own {
            // Those farther down are darker, or a hill of them would be one flat spot.
            let (low, high) = dots.all.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |a, d| (a.0.min(d.pos[1]), a.1.max(d.pos[1])));
            let at = |y: f32| if high > low { 0.45 + 0.55 * (y - low) / (high - low) } else { 1.0 };
            for d in &mut dots.all {
                let c = |i: usize| (INK[i] as f32 * at(d.pos[1])).round() as u8;
                d.ink = [c(0), c(1), c(2), 255];
            }
        }
    }
    drop(used);

    // What a corner has goes before what its point has.
    let has = |names: &[&str], size: usize| attribute(of_corner, names, nv).map(|a| (a, true)).or_else(|| attribute(of_point, names, np).map(|a| (a, false))).filter(|a| a.0.size >= size);
    fn each<const N: usize, T: Send>(a: &(Attr, bool), from: &[u32], index: &[i32], f: impl Fn([f32; N]) -> T + Sync) -> Vec<T> {
        from.par_iter().map(|c| f(a.0.at(if a.1 { *c as usize } else { index[*c as usize] as usize }).unwrap_or([f32::NAN; N]))).collect()
    }
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let paint = |c: [f32; 3]| [byte(c[0]), byte(c[1]), byte(c[2]), 255];
    let mut g = Geo {
        points: if from.is_empty() && lines.is_empty() && dots.all.is_empty() { vec![] } else { (0..np).map(|i| places.at(i).context("座標がありません")).collect::<Result<_>>()? },
        at: from.iter().map(|c| index[*c as usize] as u32).collect(),
        uvs: has(&["uv"], 2).map_or(vec![], |a| each(&a, &from, &index, |v| v)),
        colors: has(&["Cd"], 3).map_or(vec![], |a| each(&a, &from, &index, paint)),
        nrm: has(&["N"], 3).map_or(vec![], |a| each(&a, &from, &index, |v| v)),
        parts: !(from.is_empty() && lines.is_empty() && dots.all.is_empty()) as u32,
        dots,
        lines,
        curves,
        faces,
        ..Default::default()
    };
    if g.colors.is_empty() && !from.is_empty() && let Some(a) = attribute(of_face, &["Cd"], nf).filter(|a| a.size >= 3) {
        g.colors = g.faces.windows(2).zip(&numbers_of).flat_map(|(w, n)| std::iter::repeat_n(paint(a.at(*n as usize).unwrap_or([1.0; 3])), (w[1] - w[0]) as usize)).collect();
    }
    if g.nrm.is_empty() {
        g.round();
    }
    if let Some(w) = words(of_face, &["shop_materialpath", "unreal_material"], nf).filter(|_| !from.is_empty()) {
        let mut known = BTreeMap::<&str, u32>::new();
        for n in &numbers_of {
            let word = w.get(*n as usize).copied().flatten().unwrap_or("");
            let next = known.len() as u32;
            let id = *known.entry(word).or_insert_with(|| {
                g.materials.push(word.into());
                next
            });
            g.slots.push(id);
        }
        if g.materials.iter().all(String::is_empty) {
            (g.materials, g.slots) = Default::default();
        }
        g.sort();
    }

    // The ground goes with the polygons, if there are any.
    let names = words(of_face, &["name"], nf).unwrap_or_default();
    let shared = d.get(&["sharedprimitivedata"]).map_or(&[][..], Data::list);
    let mut seen = vec![];
    for (n, v) in volumes {
        let get = |k: &str| v.iter().find(|x| x.0 == k).map(|x| x.1);
        let res = get("res").and_then(Data::ints).filter(|r| r.len() == 3 && r.iter().all(|x| *x > 0)).context("bad volume")?;
        let flat = res[2] == 1;
        if !flat || names.get(n).copied().flatten() != Some("height") {
            if !flat || names.is_empty() {
                *other.entry("ボリューム".into()).or_default() += 1;
            } else {
                *other.entry("高さ以外のレイヤー".into()).or_default() += 1;
            }
            continue;
        }
        let voxels = match (get("voxels"), get("sharedvoxels").and_then(Data::text)) {
            (Some(v), _) => v,
            // Each of them: a kind, and then names and what is behind them.
            (_, Some(k)) => shared.iter().flat_map(Data::list).skip_while(|x| x.text() != Some(k)).nth(1).context("高さのデータがありません")?,
            _ => bail!("高さのデータがありません"),
        };
        let size = (res[0] as usize, res[1] as usize);
        if size.0.checked_mul(size.1).is_none_or(|n| n > ROOM / 4) {
            bail!("高さのデータが大きすぎます");
        }
        let m = get("transform").and_then(Data::floats).filter(|t| t.len() == 9).context("bad volume")?;
        let corner = get("vertex").and_then(Data::int).and_then(|v| index.get(usize::try_from(v).ok()?)).context("bad volume")?;
        let center = Vec3::from(places.at::<3>(*corner as usize).context("座標がありません")?);
        // Of two in one place Houdini takes the first as well.
        let place = (size, center, m.clone());
        if seen.contains(&place) {
            continue;
        }
        seen.push(place);
        g.ground(&heights(voxels, size)?, size, center, [Vec3::from_slice(&m[..3]), Vec3::from_slice(&m[3..6]), Vec3::from_slice(&m[6..])]);
    }
    if g.at.is_empty() && g.lines.is_empty() && g.dots.all.is_empty() {
        let list: Vec<String> = other.iter().map(|(k, n)| format!("{k} {n}")).collect();
        if list.is_empty() {
            bail!("中身がありません");
        }
        bail!("表示できるのはポリゴン、カーブ、点、ハイトフィールドだけです（中身: {}）", list.join("、"));
    }
    Ok(g)
}

impl Geo {
    fn place(&self, corner: usize) -> Vec3 {
        self.points[self.at[corner] as usize].into()
    }

    /// Normals where the file has none: soft, except where sides meet at a clear edge.
    fn round(&mut self) {
        let flat: Vec<Vec3> = self.faces.par_windows(2).map(|w| {
            let a = self.place(w[0] as usize);
            (w[0] as usize + 2..w[1] as usize).map(|c| (self.place(c - 1) - a).cross(self.place(c) - a)).sum()
        }).collect();
        let mut soft = vec![Vec3::ZERO; self.points.len()];
        for (w, n) in self.faces.windows(2).zip(&flat) {
            self.at[w[0] as usize..w[1] as usize].iter().for_each(|p| soft[*p as usize] += *n);
        }
        soft.par_iter_mut().for_each(|n| *n = n.normalize_or_zero());
        self.nrm = self.faces.windows(2).zip(&flat).flat_map(|(w, n)| {
            let (n, soft) = (n.normalize_or_zero(), &soft);
            self.at[w[0] as usize..w[1] as usize].iter().map(move |p| if soft[*p as usize].dot(n) > 0.85 { soft[*p as usize] } else { n }.into())
        }).collect();
    }

    /// Faces with the same material next to each other.
    fn sort(&mut self) {
        if self.slots.is_sorted() {
            return;
        }
        let mut order: Vec<u32> = (0..self.slots.len() as u32).collect();
        order.sort_by_key(|f| self.slots[*f as usize]);
        fn take<T: Copy>(v: &mut Vec<T>, order: &[u32], faces: &[u32]) {
            if !v.is_empty() {
                *v = order.iter().flat_map(|f| v[faces[*f as usize] as usize..faces[*f as usize + 1] as usize].iter().copied()).collect();
            }
        }
        take(&mut self.at, &order, &self.faces);
        take(&mut self.nrm, &order, &self.faces);
        take(&mut self.uvs, &order, &self.faces);
        take(&mut self.colors, &order, &self.faces);
        let mut to = 0;
        let ends = order.iter().map(|f| { to += self.faces[*f as usize + 1] - self.faces[*f as usize]; to }).collect::<Vec<_>>();
        self.faces = [vec![0], ends].concat();
        self.slots = order.iter().map(|f| self.slots[*f as usize]).collect();
    }

    /// `axes`: half of its sides, and the direction of height.
    fn ground(&mut self, h: &[f32], (nx, ny): (usize, usize), center: Vec3, [x, y, up]: [Vec3; 3]) {
        if nx < 2 || ny < 2 {
            return;
        }
        let up = up.normalize_or(Vec3::Y);
        let turn = x.cross(y).dot(up) < 0.0;
        let step = |i: usize, n: usize| (i as f32 + 0.5) / n as f32 * 2.0 - 1.0;
        let at = |i: usize, j: usize| center + x * step(i, nx) + y * step(j, ny) + up * h[j * nx + i];
        let nrm: Vec<[f32; 3]> = (0..nx * ny).into_par_iter().map(|k| {
            let (i, j) = (k % nx, k / nx);
            let a = at((i + 1).min(nx - 1), j) - at(i.saturating_sub(1), j);
            let b = at(i, (j + 1).min(ny - 1)) - at(i, j.saturating_sub(1));
            (a.cross(b) * if turn { -1.0 } else { 1.0 }).normalize_or(up).into()
        }).collect();
        let first = self.points.len() as u32;
        self.points.par_extend((0..nx * ny).into_par_iter().map(|k| <[f32; 3]>::from(at(k % nx, k / nx))));
        let before = self.at.len();
        for k in (0..nx * (ny - 1)).filter(|k| k % nx < nx - 1) {
            let (a, b, c, d) = (k, k + 1, k + 1 + nx, k + nx);
            for p in if turn { [a, d, c, b] } else { [a, b, c, d] } {
                self.at.push(first + p as u32);
                self.nrm.push(nrm[p]);
            }
            self.faces.push(self.at.len() as u32);
        }
        // It has none of what the polygons may have.
        let n = self.at.len() - before;
        if !self.uvs.is_empty() {
            self.uvs.extend(std::iter::repeat_n([f32::NAN; 2], n));
        }
        if !self.colors.is_empty() {
            self.colors.extend(std::iter::repeat_n([255; 4], n));
        }
        if !self.slots.is_empty() {
            self.slots.extend(std::iter::repeat_n(self.materials.len() as u32, n / 4));
            self.materials.push(String::new());
        }
        self.parts += 1;
    }

    /// The triangles of each face: numbers of its corners, and which sides are real edges.
    pub fn triangles(&self) -> impl Iterator<Item = ([usize; 3], u32)> + '_ {
        self.faces.windows(2).flat_map(|w| {
            let (a, n) = (w[0] as usize, (w[1] - w[0]) as usize);
            (2..n).map(move |i| ([a, a + i - 1, a + i], crate::mesh::edges([0, i - 1, i], n)))
        })
    }

    /// Of each material the corners of its triangles, as `triangles` tells them.
    pub fn groups(&self) -> Vec<(u32, std::ops::Range<u32>)> {
        let mut out: Vec<(u32, std::ops::Range<u32>)> = vec![];
        for (w, s) in self.faces.windows(2).zip(&self.slots) {
            let n = (w[1] - w[0] - 2) * 3;
            match out.last_mut() {
                Some(g) if g.0 == *s => g.1.end += n,
                l => {
                    let at = l.map_or(0, |g| g.1.end);
                    out.push((*s, at..at + n));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = r#"["fileversion","21.0","pointcount",PC,"vertexcount",VC,"primitivecount",FC,"topology",["pointref",["indices",IX]],"attributes",["#;

    fn made(points: &str, pc: usize, ix: &str, fc: usize, rest: &str) -> Result<Geo> {
        build(&data::read(text(points, pc, ix, fc, rest).into_bytes())?)
    }

    fn text(points: &str, pc: usize, ix: &str, fc: usize, rest: &str) -> String {
        let vc = if ix == "[]" { 0 } else { ix.split(',').count() };
        let head = HEAD.replace("PC", &pc.to_string()).replace("VC", &vc.to_string()).replace("FC", &fc.to_string()).replace("IX", ix);
        let p = format!(r#""pointattributes",[[["scope","public","type","numeric","name","P","options",{{}}],["size",3,"storage","fpreal32","values",["size",3,"storage","fpreal32",{points}]]]"#);
        format!("{head}{p}{rest}")
    }

    const SQUARE: &str = r#""tuples",[[0,0,0],[0,0,1],[1,0,1],[1,0,0]]"#;

    #[test]
    fn polygons() {
        // Seen from above it turns to the right, which is its front there.
        let uv = r#"],"vertexattributes",[[["name","uv"],["size",3,"values",["size",3,"storage","fpreal32","pagesize",4,"packing",[2,1],"constantpageflags",[[0,1],[1,1]],"rawpagedata",[0,0,1,0,2,0,3,0, 9, 5,5, 8, 1,1,1,1,0,0]]]]],"primitiveattributes",[[["name","shop_materialpath"],["size",1,"storage","int32","strings",["/m/b","/m/a"],"indices",["size",1,"storage","int32","arrays",[[1,0,-1]]]]]]]"#;
        let g = made(SQUARE, 4, "[0,3,2,1,0,3,2,0,1,2]", 3, &format!(r#"{uv},"primitives",[[["type","Polygon_run"],["startvertex",0,"nprimitives",2,"nvertices_rle",[4,1,3,1]]],[["type","run","runtype","Poly","varyingfields",["vertex"],"uniformfields",{{"closed":true}}],[[[7,8,9]]]]]]"#)).unwrap();
        assert_eq!((g.at, g.faces), (vec![1, 2, 3, 0, 2, 3, 0, 2, 1, 0], vec![0, 4, 7, 10]));
        assert_eq!(g.nrm[0], [0.0, 1.0, 0.0]);
        assert_eq!((g.uvs[0], g.uvs[3], g.uvs[4]), ([3.0, 0.0], [0.0, 0.0], [5.0, 5.0]));
        assert_eq!((g.materials, g.slots), (vec!["/m/a".to_string(), "/m/b".into(), "".into()], vec![0, 1, 2]));
    }

    #[test]
    fn soft_and_sharp() {
        // Two sides of a box that share an edge.
        let p = r#""tuples",[[0,0,0],[1,0,0],[1,1,0],[0,1,0],[0,0,-1],[0,1,-1]]"#;
        let prim = r#"]],"primitives",[[["type","p_r"],["s_v",0,"n_p",2,"n_v",[4,4]]]]]"#;
        let g = made(p, 6, "[3,2,1,0,5,3,0,4]", 2, prim).unwrap();
        assert!(g.nrm[..4].iter().all(|n| *n == [0.0, 0.0, 1.0]) && g.nrm[4..].iter().all(|n| *n == [-1.0, 0.0, 0.0]), "{:?}", g.nrm);
        let g = made(&p.replace("[0,0,-1],[0,1,-1]", "[-1,0,-0.2],[-1,1,-0.2]"), 6, "[3,2,1,0,5,3,0,4]", 2, prim).unwrap();
        assert!(g.nrm[0] == g.nrm[5] || g.nrm.iter().any(|n| n[0] < -0.01 && n[0] > -0.15), "{:?}", g.nrm);
    }

    fn ground(name: &str, tiles: &str) -> Result<Geo> {
        let names = format!(r#"],"primitiveattributes",[[["name","name"],["size",1,"strings",["{name}"],"indices",["size",1,"arrays",[[0]]]]]]]"#);
        made(r#""tuples",[[10,0,0]]"#, 1, "[0]", 1, &format!(r#"{names},"primitives",[[["type","Volume"],["vertex",0,"transform",[0,0,10,17,0,0,0,0.5,0],"res",[2,17,1],"sharedvoxels","v:1"]]],"sharedprimitivedata",["Volume",["volume:a","v:0",["constantarray",7],"volume:a","v:1",["tiledarray",["version",1,"compressiontypes",["raw","constant"],"tiles",[{tiles}]]]]]]"#))
    }

    #[test]
    fn landscapes() {
        let all = (0..32).map(|n| n.to_string()).collect::<Vec<_>>().join(",");
        let g = ground("height", &format!(r#"["compression",0,"data",[{all}]],["compression",1,"data",3.5]"#)).unwrap();
        assert_eq!((g.points.len(), g.faces.len(), g.parts), (34, 17, 1));
        assert_eq!((g.points[0], g.points[33]), ([-6.0, 0.0, -5.0], [26.0, 3.5, 5.0]));
        let up = |g: &Geo| g.triangles().map(|(t, _)| (g.place(t[1]) - g.place(t[0])).cross(g.place(t[2]) - g.place(t[0])).y).all(|y| y > 0.0);
        assert!(up(&g) && g.nrm.iter().all(|n| n[1] > 0.0));
        let why = |r: Result<Geo>| r.err().unwrap().to_string();
        assert!(why(ground("mask", "")).contains("高さ以外のレイヤー 1"));
        assert!(why(ground("height", r#"["compression",5,"data",3.5],["compression",1,"data",3.5]"#)).contains("対応していません"));
    }

    #[test]
    fn curves() {
        let nurbs = r#"[["type","NURBCurve"],["vertex",[3,2,1],"closed",false,"basis",["type","NURBS","order",3,"endinterpolation",true,"knots",[0,0,0,1,1,1]]]]"#;
        let g = made(SQUARE, 4, "[0,1,2,3,1,3]", 4, &format!(r#"]],"primitives",[[["type","PolygonCurve_run"],["startvertex",0,"nprimitives",2,"nvertices",[4,2]]],[["type","Poly"],["vertex",[0,1],"closed",false]],{nurbs}]]"#)).unwrap();
        assert_eq!((g.curves, g.lines.len(), g.at.len(), g.parts), (4, 3 + 1 + 1 + 16, 0, 1));
        assert_eq!((g.lines[2], g.lines[3]), ([[1.0, 0.0, 1.0], [1.0, 0.0, 0.0]], [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0]]));
        // Beside polygons.
        let rest = r#"]],"primitives",[[["type","p_r"],["s_v",0,"n_p",1,"n_v",[3]]],[["type","c_r"],["s_v",3,"n_p",1,"n_v",[3]]]]]"#;
        let g = made(SQUARE, 4, "[0,1,2,3,1,0]", 2, rest).unwrap();
        assert_eq!((g.curves, g.lines.len(), g.at.len()), (1, 2, 3));

        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.geo");
        std::fs::write(&p, text(SQUARE, 4, "[0,1,2]", 1, r#"]],"primitives",[[["type","c_r"],["s_v",0,"n_p",1,"n_v",[3]]]]]"#)).unwrap();
        let (a, b) = (crate::mesh::dressed(&p).unwrap(), crate::model::load(&p).unwrap());
        assert_eq!((a.verts.len(), a.curves, a.lines.len(), a.vertices, a.min, a.max), (0, 1, 2, 4, Vec3::ZERO, Vec3::new(1.0, 0.0, 1.0)));
        assert_eq!((b.triangles, b.curves, b.vertices, b.min, b.max, b.count(0).parts), (0, 1, 4, a.min, a.max, 1));
    }

    #[test]
    fn loose_points() {
        // The last one has a corner.
        let prim = r#"]],"primitives",[[["type","c_r"],["s_v",0,"n_p",1,"n_v",[1]]]]]"#;
        let g = made(SQUARE, 4, "[3]", 1, prim).unwrap();
        assert_eq!((g.dots.all.len(), g.dots.own, g.dots.all[1], g.parts), (3, false, Dot { pos: [0.0, 0.0, 1.0], ink: INK }, 1));
        let colored = |c: &str| made(&format!(r#"{SQUARE}]]],[["name","Cd"],["size",3,"values",["size",3,"tuples",[{c}]"#), 4, "[]", 0, r#"]],"primitives",[]]"#).unwrap();
        let g = colored("[1,0,0],[0,1,0],[0,0,1],[2,-1,0.5]");
        assert_eq!((g.dots.own, g.dots.all[1].ink, g.dots.all[3].ink), (true, [0, 255, 0, 255], [255, 0, 128, 255]));
        // Beside faces without corners.
        let g = made(SQUARE, 4, "[]", 116, r#"]],"primitives",[[["type","Polygon_run"],["startvertex",-1,"nprimitives",116,"nvertices_rle",[0,116]]]]]"#).unwrap();
        assert_eq!((g.dots.all.len(), g.at.len()), (4, 0));
        // The same one everywhere says nothing.
        assert_eq!(colored("[1,1,1],[1,1,1],[1,1,1],[1,1,1]").dots.all[0].ink, INK);

        let g = made(r#""tuples",[[0,1,0],[0,3,0],[0,2,0]]"#, 3, "[]", 0, r#"]],"primitives",[]]"#).unwrap();
        assert_eq!([0, 1, 2].map(|i| g.dots.all[i].ink[2]), [115, 255, 185]);

        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.geo");
        std::fs::write(&p, text(SQUARE, 4, "[]", 0, r#"]],"primitives",[]]"#)).unwrap();
        let (a, b) = (crate::mesh::dressed(&p).unwrap(), crate::model::load(&p).unwrap());
        assert_eq!((a.verts.len(), a.dots.all.len(), a.vertices, a.min, a.max), (0, 4, 4, Vec3::ZERO, Vec3::new(1.0, 0.0, 1.0)));
        assert_eq!((b.triangles, b.dots.all.len(), b.vertices, b.min, b.max), (0, 4, 4, a.min, a.max));
    }

    #[test]
    fn what_cannot_be_seen_is_named() {
        let e = made(SQUARE, 4, "[0,1,2,3]", 3, r#"]],"primitives",[[["type","Tube"],[]],[["type","VDB"],[]],[["type","VDB"],[]]]]"#).err().unwrap().to_string();
        assert!(e.contains("Tube 1、VDB 2"), "{e}");
        assert!(made(SQUARE, 4, "[0,1,7]", 1, r#"]],"primitives",[[["type","p_r"],["s_v",0,"n_p",1,"n_v",[3]]]]]"#).is_err());
        assert!(made(SQUARE, 4, "[0,1,2]", 1, r#"]],"primitives",[[["type","p_r"],["s_v",0,"n_p",1,"n_v",[4]]]]]"#).is_err());
        for (n, yes) in [("a.BGEO.sc", true), ("b.geo", true), ("c.bgeo", true), ("d.sc", false), ("geo", false)] {
            assert_eq!(is_geo(Path::new(n)), yes);
        }
        assert_eq!(["a.b.BGEO.sc", "b.bgeo", "c.bgeo.fbx"].map(|n| crate::stem(Path::new(n))), ["a.b", "b", "c.bgeo"]);
    }

    /// `LOOM_GEO`: a folder of real files that are only read.
    #[test]
    #[ignore]
    fn real_files() {
        fn walk(d: &Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() { walk(&p, out) } else if is_geo(&p) { out.push(p) }
            }
        }
        let mut all = vec![];
        walk(Path::new(&std::env::var("LOOM_GEO").unwrap()), &mut all);
        for p in all {
            let t = std::time::Instant::now();
            let r = load(&p);
            let ms = t.elapsed().as_millis();
            if let (Ok(a), Ok(b)) = (crate::mesh::load(&p, true), crate::model::load(&p)) {
                assert_eq!((a.min, a.max, a.vertices, a.verts.len() as u64 / 3), (b.min, b.max, b.vertices, b.triangles));
            }
            match r {
                Ok(g) => {
                    let up = g.nrm.iter().filter(|n| n[1] > 0.0).count() as f32 / g.nrm.len() as f32;
                    let (lo, hi) = g.points.iter().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |a, p| (a.0.min(Vec3::from(*p)), a.1.max(Vec3::from(*p))));
                    println!("{} {ms} ms: {} points, {} faces, {lo} to {hi}, up {up:.3}, uv {}, colours {}, {:?}", p.display(), g.points.len(), g.faces.len() - 1, !g.uvs.is_empty(), !g.colors.is_empty(), g.materials);
                }
                Err(e) => println!("{} {ms} ms: {e:#}", p.display()),
            }
        }
    }
}
