//! What is in Houdini's geometry files: JSON, as text or in bytes, and that maybe packed in blocks.
use anyhow::{Context, Result, bail};
use rayon::prelude::*;
use std::collections::HashMap;
use std::rc::Rc;

/// Lists of numbers are kept together. Everything is as exact as a picture needs it.
#[derive(Clone, Debug, PartialEq)]
pub enum Data {
    Nothing,
    Int(i64),
    Float(f64),
    Text(Rc<str>),
    List(Vec<Data>),
    Ints(Vec<i32>),
    Floats(Vec<f32>),
}

impl Data {
    /// Of what is written as a map, or as a list in which each key is followed by its value.
    pub fn get(&self, keys: &[&str]) -> Option<&Data> {
        let Data::List(v) = self else { return None };
        v.chunks_exact(2).find(|c| matches!(&c[0], Data::Text(t) if keys.contains(&&**t))).map(|c| &c[1])
    }

    pub fn list(&self) -> &[Data] {
        if let Data::List(v) = self { v } else { &[] }
    }

    pub fn text(&self) -> Option<&str> {
        if let Data::Text(t) = self { Some(t) } else { None }
    }

    pub fn int(&self) -> Option<i64> {
        match self {
            Data::Int(n) => Some(*n),
            Data::Float(n) => Some(*n as i64),
            _ => None,
        }
    }

    pub fn ints(&self) -> Option<Vec<i32>> {
        match self {
            Data::Ints(v) => Some(v.clone()),
            Data::Floats(v) => Some(v.iter().map(|x| *x as i32).collect()),
            Data::List(v) if v.is_empty() => Some(vec![]),
            _ => None,
        }
    }

    pub fn floats(&self) -> Option<Vec<f32>> {
        match self {
            Data::Floats(v) => Some(v.clone()),
            Data::Ints(v) => Some(v.iter().map(|x| *x as f32).collect()),
            Data::Int(n) => Some(vec![*n as f32]),
            Data::Float(n) => Some(vec![*n as f32]),
            Data::List(v) if v.is_empty() => Some(vec![]),
            _ => None,
        }
    }
}

pub fn read(b: Vec<u8>) -> Result<Data> {
    let b = if b.starts_with(b"scf1") { blocks(&b)? } else { b };
    match b.first() {
        Some(0x7f) => {
            if !matches!(b.get(1..5), Some(b"NSJb" | b"bJSN")) {
                bail!("古い形式か、壊れたファイルです");
            }
            let mut r = Reader { b: &b, at: 5, names: HashMap::new() };
            r.value(0)
        }
        Some(b'[' | b'{' | b' ' | b'\t' | b'\r' | b'\n') => Ok(plain(serde_json::from_slice(&b)?)),
        _ => bail!("古い形式か、壊れたファイルです"),
    }
}

