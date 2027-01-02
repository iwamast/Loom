//! Files made of text: the beginning of them, in whichever encoding it was written.
use crate::ink::{self, Ink};
use anyhow::{Context, Result};
use std::{io::Read, path::Path};

/// Only this much of a file is read, in bytes.
pub const MOST: usize = 4 << 20;
/// A list with more rows than this would not scroll evenly.
const MOST_ROWS: usize = 200_000;
/// A longer line goes on in the next row: drawing it at once takes too long.
const MOST_CHARS: usize = 1000;
const TAB: usize = 4;

/// Part of a line, or all of it, without its end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    pub from: usize,
    pub to: usize,
    /// From 1, or 0 where the line above goes on.
    pub number: usize,
}

pub struct Text {
    /// Every line ends with `\n` alone.
    pub all: String,
    pub rows: Vec<Row>,
    /// In their order, and none reaches into another.
    pub inks: Vec<(usize, usize, Ink)>,
    pub encoding: &'static str,
    pub language: &'static str,
    /// There is more in the file.
    pub more: bool,
    /// The row that takes most room.
    pub widest: usize,
}

/// Made of text, but how to show it is not decided yet.
fn is_apart(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("sbs"))
}

/// Text by its name, so that it is worth fetching.
pub fn is_known(p: &Path) -> bool {
    !is_apart(p) && ink::known(p)
}

/// Nothing if the file is not made of text.
pub fn read(p: &Path) -> Result<Option<Text>> {
    if is_apart(p) {
        return Ok(None);
    }
    let mut f = std::fs::File::open(p).context("開けません")?;
    let mut v = Vec::new();
    // Most files of other programs end here.
    (&mut f).take(8 << 10).read_to_end(&mut v)?;
    if !may_be(&v) {
        return Ok(None);
    }
    f.take((MOST + 1).saturating_sub(v.len()) as u64).read_to_end(&mut v)?;
    let more = v.len() > MOST;
    v.truncate(MOST);
    if !may_be(&v) {
        return Ok(None);
    }
    let known = is_known(p);
    let (all, encoding) = match decode(&v, more) {
        Some(x) => x,
        None if known => (String::from_utf8_lossy(&v).into_owned(), "不明"),
        None => return Ok(None),
    };
    if !known && all.chars().any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r' | '\x0c' | '\x1b')) {
        return Ok(None);
    }
    Ok(Some(lay(all, encoding, more, p)))
}

fn may_be(v: &[u8]) -> bool {
    wide(v).is_some() || !v.contains(&0) && !v.starts_with(b"%PDF")
}

fn wide(v: &[u8]) -> Option<&'static encoding_rs::Encoding> {
    match v {
        [0xff, 0xfe, ..] => Some(encoding_rs::UTF_16LE),
        [0xfe, 0xff, ..] => Some(encoding_rs::UTF_16BE),
        _ => None,
    }
}

/// A character that is cut in half at the end is left out if the file goes on.
fn decode(v: &[u8], more: bool) -> Option<(String, &'static str)> {
    if let Some(e) = wide(v) {
        return strict(e, v, more).map(|s| (s, "UTF-16"));
    }
    let (v, name) = v.strip_prefix(b"\xef\xbb\xbf").map_or((v, "UTF-8"), |v| (v, "UTF-8（BOM 付き）"));
    match std::str::from_utf8(v) {
        Ok(s) => Some((s.into(), name)),
        Err(e) if more && e.error_len().is_none() => Some((String::from_utf8_lossy(&v[..e.valid_up_to()]).into_owned(), name)),
        Err(_) => strict(encoding_rs::SHIFT_JIS, v, more).map(|s| (s, "Shift_JIS")),
    }
}

fn strict(e: &'static encoding_rs::Encoding, v: &[u8], more: bool) -> Option<String> {
    let mut d = e.new_decoder_with_bom_removal();
    let mut s = String::with_capacity(d.max_utf8_buffer_length_without_replacement(v.len())?);
    let (r, _) = d.decode_to_string_without_replacement(v, &mut s, !more);
    (r == encoding_rs::DecoderResult::InputEmpty).then_some(s)
}

