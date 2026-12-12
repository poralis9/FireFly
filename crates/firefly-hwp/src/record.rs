use std::ops::Range;

pub const BEGIN: u16 = 0x10;
pub const DOCUMENT_PROPERTIES: u16 = BEGIN;
pub const ID_MAPPINGS: u16 = BEGIN + 1;
pub const BIN_DATA: u16 = BEGIN + 2;
pub const FACE_NAME: u16 = BEGIN + 3;
pub const BORDER_FILL: u16 = BEGIN + 4;
pub const CHAR_SHAPE: u16 = BEGIN + 5;
pub const TAB_DEF: u16 = BEGIN + 6;
pub const NUMBERING: u16 = BEGIN + 7;
pub const BULLET: u16 = BEGIN + 8;
pub const PARA_SHAPE: u16 = BEGIN + 9;
pub const STYLE: u16 = BEGIN + 10;
pub const PARA_HEADER: u16 = BEGIN + 50;
pub const PARA_TEXT: u16 = BEGIN + 51;
pub const PARA_CHAR_SHAPE: u16 = BEGIN + 52;
pub const PARA_LINE_SEG: u16 = BEGIN + 53;
pub const CTRL_HEADER: u16 = BEGIN + 55;
pub const LIST_HEADER: u16 = BEGIN + 56;
pub const CTRL_DATA: u16 = BEGIN + 71;
pub const PAGE_DEF: u16 = BEGIN + 57;
pub const FOOTNOTE_SHAPE: u16 = BEGIN + 58;
pub const PAGE_BORDER_FILL: u16 = BEGIN + 59;
pub const SHAPE_COMPONENT: u16 = BEGIN + 60;
pub const TABLE: u16 = BEGIN + 61;
pub const SHAPE_LINE: u16 = BEGIN + 62;
pub const SHAPE_RECT: u16 = BEGIN + 63;
pub const SHAPE_ELLIPSE: u16 = BEGIN + 64;
pub const SHAPE_ARC: u16 = BEGIN + 65;
pub const SHAPE_POLYGON: u16 = BEGIN + 66;
pub const SHAPE_CURVE: u16 = BEGIN + 67;
pub const SHAPE_OLE: u16 = BEGIN + 68;
pub const SHAPE_PICTURE: u16 = BEGIN + 69;

#[derive(Clone, Debug)]
pub struct Rec {
    pub tag: u16,
    pub level: u16,
    pub all: Range<usize>,
    pub body: Range<usize>,
}

pub fn parse(b: &[u8]) -> Result<Vec<Rec>, String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 4 <= b.len() {
        let h = u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
        let tag = (h & 0x3FF) as u16;
        let level = ((h >> 10) & 0x3FF) as u16;
        let mut size = (h >> 20) as usize;
        let mut start = i + 4;
        if size == 0xFFF {
            let s = b.get(start..start + 4).ok_or("레코드 크기가 잘림")?;
            size = u32::from_le_bytes(s.try_into().unwrap()) as usize;
            start += 4;
        }
        let end = start.checked_add(size).filter(|&e| e <= b.len()).ok_or("레코드가 스트림 끝을 넘음")?;
        out.push(Rec { tag, level, all: i..end, body: start..end });
        i = end;
    }
    Ok(out)
}

pub fn push(out: &mut Vec<u8>, tag: u16, level: u16, data: &[u8]) {
    let base = (tag as u32 & 0x3FF) | ((level as u32 & 0x3FF) << 10);
    if data.len() >= 0xFFF {
        out.extend_from_slice(&(base | 0xFFF << 20).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    } else {
        out.extend_from_slice(&(base | (data.len() as u32) << 20).to_le_bytes());
    }
    out.extend_from_slice(data);
}

pub fn push_shifted(out: &mut Vec<u8>, src: &[u8], recs: &[Rec], delta: i32) {
    if delta != 0 {
        for r in recs {
            push(out, r.tag, (r.level as i32 + delta).max(0) as u16, &src[r.body.clone()]);
        }
        return;
    }
    let mut i = 0;
    while i < recs.len() {
        let mut j = i;
        while j + 1 < recs.len() && recs[j].all.end == recs[j + 1].all.start {
            j += 1;
        }
        out.extend_from_slice(&src[recs[i].all.start..recs[j].all.end]);
        i = j + 1;
    }
}

pub fn subtree_end(recs: &[Rec], i: usize) -> usize {
    let lv = recs[i].level;
    let mut j = i + 1;
    while j < recs.len() && recs[j].level > lv {
        j += 1;
    }
    j
}

pub struct Cur<'a> {
    pub b: &'a [u8],
    pub i: usize,
}

