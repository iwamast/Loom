//! Maya's own picture format. Tiles, from the bottom up, each colour for itself.
use anyhow::{Context, Result, bail};
use image::{DynamicImage, RgbImage};

const LARGEST: u32 = 8192;

fn two(b: &[u8], i: usize) -> Option<u32> {
    Some(u16::from_be_bytes(b.get(i..i + 2)?.try_into().ok()?).into())
}

fn four(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

/// Its name, what is in it, and what comes after it. `wide`: with lengths of eight bytes.
fn chunk(b: &[u8], wide: bool) -> Option<(&[u8], &[u8], &[u8])> {
    let (head, step) = if wide { (16, 8) } else { (8, 4) };
    let n = four(b, head - 4)? as usize;
    let body = b.get(head..head.checked_add(n)?)?;
    Some((&b[..4], body, b.get((head + n).next_multiple_of(step)..).unwrap_or(&[])))
}

pub fn read(b: &[u8]) -> Result<DynamicImage> {
    let wide = b.starts_with(b"FOR8");
    let (_, body, _) = chunk(b, wide).context("途中で切れています")?;
    let mut rest = body.strip_prefix(b"CIMG").context("画像ではありません")?;
    let mut img: Option<(RgbImage, usize)> = None;
    while let Some((name, body, next)) = chunk(rest, wide) {
        rest = next;
        match name {
            b"TBHD" => {
                let (Some(w), Some(h), Some(flags), Some(deep)) = (four(body, 0), four(body, 4), four(body, 12), two(body, 16)) else { bail!("途中で切れています") };
                if w == 0 || h == 0 || w > LARGEST || h > LARGEST || flags & 1 == 0 || deep != 0 {
                    bail!("読めない種類の IFF です");
                }
                img = Some((RgbImage::new(w, h), if flags & 2 == 0 { 3 } else { 4 }));
            }
            b"FOR4" | b"FOR8" if body.starts_with(b"TBMP") => {
                let (img, n) = img.as_mut().context("大きさがありません")?;
                let mut tiles = body.get(4..).unwrap_or(&[]);
                while let Some((name, body, next)) = chunk(tiles, wide) {
                    tiles = next;
                    if matches!(name, b"RGBA" | b"RGB ") {
                        tile(body, *n, img).context("途中で切れています")?;
                    }
                }
            }
            _ => {}
        }
    }
    Ok(img.context("大きさがありません")?.0.into())
}

/// `n` colours, the last one first. What is transparent is left as it is: the background of the view.
fn tile(b: &[u8], n: usize, img: &mut RgbImage) -> Option<()> {
    let [x1, y1, x2, y2] = [two(b, 0)?, two(b, 2)?, two(b, 4)?, two(b, 6)?];
    if x2 < x1 || y2 < y1 || x2 >= img.width() || y2 >= img.height() {
        return None;
    }
    let (w, h) = (x2 - x1 + 1, y2 - y1 + 1);
    let (size, b) = ((w * h) as usize, &b[8..]);
    // Not packed if that would have made it larger.
    let plain = b.len() == size * n;
    let planes = if plain { b.to_vec() } else { unpack(b, size * n)? };
    for i in 0..size {
        let c = |k: usize| planes[if plain { i * n + n - 1 - k } else { (n - 1 - k) * size + i }];
        let (x, y) = (x1 + i as u32 % w, y1 + i as u32 / w);
        let last = img.height() - 1;
        img.put_pixel(x, last - y, image::Rgb([c(0), c(1), c(2)]));
    }
    Some(())
}

fn unpack(b: &[u8], size: usize) -> Option<Vec<u8>> {
    let (mut out, mut i) = (Vec::with_capacity(size), 0);
    while out.len() < size {
        let k = *b.get(i)?;
        let n = (k & 0x7f) as usize + 1;
        if k & 0x80 != 0 {
            out.extend(std::iter::repeat_n(*b.get(i + 1)?, n));
            i += 2;
        } else {
            out.extend(b.get(i + 1..i + 1 + n)?);
            i += 1 + n;
        }
    }
    (out.len() == size).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(name: &[u8], body: &[u8]) -> Vec<u8> {
        let mut v = [name, &(body.len() as u32).to_be_bytes(), body].concat();
        v.resize(v.len().next_multiple_of(4), 0);
        v
    }

    fn file(w: u32, h: u32, flags: u32, tiles: &[Vec<u8>]) -> Vec<u8> {
        let head = [&w.to_be_bytes()[..], &h.to_be_bytes(), &[0, 1, 0, 1], &flags.to_be_bytes(), &[0, 0, 0, 1], &1u32.to_be_bytes(), &[0; 8]].concat();
        let tiles = [b"TBMP".to_vec(), tiles.concat()].concat();
        part(b"FOR4", &[b"CIMG".to_vec(), part(b"TBHD", &head), part(b"FOR4", &tiles)].concat())
    }

    #[test]
    fn reads_tiles() {
        // Below: red, packed. Above: single pixels as they are, one more blue than the other.
        let low = [0, 0, 0, 0, 0, 1, 0, 0, 0x81, 255, 0x81, 0, 3, 20, 20, 200, 200];
        let high = [0, 0, 0, 1, 0, 1, 0, 1, 255, 3, 2, 1, 255, 6, 5, 4];
        let f = file(2, 2, 3, &[part(b"RGBA", &low), part(b"ZBUF", &[1, 2, 3]), part(b"RGBA", &high)]);
        let i = read(&f).unwrap().into_rgb8();
        assert_eq!([(0, 0), (1, 0), (0, 1), (1, 1)].map(|(x, y)| i.get_pixel(x, y).0), [[1, 2, 3], [4, 5, 6], [200, 20, 0], [200, 20, 0]]);
        // Without transparency.
        let f = file(2, 1, 1, &[part(b"RGBA", &[0, 0, 0, 0, 0, 1, 0, 0, 5, 30, 31, 20, 21, 10, 11])]);
        assert_eq!(read(&f).unwrap().into_rgb8().into_raw(), [10, 20, 30, 11, 21, 31]);
        for n in 0..f.len() {
            let _ = read(&f[..n]);
        }
        assert!(read(&file(2, 1, 1, &[part(b"RGBA", &[0, 0, 0, 0, 0, 9, 0, 0, 1])])).is_err());
        assert!(read(&file(1 << 20, 1, 1, &[])).is_err());
    }
}