fn lay(mut all: String, encoding: &'static str, mut more: bool, p: &Path) -> Text {
    if all.contains('\r') {
        all = all.replace("\r\n", "\n").replace('\r', "\n");
    }
    // Half a line at the end would look like a whole one.
    if more && let Some(i) = all.rfind('\n') {
        all.truncate(i);
    }
    let (mut rows, mut from) = (Vec::new(), 0);
    let (mut widest, mut most) = (0, 0);
    'lines: for (n, line) in all.split('\n').enumerate() {
        let (mut a, mut number) = (0, n + 1);
        loop {
            let (mut wide, mut b) = (0, line.len());
            for (k, (i, c)) in line[a..].char_indices().enumerate() {
                if k == MOST_CHARS {
                    b = a + i;
                    break;
                }
                wide += match c {
                    '\t' => TAB,
                    c if c < '\u{1100}' => 1,
                    _ => 2,
                };
            }
            if rows.len() == MOST_ROWS {
                more = true;
                break 'lines;
            }
            if wide > most {
                (widest, most) = (rows.len(), wide);
            }
            rows.push(Row { from: from + a, to: from + b, number });
            (a, number) = (b, 0);
            if a == line.len() {
                break;
            }
        }
        from += line.len() + 1;
    }
    // The end of the last line does not begin another one.
    if rows.len() > 1 && rows.last().is_some_and(|r| r.from == r.to && r.from == all.len()) {
        rows.pop();
    }
    all.truncate(rows.last().map_or(0, |r| r.to));
    let (language, inks) = ink::inks(p, &all);
    Text { all, rows, inks, encoding, language, more, widest }
}

impl Text {
    pub fn lines(&self) -> usize {
        self.rows.iter().rev().find(|r| r.number > 0).map_or(0, |r| r.number)
    }

    /// A row as it is drawn: a tab is as many spaces as it takes to the next stop.
    pub fn drawn(&self, row: usize) -> String {
        let mut s = String::new();
        let mut at = 0;
        for c in self.all[self.rows[row].from..self.rows[row].to].chars() {
            let n = if c == '\t' { TAB - at % TAB } else { 1 };
            match c {
                '\t' => s.extend(std::iter::repeat_n(' ', n)),
                // As long as they were, and not seen.
                c if c.is_control() => s.extend(std::iter::repeat_n(' ', c.len_utf8())),
                c => s.push(c),
            }
            at += n;
        }
        s
    }

    /// Where a place of the text is in the row as it is drawn.
    pub fn to_drawn(&self, row: usize, at: usize) -> usize {
        let r = self.rows[row];
        // So it is with nearly all of them, and a long row asks often.
        if !self.all[r.from..r.to].contains('\t') {
            return at.clamp(r.from, r.to) - r.from;
        }
        self.walk(row).find(|x| x.0 >= at.clamp(r.from, r.to)).map_or(0, |x| x.1)
    }

    /// And back. In the middle of a tab it is the nearer end.
    pub fn from_drawn(&self, row: usize, at: usize) -> usize {
        let mut last = (self.rows[row].from, 0);
        for x in self.walk(row) {
            if x.1 >= at {
                return if at - last.1 < x.1 - at { last.0 } else { x.0 };
            }
            last = x;
        }
        last.0
    }

