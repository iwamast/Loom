//! Reads the checksums in the headers of a RAR 5 archive.
use std::ffi::OsString;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};

const SIGN: &[u8] = b"Rar!\x1a\x07\x01\x00";

fn num(b: &mut &[u8]) -> Option<u64> {
    let mut n = 0;
    for i in 0..10 {
        let (c, rest) = b.split_first()?;
        *b = rest;
        n |= ((c & 127) as u64) << (7 * i);
        if c & 128 == 0 {
            return Some(n);
        }
    }
    None
}

/// For each entry in order, the checksum of its contents if it has one. Empty when this is not RAR 5.
pub fn sums(parts: &[OsString]) -> Vec<Option<u32>> {
    let mut out = vec![];
    for p in parts {
        // Whatever cannot be understood here is left to the library to complain about.
        let _ = File::open(p).ok().and_then(|f| volume(&mut BufReader::new(f), &mut out));
    }
    out
}

fn volume(f: &mut (impl Read + Seek), out: &mut Vec<Option<u32>>) -> Option<()> {
    let mut sign = [0; 8];
    f.read_exact(&mut sign).ok()?;
    if sign != SIGN {
        return None;
    }
    loop {
        // Checksum of the header, then its length in up to three bytes.
        let mut head = [0; 5];
        f.read_exact(&mut head).ok()?;
        let mut len = head[4..].to_vec();
        while len.last()? & 128 != 0 {
            let mut c = [0];
            f.read_exact(&mut c).ok()?;
            len.push(c[0]);
            if len.len() > 4 {
                return None;
            }
        }
        let mut body = vec![0; num(&mut &len[..])? as usize];
        f.read_exact(&mut body).ok()?;
        let b = &mut &body[..];
        let (kind, flags) = (num(b)?, num(b)?);
        if flags & 1 != 0 {
            num(b)?; // extra area
        }
        let data = if flags & 2 != 0 { num(b)? } else { 0 };
        match kind {
            2 => {
                let what = num(b)?;
                num(b)?; // size
                num(b)?; // attributes
                if what & 2 != 0 {
                    *b = b.get(4..)?;
                }
                let sum = if what & 4 != 0 { Some(u32::from_le_bytes(b.get(..4)?.try_into().ok()?)) } else { None };
                let (before, after) = (flags & 8 != 0, flags & 16 != 0);
                // Of a file in several parts, the last one has the checksum of the whole.
                let sum = sum.filter(|_| !after);
                if before && !out.is_empty() { *out.last_mut()? = sum } else { out.push(sum) }
            }
            5 => return Some(()),
            _ => {}
        }
        f.seek(SeekFrom::Current(data as i64)).ok()?;
    }
}
