//! Curves in straight pieces.
use super::data::Data;
use anyhow::{Context, Result, bail};
use glam::Vec3;

/// Pieces for each span between two knots.
const PIECES: usize = 16;

pub enum Curve {
    /// From point to point.
    Straight,
    /// Order and knots. The first points may come again at the end.
    Nurbs(usize, Vec<f32>),
    /// Order, and whether it ends where it begins.
    Bezier(usize, bool),
}

impl Curve {
    /// `get`: what the file says of it.
    pub fn read<'a>(get: impl Fn(&str) -> Option<&'a Data>) -> Result<Self> {
        let basis = get("basis").context("bad curve")?;
        let order = basis.get(&["order"]).and_then(Data::int).filter(|n| (2..=32).contains(n)).context("bad curve")? as usize;
        Ok(match basis.get(&["type"]).and_then(Data::text).context("bad curve")? {
            "NURBS" => Self::Nurbs(order, basis.get(&["knots"]).and_then(Data::floats).context("bad curve")?),
            "Bezier" => Self::Bezier(order, get("closed").and_then(Data::int).unwrap_or(0) != 0),
            n => bail!("カーブの種類「{n}」には対応していません"),
        })
    }

    pub fn draw(&self, hull: &[[f32; 3]], out: &mut Vec<[[f32; 3]; 2]>) -> Result<()> {
        let mut hull: Vec<Vec3> = hull.iter().map(|p| Vec3::from(*p)).collect();
        if hull.len() < 2 {
            return Ok(());
        }
        let line: Vec<Vec3> = match self {
            Self::Straight => hull,
            Self::Nurbs(order, knots) => {
                let (k, n) = (*order, hull.len());
                let all = knots.len().checked_sub(k).filter(|all| (n..n + k).contains(all) && *all >= k).context("bad curve")?;
                hull.extend_from_within(..(all - n).min(n));
                if hull.len() != all || knots.windows(2).any(|w| w[0].partial_cmp(&w[1]).is_none_or(|o| o.is_gt())) {
                    bail!("bad curve");
                }
                let mut line = vec![];
                for s in (k - 1..all).filter(|s| knots[*s] < knots[s + 1]) {
                    let from = usize::from(!line.is_empty());
                    line.extend((from..=PIECES).map(|i| {
                        let u = knots[s] + (knots[s + 1] - knots[s]) * (i as f32 / PIECES as f32);
                        // De Boor: each round brings the points that count nearer to the curve.
                        let mut p = hull[s + 1 - k..=s].to_vec();
                        for r in 1..k {
                            for j in (r..k).rev() {
                                let (a, b) = (knots[s + 1 - k + j], knots[j + 1 + s - r]);
                                p[j] = p[j - 1].lerp(p[j], (u - a) / (b - a));
                            }
                        }
                        p[k - 1]
                    }));
                }
                line
            }
            Self::Bezier(order, closed) => {
                if *closed {
                    hull.push(hull[0]);
                }
                let k = *order - 1;
                if hull.len() % k != 1 % k {
                    bail!("bad curve");
                }
                let spans = hull.windows(k + 1).step_by(k).flat_map(|h| (1..=PIECES).map(move |i| {
                    let (u, mut p) = (i as f32 / PIECES as f32, h.to_vec());
                    for r in (1..=k).rev() {
                        (0..r).for_each(|j| p[j] = p[j].lerp(p[j + 1], u));
                    }
                    p[0]
                }));
                std::iter::once(hull[0]).chain(spans).collect()
            }
        };
        out.extend(line.windows(2).map(|w| [w[0].into(), w[1].into()]));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HULL: [[f32; 3]; 7] = [[0., 0., 0.], [1., 2., 0.], [3., 2., 1.], [4., 0., 2.], [6., 1., 0.], [7., 3., 1.], [9., 0., 0.]];

    /// At quarters of its length in knots, as `hou.Prim.positionAt` of Houdini 21 tells it.
    fn check(c: Curve, hull: &[[f32; 3]], want: [[f32; 3]; 5]) {
        let mut l = vec![];
        c.draw(hull, &mut l).unwrap();
        assert!(l.windows(2).all(|w| w[0][1] == w[1][0]));
        for (i, w) in want.into_iter().enumerate() {
            let at = l.len() * i / 4;
            let p = l.get(at).map_or_else(|| l[at - 1][1], |s| s[0]);
            assert!(Vec3::from(p).distance(w.into()) < 1e-5, "{i}: {p:?} {w:?}");
        }
    }

    #[test]
    fn same_as_houdini() {
        check(Curve::Nurbs(4, vec![0., 0., 0., 0., 1., 2., 3., 3., 3., 3.]), &HULL[..6], [[0., 0., 0.], [2.109375, 1.828125, 0.59765625], [3.5, 1.03125, 1.40625], [4.890625, 0.64453125, 1.], [7., 3., 1.]]);
        check(Curve::Nurbs(4, vec![0., 0., 0., 0., 1., 2., 3., 4., 4., 4., 4.]), &HULL[..6], [[0., 0., 0.], [2.6666667, 1.6666667, 0.9166667], [4.1666667, 0.5, 1.5], [5.9166667, 1.3333333, 0.5833333], [0., 0., 0.]]);
        check(Curve::Bezier(4, false), &HULL, [[0., 0., 0.], [2., 1.5, 0.625], [4., 0., 2.], [6.5, 1.5, 0.625], [9., 0., 0.]]);
        check(Curve::Bezier(4, true), &HULL[..6], [[0., 0., 0.], [2., 1.5, 0.625], [4., 0., 2.], [5.375, 1.5, 0.625], [0., 0., 0.]]);
    }

    #[test]
    fn what_does_not_fit_is_an_error() {
        let bad = |c: Curve| c.draw(&HULL[..6], &mut vec![]).is_err();
        assert!(bad(Curve::Nurbs(4, vec![0.0; 3])) && bad(Curve::Nurbs(4, vec![0.0; 30])) && bad(Curve::Bezier(4, false)));
        assert!(bad(Curve::Nurbs(4, vec![0., 0., 0., 0., 2., 1., 3., 3., 3., 3.])));
        assert!(Curve::Straight.draw(&HULL[..1], &mut vec![]).is_ok());
    }
}