fn plain(v: serde_json::Value) -> Data {
    use serde_json::Value as V;
    match v {
        V::Null => Data::Nothing,
        V::Bool(b) => Data::Int(b as i64),
        V::Number(n) => n.as_i64().map_or_else(|| Data::Float(n.as_f64().unwrap_or(f64::NAN)), Data::Int),
        V::String(s) => Data::Text(s.into()),
        V::Array(v) if !v.is_empty() && v.iter().all(|x| x.is_i64()) => Data::Ints(v.iter().map(|x| x.as_i64().unwrap() as i32).collect()),
        V::Array(v) if !v.is_empty() && v.iter().all(|x| x.is_number()) => Data::Floats(v.iter().map(|x| x.as_f64().unwrap_or(f64::NAN) as f32).collect()),
        V::Array(v) if !v.is_empty() && v.iter().all(|x| x.is_boolean()) => Data::Ints(v.iter().map(|x| x.as_bool().unwrap() as i32).collect()),
        V::Array(v) => Data::List(v.into_iter().map(plain).collect()),
        V::Object(m) => Data::List(m.into_iter().flat_map(|(k, v)| [Data::Text(k.into()), plain(v)]).collect()),
    }
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
    /// Words that are used more than once.
    names: HashMap<usize, Rc<str>>,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let v = self.at.checked_add(n).and_then(|to| self.b.get(self.at..to)).context("途中で切れています")?;
        self.at += n;
        Ok(v)
    }

    fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn long(&mut self) -> Result<usize> {
        let c = self.byte()?;
        if c < 0xf1 {
            return Ok(c as usize);
        }
        let v = self.take((c - 0xf0) as usize)?;
        if v.len() > 8 {
            bail!("bad length");
        }
        Ok(v.iter().rev().fold(0, |n, b| n << 8 | *b as usize))
    }

    fn word(&mut self) -> Result<Rc<str>> {
        let n = self.long()?;
        Ok(String::from_utf8_lossy(self.take(n)?).into())
    }

    fn known(&mut self) -> Result<Rc<str>> {
        let n = self.long()?;
        self.names.get(&n).cloned().context("unknown word")
    }

    /// The next byte that says what follows.
    fn sign(&mut self) -> Result<u8> {
        loop {
            match self.byte()? {
                0x2b => {
                    let n = self.long()?;
                    let w = self.word()?;
                    self.names.insert(n, w);
                }
                0x2d => {
                    let n = self.long()?;
                    self.names.remove(&n);
                }
                b',' | b':' => {}
                c => return Ok(c),
            }
        }
    }

    fn value(&mut self, deep: usize) -> Result<Data> {
        let c = self.sign()?;
        self.of(c, deep)
    }

    fn of(&mut self, c: u8, deep: usize) -> Result<Data> {
        if deep > 64 {
            bail!("too deep");
        }
        Ok(match c {
            0 => Data::Nothing,
            0x26 => Data::Text(self.known()?),
            0x27 => Data::Text(self.word()?),
            0x30 | 0x31 => Data::Int((c & 1) as i64),
            0x10 => Data::Int((self.byte()? != 0) as i64),
            0x14 => Data::Int(i64::from_le_bytes(self.take(8)?.try_into()?)),
            0x1a => Data::Float(f64::from_le_bytes(self.take(8)?.try_into()?)),
            0x11..=0x13 | 0x18 | 0x19 | 0x21 | 0x22 => match self.many(c, 1)? {
                Data::Ints(v) => Data::Int(v[0] as i64),
                Data::Floats(v) => Data::Float(v[0] as f64),
                _ => unreachable!(),
            },
            0x40 => {
                let kind = self.byte()?;
                let n = self.long()?;
                self.many(kind, n)?
            }
            b'[' | b'{' => {
                let mut v = vec![];
                loop {
                    match self.sign()? {
                        b']' | b'}' => break,
                        c => v.push(self.of(c, deep + 1)?),
                    }
                }
                // Short lists may have a mark on each number.
                if c == b'[' && !v.is_empty() && v.iter().all(|x| matches!(x, Data::Int(_))) {
                    return Ok(Data::Ints(v.iter().map(|x| x.int().unwrap() as i32).collect()));
                }
                if c == b'[' && !v.is_empty() && v.iter().all(|x| matches!(x, Data::Int(_) | Data::Float(_))) {
                    return Ok(Data::Floats(v.iter().map(|x| if let Data::Float(f) = x { *f as f32 } else { x.int().unwrap() as f32 }).collect()));
                }
                Data::List(v)
            }
            _ => bail!("unknown mark {c:#x}"),
        })
    }

    fn many(&mut self, kind: u8, n: usize) -> Result<Data> {
        let size = match kind {
            0x10 => {
                let b = self.take(n.div_ceil(32).checked_mul(4).context("bad length")?)?;
                return Ok(Data::Ints((0..n).map(|i| (b[i / 8] >> (i % 8) & 1) as i32).collect()));
            }
            0x26 => return Ok(Data::List((0..n).map(|_| self.known().map(Data::Text)).collect::<Result<_>>()?)),
            0x27 => return Ok(Data::List((0..n).map(|_| self.word().map(Data::Text)).collect::<Result<_>>()?)),
            0x11 | 0x21 => 1,
            0x12 | 0x18 | 0x22 => 2,
            0x13 | 0x19 => 4,
            0x14 | 0x1a => 8,
            _ => bail!("unknown numbers {kind:#x}"),
        };
        let b = self.take(n.checked_mul(size).context("bad length")?)?;
        macro_rules! all {
            ($t:ty, $f:expr) => {
                b.chunks_exact(size_of::<$t>()).map(|x| $f(<$t>::from_le_bytes(x.try_into().unwrap()))).collect()
            };
        }
        Ok(match kind {
            0x11 => Data::Ints(all!(i8, |x| x as i32)),
            0x21 => Data::Ints(all!(u8, |x| x as i32)),
            0x12 => Data::Ints(all!(i16, |x| x as i32)),
            0x22 => Data::Ints(all!(u16, |x| x as i32)),
            0x13 => Data::Ints(all!(i32, |x| x)),
            0x14 => Data::Ints(all!(i64, |x| x as i32)),
            0x18 => Data::Floats(all!(u16, |x| half::f16::from_bits(x).to_f32())),
            0x19 => Data::Floats(all!(f32, |x| x)),
            _ => Data::Floats(all!(f64, |x| x as f32)),
        })
    }
}

