//! Pictures of SGI, as older versions of Maya saved them. Rows from the bottom up, each colour for itself.
use anyhow::{Context, Result, bail};
use image::{DynamicImage, RgbImage};

const HEAD: usize = 512;
const LARGEST: usize = 8192;

pub fn read(b: &[u8]) -> Result<DynamicImage> {
    let h = b.get(..HEAD).context("途中で切れています")?;
    let two = |i: usize| u16::from_be_bytes([h[i], h[i + 1]]) as usize;
    let (packed, deep, w, h, n) = (h[2], h[3], two(6), two(8).max(1), two(10).max(1));
    if deep != 1 || packed > 1 || w == 0 || w > LARGEST || h > LARGEST || n > 4 {
        bail!("読めない種類の SGI です");
    }
    let mut img = RgbImage::new(w as u32, h as u32);
    for y in 0..h {
        let row = |c: usize| if packed == 1 { unpack(b, c * h + y, h * n, w) } else { b.get(HEAD + (c * h + y) * w..)?.get(..w).map(<[u8]>::to_vec) };
        // One or two are grey.
        let rows = if n < 3 { [0; 3] } else { [0, 1, 2] }.map(row);
        let [Some(r), Some(g), Some(b)] = rows else { bail!("途中で切れています") };
        for x in 0..w {
            img.put_pixel(x as u32, (h - 1 - y) as u32, image::Rgb([r[x], g[x], b[x]]));
        }
    }
    Ok(img.into())
}

/// Where each row is and how long stands in two tables of `all` numbers.
fn unpack(b: &[u8], row: usize, all: usize, w: usize) -> Option<Vec<u8>> {
    let four = |i: usize| Some(u32::from_be_bytes(b.get(HEAD + i * 4..)?.get(..4)?.try_into().ok()?) as usize);
    let mut b = b.get(four(row)?..)?.get(..four(all + row)?)?;
    let mut out = Vec::with_capacity(w);
    while let Some((k, rest)) = b.split_first() {
        let n = (k & 0x7f) as usize;
        if n == 0 {
            break;
        }
        if k & 0x80 != 0 {
            out.extend(rest.get(..n)?);
            b = &rest[n..];
        } else {
            out.extend(std::iter::repeat_n(*rest.first()?, n));
            b = &rest[1..];
        }
    }
    (out.len() == w).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(packed: u8, w: u8, h: u8, n: u8) -> Vec<u8> {
        let mut v = vec![1, 0xda, packed, 1, 0, 3, 0, w, 0, h, 0, n];
        v.resize(HEAD, 0);
        v
    }

    #[test]
    fn reads_both_ways_to_save() {
        let plain = [head(0, 2, 2, 3), vec![1, 2, 3, 4, 11, 12, 13, 14, 21, 22, 23, 24]].concat();
        let want = [3, 13, 23, 4, 14, 24, 1, 11, 21, 2, 12, 22];
        assert_eq!(read(&plain).unwrap().into_rgb8().into_raw(), want);
        // One row of three pixels, grey: two the same, and one as it is.
        let mut packed = head(1, 3, 1, 1);
        packed.extend([520u32, 5].iter().flat_map(|n| n.to_be_bytes()));
        packed.extend([2, 7, 0x81, 9, 0]);
        assert_eq!(read(&packed).unwrap().into_rgb8().into_raw(), [7, 7, 7, 7, 7, 7, 9, 9, 9]);
        for f in [&plain, &packed] {
            assert!(read(&f[..f.len() - 2]).is_err() && read(&f[..100]).is_err());
        }
    }
}