impl<'a> Cur<'a> {
    pub fn new(b: &'a [u8]) -> Self {
        Cur { b, i: 0 }
    }
    pub fn left(&self) -> usize {
        self.b.len().saturating_sub(self.i)
    }
    pub fn bytes(&mut self, n: usize) -> &'a [u8] {
        let s = self.b.get(self.i..(self.i + n).min(self.b.len())).unwrap_or(&[]);
        self.i += n;
        s
    }
    fn arr<const N: usize>(&mut self) -> [u8; N] {
        let mut a = [0u8; N];
        let s = self.bytes(N);
        a[..s.len()].copy_from_slice(s);
        a
    }
    pub fn u8(&mut self) -> u8 {
        self.arr::<1>()[0]
    }
    pub fn i8(&mut self) -> i8 {
        self.u8() as i8
    }
    pub fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.arr())
    }
    pub fn i16(&mut self) -> i16 {
        i16::from_le_bytes(self.arr())
    }
    pub fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.arr())
    }
    pub fn i32(&mut self) -> i32 {
        i32::from_le_bytes(self.arr())
    }
    pub fn f64(&mut self) -> f64 {
        f64::from_le_bytes(self.arr())
    }
    pub fn wstr(&mut self) -> String {
        let n = self.u16() as usize;
        let units: Vec<u16> = self.bytes(n * 2).chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&units)
    }
    pub fn wchar(&mut self) -> Option<char> {
        let v = self.u16();
        if v == 0 { None } else { char::from_u32(v as u32) }
    }
}

#[derive(Default)]
pub struct Buf(pub Vec<u8>);

impl Buf {
    pub fn u8(&mut self, v: u8) -> &mut Self {
        self.0.push(v);
        self
    }
    pub fn u16(&mut self, v: u16) -> &mut Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn i16(&mut self, v: i16) -> &mut Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn u32(&mut self, v: u32) -> &mut Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn i32(&mut self, v: i32) -> &mut Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn wstr(&mut self, s: &str) -> &mut Self {
        let units: Vec<u16> = s.encode_utf16().collect();
        self.u16(units.len() as u16);
        for u in units {
            self.u16(u);
        }
        self
    }
    pub fn wchar(&mut self, c: Option<char>) -> &mut Self {
        self.u16(c.map_or(0, |c| c as u32 as u16))
    }
    pub fn bytes(&mut self, b: &[u8]) -> &mut Self {
        self.0.extend_from_slice(b);
        self
    }
}

pub const fn ctrl_id(s: &[u8; 4]) -> u32 {
    (s[0] as u32) << 24 | (s[1] as u32) << 16 | (s[2] as u32) << 8 | s[3] as u32
}

#[cfg(test)]
pub fn ctrl_name(id: u32) -> String {
    id.to_be_bytes().iter().map(|&b| if b.is_ascii_graphic() || b == b' ' { b as char } else { '?' }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_record_uses_extended_size() {
        let mut out = Vec::new();
        push(&mut out, PARA_TEXT, 1, &[1, 2, 3]);
        push(&mut out, PARA_TEXT, 2, &vec![7; 5000]);
        let recs = parse(&out).unwrap();
        assert_eq!(recs.len(), 2);
        assert_eq!((recs[0].tag, recs[0].level, recs[0].body.len()), (PARA_TEXT, 1, 3));
        assert_eq!((recs[1].level, recs[1].body.len()), (2, 5000));
        assert_eq!(ctrl_name(ctrl_id(b"tbl ")), "tbl ");
    }
}