/// `.sc`: after a head of some bytes one Blosc chunk follows the other, and then a list of where they are.
fn blocks(b: &[u8]) -> Result<Vec<u8>> {
    let four = |at: usize| b.get(at..at + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap()) as usize);
    let n = b.get(4..8).context("途中で切れています")?;
    let mut at = 12 + u32::from_be_bytes(n.try_into().unwrap()) as usize;
    let mut all = vec![];
    while b.get(at) == Some(&2) {
        let Some(c) = four(at + 12).filter(|n| *n >= 16).and_then(|n| b.get(at..at + n)) else { bail!("途中で切れています") };
        all.push(c);
        at += c.len();
    }
    let all = all.into_par_iter().map(chunk).collect::<Result<Vec<_>>>()?;
    Ok(all.concat())
}

fn chunk(b: &[u8]) -> Result<Vec<u8>> {
    let four = |at: usize| b.get(at..at + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap()) as usize).context("途中で切れています");
    let (flags, wide, len, block) = (b[2], b[3] as usize, four(4)?, four(8)?);
    // Nothing gets smaller than that.
    if len > b.len().saturating_mul(260) || len > 0 && (block == 0 || wide == 0) {
        bail!("bad chunk");
    }
    if flags & 2 != 0 {
        return Ok(b.get(16..16 + len).context("途中で切れています")?.to_vec());
    }
    if flags >> 5 != 1 || flags & 4 != 0 {
        bail!("圧縮方法 {flags:#x} には対応していません");
    }
    let (mut out, mut flat) = (vec![0; len], vec![]);
    for (i, to) in out.chunks_mut(block.max(1)).enumerate() {
        let mut at = four(16 + i * 4)?;
        let n = to.len();
        let parts = if flags & 0x10 == 0 && wide <= 16 && block / wide >= 128 && n == block { wide } else { 1 };
        flat.clear();
        flat.resize(n, 0u8);
        for p in flat.chunks_mut((n / parts).max(1)) {
            let size = four(at)?;
            let from = b.get(at + 4..).and_then(|b| b.get(..size)).context("途中で切れています")?;
            at += 4 + size;
            if size == p.len() {
                p.copy_from_slice(from);
            } else if lz4_flex::block::decompress_into(from, p).map_err(|e| anyhow::anyhow!("LZ4: {e}"))? != p.len() {
                bail!("bad block");
            }
        }
        if flags & 1 == 0 || wide < 2 {
            to.copy_from_slice(&flat);
            continue;
        }
        // The first bytes of all numbers, then all second ones.
        let m = n / wide;
        for (k, all) in flat[..m * wide].chunks_exact(m.max(1)).enumerate() {
            all.iter().zip(to[k..].iter_mut().step_by(wide)).for_each(|(a, b)| *b = *a);
        }
        to[m * wide..].copy_from_slice(&flat[m * wide..]);
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// One chunk, with each block in as many parts as there are bytes in a number.
    pub fn pack(data: &[u8]) -> Vec<u8> {
        let (wide, block) = (4, 4096);
        let n = data.len().div_ceil(block);
        let (mut at, mut body) = (vec![], vec![]);
        for b in data.chunks(block) {
            at.extend((16 + n as u32 * 4 + body.len() as u32).to_le_bytes());
            let m = b.len() / wide;
            let mut flat: Vec<u8> = (0..wide).flat_map(|k| (0..m).map(move |i| b[i * wide + k])).collect();
            flat.extend(&b[m * wide..]);
            for p in flat.chunks(if b.len() == block { block / wide } else { b.len() }) {
                let c = lz4_flex::block::compress(p);
                let c = if c.len() >= p.len() { p } else { &c[..] };
                body.extend((c.len() as u32).to_le_bytes());
                body.extend(c);
            }
        }
        let mut c = vec![2, 1, 0x21, wide as u8];
        [data.len(), block, 16 + at.len() + body.len()].iter().for_each(|n| c.extend((*n as u32).to_le_bytes()));
        [b"scf1\0\0\0\0\0\0\0\x04".to_vec(), c, at, body, b"\0\0\0\x08\0\0\0\0\0\0\0\0\x0bfcs".to_vec()].concat()
    }

    #[test]
    fn unpacks() {
        let data: Vec<u8> = (0..5000u32).flat_map(|i| (i * i / 7).to_le_bytes()).chain([1, 2, 3]).collect();
        let p = pack(&data);
        assert!(blocks(&p).unwrap() == data);
        for n in (0..p.len()).step_by(37) {
            let _ = blocks(&p[..n]);
            let mut q = p.clone();
            q[n] ^= 0xff;
            let _ = blocks(&q);
        }
    }

    #[test]
    fn bytes_and_text() {
        let mut b = b"\x7fNSJb[".to_vec();
        b.extend(b"\x2b\x01\x03abc\x26\x01\x2c\x40\x12\x02\x05\0\xff\xff,\x40\x10\x03\x05\0\0\0,\x27\x01x,\x7b\x26\x01:\x11\x07\x7d,\x40\x18\x01\0\x3c,[\x11\x01,\x13\x02\0\0\0],\x31\x5d");
        let d = read(b.clone()).unwrap();
        let t = |s: &str| Data::Text(s.into());
        assert_eq!(d, Data::List(vec![t("abc"), Data::Ints(vec![5, -1]), Data::Ints(vec![1, 0, 1]), t("x"), Data::List(vec![t("abc"), Data::Int(7)]), Data::Floats(vec![1.0]), Data::Ints(vec![1, 2]), Data::Int(1)]));
        for n in 0..b.len() {
            assert!(read(b[..n].to_vec()).is_err());
        }
        let d = read(br#" ["a",[1,2],[1,2.5],{"k":[true,false]},[],null]"#.to_vec()).unwrap();
        assert_eq!(d, Data::List(vec![t("a"), Data::Ints(vec![1, 2]), Data::Floats(vec![1.0, 2.5]), Data::List(vec![t("k"), Data::Ints(vec![1, 0])]), Data::List(vec![]), Data::Nothing]));
        assert!(read(b"PGEOMETRY V5".to_vec()).is_err() && read(vec![]).is_err());
    }
}