    /// Both places of every character of a row, and of its end.
    fn walk(&self, row: usize) -> impl Iterator<Item = (usize, usize)> + '_ {
        let r = self.rows[row];
        let (mut a, mut b, mut at) = (r.from, 0, 0);
        std::iter::once((a, b)).chain(self.all[r.from..r.to].chars().map(move |c| {
            let n = if c == '\t' { TAB - at % TAB } else { 1 };
            a += c.len_utf8();
            b += if c == '\t' { n } else { c.len_utf8() };
            at += n;
            (a, b)
        }))
    }

    /// What is coloured in a row, as it is drawn.
    pub fn inks_of(&self, row: usize) -> Vec<(std::ops::Range<usize>, Ink)> {
        let r = self.rows[row];
        let first = self.inks.partition_point(|i| i.1 <= r.from);
        self.inks[first..].iter().take_while(|i| i.0 < r.to).map(|i| (self.to_drawn(row, i.0)..self.to_drawn(row, i.1), i.2)).filter(|i| !i.0.is_empty()).collect()
    }

    /// The word around a place, or the one character there.
    pub fn word(&self, at: usize) -> (usize, usize) {
        let is = |c: char| c.is_alphanumeric() || c == '_';
        let back = self.all[..at].chars().rev().take_while(|c| is(*c)).map(char::len_utf8).sum::<usize>();
        let on = self.all[at..].chars().take_while(|c| is(*c)).map(char::len_utf8).sum::<usize>();
        match self.all[at..].chars().next() {
            Some(c) if back + on == 0 && c != '\n' => (at, at + c.len_utf8()),
            _ => (at - back, at + on),
        }
    }

    /// Which row a place is in.
    pub fn row_of(&self, at: usize) -> usize {
        self.rows.partition_point(|r| r.from <= at).saturating_sub(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(name: &str, v: &[u8]) -> Option<Text> {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join(name);
        std::fs::write(&p, v).unwrap();
        read(&p).unwrap()
    }

    #[test]
    fn encodings_are_told_apart() {
        let s = "# 草むらの配置\nprint(1)";
        let (jis, _, _) = encoding_rs::SHIFT_JIS.encode(s);
        let le: Vec<u8> = [0xff, 0xfe].into_iter().chain(s.encode_utf16().flat_map(u16::to_le_bytes)).collect();
        let be: Vec<u8> = [0xfe, 0xff].into_iter().chain(s.encode_utf16().flat_map(u16::to_be_bytes)).collect();
        let bom = [b"\xef\xbb\xbf", s.as_bytes()].concat();
        for (v, e) in [(s.as_bytes(), "UTF-8"), (&bom, "UTF-8（BOM 付き）"), (&jis, "Shift_JIS"), (&le, "UTF-16"), (&be, "UTF-16")] {
            for name in ["a.py", "a.unheard"] {
                let t = of(name, v).unwrap();
                assert_eq!((t.all.as_str(), t.encoding, t.more), (s, e, false));
            }
        }
    }

    #[test]
    fn other_files_are_not_text() {
        assert!(of("a.uasset", b"\xc1\x83\x2a\x9e\0\0\0").is_none());
        assert!(of("a.usd", b"PXR-USDC\0\x08").is_none());
        assert!(of("a.usd", b"#usda 1.0\n").is_some());
        assert!(of("a.dat", b"ab\x01\x02").is_none());
        assert!(of("a.dat", b"\xff\x80\xa0").is_none());
        assert!(of("a.pdf", b"%PDF-1.7\n").is_none());
        assert!(of("a.sbs", b"<?xml version=\"1.0\"?>").is_none());
        // A known one is shown even if some of it cannot be read.
        assert_eq!(of("a.log", b"ab\xff\xff").unwrap().encoding, "不明");
        assert_eq!(of("a.txt", b"").unwrap().rows.len(), 1);
        assert!(is_known(Path::new("A.PY")) && !is_known(Path::new("a.sbs")) && !is_known(Path::new("a.uasset")));
    }

    #[test]
    fn only_the_beginning_of_large_files() {
        let line = "草".repeat(33) + "\n";
        let t = of("a.txt", line.repeat(MOST / 100 + 9).as_bytes()).unwrap();
        assert!(t.more && t.all.len() <= MOST);
        assert_eq!((t.lines(), t.all.ends_with('草')), (MOST / 100, true));
        let (jis, _, _) = encoding_rs::SHIFT_JIS.encode("a草");
        let t = of("a.txt", &[&jis[..1], &jis[1..].repeat(MOST)].concat()).unwrap();
        assert!(t.more && t.encoding == "Shift_JIS");
        let t = of("a.txt", &b"\n".repeat(MOST_ROWS + 5)).unwrap();
        assert!(t.more && t.rows.len() == MOST_ROWS);
    }

    #[test]
    fn rows() {
        let t = of("a.txt", b"a\r\n\r\nbc\rd\n").unwrap();
        assert_eq!((t.all.as_str(), t.rows.len(), t.lines(), t.widest), ("a\n\nbc\nd", 4, 4, 2));
        let long = format!("{}\nend", "あ".repeat(MOST_CHARS * 2 + 1));
        let t = of("a.txt", long.as_bytes()).unwrap();
        assert_eq!(t.rows.iter().map(|r| r.number).collect::<Vec<_>>(), [1, 0, 0, 2]);
        assert_eq!((t.all.as_str(), t.lines()), (long.as_str(), 2));
        assert_eq!((t.row_of(MOST_CHARS * 3), t.row_of(long.len())), (1, 3));
    }

    #[test]
    fn tabs_keep_their_place() {
        let t = of("a.txt", "a\t草\tb".as_bytes()).unwrap();
        assert_eq!(t.drawn(0), "a   草   b");
        for (a, b) in [(0, 0), (1, 1), (2, 4), (5, 7), (6, 10), (7, 11)] {
            assert_eq!((t.to_drawn(0, a), t.from_drawn(0, b)), (b, a));
        }
        assert_eq!((t.from_drawn(0, 2), t.from_drawn(0, 3)), (1, 2));
        assert_eq!((t.word(2), t.word(6), t.word(1)), ((2, 5), (6, 7), (0, 1)));
    }
}
