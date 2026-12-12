use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::io::Write as _;

use firefly_layout::{Face, FontSystem};
use miniz_oxide::deflate::compress_to_vec_zlib;
use rustybuzz::ttf_parser::{self, GlyphId, Tag};

use crate::glyphs::CapturedGlyph;

struct EmbeddedFont {
    obj: usize,
    font: u32,
    used: BTreeMap<u16, String>,
}

pub struct PdfWriter {
    out: Vec<u8>,
    offsets: Vec<usize>,
    pages: Vec<usize>,
    fonts: Vec<EmbeddedFont>,
    font_ix: HashMap<u32, usize>,
}

const FIRST_FREE: usize = 4;

impl Default for PdfWriter {
    fn default() -> Self {
        Self::new()
    }
}

pub fn can_embed(face: &Face) -> bool {
    let raw = face.rb.raw_face();
    raw.table(Tag::from_bytes(b"glyf")).is_some()
        && raw.table(Tag::from_bytes(b"loca")).is_some()
        && raw.table(Tag::from_bytes(b"head")).is_some()
        && raw.table(Tag::from_bytes(b"hmtx")).is_some()
        && !matches!(face.rb.permissions(), Some(ttf_parser::Permissions::Restricted))
}

impl PdfWriter {
    pub fn new() -> Self {
        let mut w = PdfWriter {
            out: Vec::new(),
            offsets: vec![0; FIRST_FREE - 1],
            pages: Vec::new(),
            fonts: Vec::new(),
            font_ix: HashMap::new(),
        };
        w.out.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
        w
    }

    fn begin_obj(&mut self) -> usize {
        let n = self.offsets.len() + 1;
        self.offsets.push(self.out.len());
        self.out.extend_from_slice(format!("{n} 0 obj\n").as_bytes());
        n
    }

    fn reserve_obj(&mut self) -> usize {
        self.offsets.push(0);
        self.offsets.len()
    }

    fn begin_reserved(&mut self, n: usize) {
        self.offsets[n - 1] = self.out.len();
        self.out.extend_from_slice(format!("{n} 0 obj\n").as_bytes());
    }

    fn stream_obj(&mut self, dict: &str, data: &[u8]) -> usize {
        let n = self.begin_obj();
        self.write_stream(dict, data);
        n
    }

    fn write_stream(&mut self, dict: &str, data: &[u8]) {
        self.out.extend_from_slice(format!("<< {dict} /Length {} >>\nstream\n", data.len()).as_bytes());
        self.out.extend_from_slice(data);
        self.out.extend_from_slice(b"\nendstream\nendobj\n");
    }

    #[cfg(test)]
    pub fn add_page(&mut self, width_pt: f32, height_pt: f32, w: usize, h: usize, pixels: &[u32]) {
        self.add_page_text(width_pt, height_pt, w, h, pixels, &[]);
    }

    pub fn add_page_text(
        &mut self,
        width_pt: f32,
        height_pt: f32,
        w: usize,
        h: usize,
        pixels: &[u32],
        glyphs: &[CapturedGlyph],
    ) {
        let mut rgb = Vec::with_capacity(w * h * 3);
        for &p in &pixels[..w * h] {
            rgb.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
        }
        let data = compress_to_vec_zlib(&rgb, 6);
        let img = self.stream_obj(
            &format!("/Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode"),
            &data,
        );

        let mut content = format!("q {width_pt:.3} 0 0 {height_pt:.3} 0 0 cm /Im0 Do Q\n");
        let used = self.text_ops(&mut content, width_pt, height_pt, w, h, glyphs);
        let cdata = compress_to_vec_zlib(content.as_bytes(), 6);
        let cs = self.stream_obj("/Filter /FlateDecode", &cdata);

        let font_res: String = if used.is_empty() {
            String::new()
        } else {
            let list: String = used.iter().map(|&i| format!("/F{i} {} 0 R ", self.fonts[i].obj)).collect();
            format!(" /Font << {list}>>")
        };
        let page = self.begin_obj();
        self.out.extend_from_slice(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width_pt:.3} {height_pt:.3}] /Resources << /XObject << /Im0 {img} 0 R >>{font_res} >> /Contents {cs} 0 R >>\nendobj\n"
            )
            .as_bytes(),
        );
        self.pages.push(page);
    }

    fn text_ops(
        &mut self,
        content: &mut String,
        width_pt: f32,
        height_pt: f32,
        w: usize,
        h: usize,
        glyphs: &[CapturedGlyph],
    ) -> BTreeSet<usize> {
        let mut used_fonts = BTreeSet::new();
        if glyphs.is_empty() || w == 0 || h == 0 {
            return used_fonts;
        }
        let (kx, ky) = (width_pt / w as f32, height_pt / h as f32);
        let full = [0, 0, w as i32, h as i32];
        let mut clip = full;
        let mut open = false;
        for g in glyphs {
            if g.clip != clip {
                if open {
                    content.push_str("ET\n");
                    open = false;
                }
                if clip != full {
                    content.push_str("Q\n");
                }
                clip = g.clip;
                if clip != full {
                    let (x0, y0, x1, y1) = (clip[0] as f32 * kx, height_pt - clip[3] as f32 * ky, clip[2] as f32 * kx, height_pt - clip[1] as f32 * ky);
                    let _ = writeln!(content, "q {x0:.3} {y0:.3} {:.3} {:.3} re W n", (x1 - x0).max(0.0), (y1 - y0).max(0.0));
                }
            }
            if !open {
                content.push_str("BT\n");
                open = true;
            }
            let ix = match self.font_ix.get(&g.font.id.0) {
                Some(&i) => i,
                None => {
                    let obj = self.reserve_obj();
                    self.fonts.push(EmbeddedFont { obj, font: g.font.id.0, used: BTreeMap::new() });
                    self.font_ix.insert(g.font.id.0, self.fonts.len() - 1);
                    self.fonts.len() - 1
                }
            };
            used_fonts.insert(ix);
            let e = self.fonts[ix].used.entry(g.glyph).or_default();
            if e.is_empty() && !g.text.is_empty() {
                e.push_str(&g.text);
            }
            let size = g.size_px * kx;
            let (r, gr, b) = ((g.color >> 16) & 0xFF, (g.color >> 8) & 0xFF, g.color & 0xFF);
            let (rf, gf, bf) = (r as f32 / 255.0, gr as f32 / 255.0, b as f32 / 255.0);
            let mode = if g.font.synth_bold {
                let lw = (g.size_px * 0.035).max(0.6) * kx;
                let _ = writeln!(content, "{rf:.3} {gf:.3} {bf:.3} RG {lw:.3} w");
                2
            } else {
                0
            };
            let skew = if g.font.synth_italic { 0.2 } else { 0.0 };
            let _ = writeln!(
                content,
                "/F{ix} {size:.3} Tf {rf:.3} {gf:.3} {bf:.3} rg {mode} Tr {:.4} 0 {skew:.2} 1 {:.3} {:.3} Tm <{:04X}> Tj",
                g.scale_x,
                g.x * kx,
                height_pt - g.y * ky,
                g.glyph
            );
        }
        if open {
            content.push_str("ET\n");
        }
        if clip != full {
            content.push_str("Q\n");
        }
        used_fonts
    }

    fn write_fonts(&mut self, fonts: &FontSystem) {
        let list = std::mem::take(&mut self.fonts);
        for (n, ef) in list.iter().enumerate() {
            let face = fonts.face(firefly_layout::FontId(ef.font));
            let tag = subset_tag(n);
            let glyphs: BTreeSet<u16> = ef.used.keys().copied().collect();
            let Some(sub) = subset_ttf(&face.rb, &glyphs) else {
                self.begin_reserved(ef.obj);
                self.out.extend_from_slice(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n");
                continue;
            };
            let upem = face.rb.units_per_em().max(1) as f32;
            let scale = |v: f32| (v * 1000.0 / upem).round() as i32;
            let base = format!("{tag}+{}", ps_name(&face.rb).unwrap_or_else(|| format!("Firefly{n}")));

            let data = compress_to_vec_zlib(&sub, 6);
            let file = self.stream_obj(&format!("/Length1 {} /Filter /FlateDecode", sub.len()), &data);

            let bb = face.rb.global_bounding_box();
            let cap = face.rb.capital_height().map_or_else(|| scale(face.rb.ascender() as f32 * 0.7), |c| scale(c as f32));
            let desc = self.begin_obj();
            let _ = write!(
                self.out,
                "<< /Type /FontDescriptor /FontName /{base} /Flags 4 /FontBBox [{} {} {} {}] /ItalicAngle 0 /Ascent {} /Descent {} /CapHeight {cap} /StemV 80 /FontFile2 {file} 0 R >>\nendobj\n",
                scale(bb.x_min as f32),
                scale(bb.y_min as f32),
                scale(bb.x_max as f32),
                scale(bb.y_max as f32),
                scale(face.rb.ascender() as f32),
                scale(face.rb.descender() as f32),
            );

            let mut widths = String::new();
            for &g in ef.used.keys() {
                let adv = face.rb.glyph_hor_advance(GlyphId(g)).unwrap_or(0) as f32;
                let _ = write!(widths, "{g} [{}] ", scale(adv));
            }
            let cid = self.begin_obj();
            let _ = write!(
                self.out,
                "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{base} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {desc} 0 R /DW 1000 /W [ {widths}] /CIDToGIDMap /Identity >>\nendobj\n"
            );

            let cmap = to_unicode_cmap(&ef.used);
            let tu = self.stream_obj("", cmap.as_bytes());

            self.begin_reserved(ef.obj);
            let _ = write!(
                self.out,
                "<< /Type /Font /Subtype /Type0 /BaseFont /{base} /Encoding /Identity-H /DescendantFonts [ {cid} 0 R ] /ToUnicode {tu} 0 R >>\nendobj\n"
            );
        }
        self.fonts = list;
    }

    pub fn finish(mut self, title: &str, fonts: &FontSystem) -> Vec<u8> {
        self.write_fonts(fonts);
        let kids: String = self.pages.iter().map(|p| format!("{p} 0 R ")).collect();
        let pages_off = self.out.len();
        self.out
            .extend_from_slice(format!("2 0 obj\n<< /Type /Pages /Kids [ {kids}] /Count {} >>\nendobj\n", self.pages.len()).as_bytes());
        let catalog_off = self.out.len();
        self.out.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        let info_off = self.out.len();
        self.out
            .extend_from_slice(format!("3 0 obj\n<< /Title {} /Producer (Firefly) >>\nendobj\n", pdf_text_string(title)).as_bytes());
        self.offsets[0] = catalog_off;
        self.offsets[1] = pages_off;
        self.offsets[2] = info_off;
        let xref = self.out.len();
        let n = self.offsets.len() + 1;
        self.out.extend_from_slice(format!("xref\n0 {n}\n0000000000 65535 f \n").as_bytes());
        for &o in &self.offsets {
            self.out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
        }
        self.out.extend_from_slice(format!("trailer\n<< /Size {n} /Root 1 0 R /Info 3 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes());
        self.out
    }
}

fn ps_name(face: &rustybuzz::ttf_parser::Face) -> Option<String> {
    face.names()
        .into_iter()
        .filter(|n| n.name_id == rustybuzz::ttf_parser::name_id::POST_SCRIPT_NAME)
        .filter_map(|n| n.to_string())
        .map(|s| s.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(60).collect::<String>())
        .find(|s| !s.is_empty())
}

fn subset_tag(n: usize) -> String {
    let mut n = n;
    let mut s = String::new();
    for _ in 0..6 {
        s.push((b'A' + (n % 26) as u8) as char);
        n /= 26;
    }
    s
}

fn pdf_text_string(s: &str) -> String {
    let mut out = String::from("<FEFF");
    for u in s.encode_utf16() {
        out.push_str(&format!("{u:04X}"));
    }
    out.push('>');
    out
}

fn to_unicode_cmap(used: &BTreeMap<u16, String>) -> String {
    let mut s = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
    );
    let entries: Vec<(&u16, &String)> = used.iter().filter(|(_, t)| !t.is_empty()).collect();
    for chunk in entries.chunks(100) {
        let _ = writeln!(s, "{} beginbfchar", chunk.len());
        for (g, t) in chunk {
            let mut hex = String::new();
            for u in t.encode_utf16() {
                let _ = write!(hex, "{u:04X}");
            }
            let _ = writeln!(s, "<{g:04X}> <{hex}>");
        }
        s.push_str("endbfchar\n");
    }
    s.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    s
}

fn be16(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*b.get(i)?, *b.get(i + 1)?]))
}

fn be32(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_be_bytes([*b.get(i)?, *b.get(i + 1)?, *b.get(i + 2)?, *b.get(i + 3)?]))
}

fn checksum(data: &[u8]) -> u32 {
    let mut sum = 0u32;
    for c in data.chunks(4) {
        let mut w = [0u8; 4];
        w[..c.len()].copy_from_slice(c);
        sum = sum.wrapping_add(u32::from_be_bytes(w));
    }
    sum
}

pub fn subset_ttf(face: &ttf_parser::Face, glyphs: &BTreeSet<u16>) -> Option<Vec<u8>> {
    let raw = face.raw_face();
    let table = |t: &[u8; 4]| raw.table(Tag::from_bytes(t));
    let (head, hhea, maxp, hmtx, loca, glyf) =
        (table(b"head")?, table(b"hhea")?, table(b"maxp")?, table(b"hmtx")?, table(b"loca")?, table(b"glyf")?);
    let long_loca = be16(head, 50)? != 0;
    let count = be16(maxp, 4)? as usize;
    let range = |g: usize| -> Option<(usize, usize)> {
        let (a, b) = if long_loca {
            (be32(loca, g * 4)? as usize, be32(loca, g * 4 + 4)? as usize)
        } else {
            (be16(loca, g * 2)? as usize * 2, be16(loca, g * 2 + 2)? as usize * 2)
        };
        (b >= a && b <= glyf.len()).then_some((a, b))
    };

    let mut keep: BTreeSet<u16> = BTreeSet::from([0]);
    let mut stack: Vec<u16> = glyphs.iter().copied().filter(|&g| (g as usize) < count).collect();
    while let Some(g) = stack.pop() {
        if !keep.insert(g) && g != 0 {
            continue;
        }
        let Some((a, b)) = range(g as usize) else { continue };
        let data = &glyf[a..b];
        if data.len() < 10 || (be16(data, 0)? as i16) >= 0 {
            continue;
        }
        let mut i = 10;
        loop {
            let flags = be16(data, i)?;
            let part = be16(data, i + 2)?;
            if (part as usize) < count && !keep.contains(&part) {
                stack.push(part);
            }
            i += 4 + if flags & 0x0001 != 0 { 4 } else { 2 };
            i += if flags & 0x0008 != 0 {
                2
            } else if flags & 0x0040 != 0 {
                4
            } else if flags & 0x0080 != 0 {
                8
            } else {
                0
            };
            if flags & 0x0020 == 0 {
                break;
            }
        }
    }

    let mut new_glyf = Vec::new();
    let mut new_loca = Vec::with_capacity((count + 1) * 4);
    for g in 0..count {
        new_loca.extend_from_slice(&(new_glyf.len() as u32).to_be_bytes());
        if keep.contains(&(g as u16)) {
            if let Some((a, b)) = range(g) {
                new_glyf.extend_from_slice(&glyf[a..b]);
                while new_glyf.len() % 4 != 0 {
                    new_glyf.push(0);
                }
            }
        }
    }
    new_loca.extend_from_slice(&(new_glyf.len() as u32).to_be_bytes());

    let mut new_head = head.to_vec();
    if new_head.len() < 54 {
        return None;
    }
    new_head[8..12].copy_from_slice(&[0; 4]);
    new_head[50..52].copy_from_slice(&1u16.to_be_bytes());

    let mut tables: Vec<([u8; 4], Vec<u8>)> = vec![
        (*b"glyf", new_glyf),
        (*b"head", new_head),
        (*b"hhea", hhea.to_vec()),
        (*b"hmtx", hmtx.to_vec()),
        (*b"loca", new_loca),
        (*b"maxp", maxp.to_vec()),
    ];
    for t in [b"cvt ", b"fpgm", b"prep"] {
        if let Some(d) = table(t).filter(|d| d.len() <= 64 * 1024) {
            tables.push((*t, d.to_vec()));
        }
    }
    tables.sort_by_key(|t| t.0);

    let n = tables.len() as u16;
    let mut entry_selector = 0u16;
    while (1u32 << (entry_selector + 1)) <= n as u32 {
        entry_selector += 1;
    }
    let search_range = (1u16 << entry_selector) * 16;
    let mut out = Vec::new();
    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    out.extend_from_slice(&n.to_be_bytes());
    out.extend_from_slice(&search_range.to_be_bytes());
    out.extend_from_slice(&entry_selector.to_be_bytes());
    out.extend_from_slice(&(n * 16 - search_range).to_be_bytes());
    let mut offset = 12 + tables.len() * 16;
    let mut head_at = None;
    for (tag, data) in &tables {
        if tag == b"head" {
            head_at = Some(offset);
        }
        out.extend_from_slice(tag);
        out.extend_from_slice(&checksum(data).to_be_bytes());
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        offset += data.len().div_ceil(4) * 4;
    }
    for (_, data) in &tables {
        out.extend_from_slice(data);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    }
    if let Some(at) = head_at {
        let adj = 0xB1B0_AFBAu32.wrapping_sub(checksum(&out));
        out[at + 8..at + 12].copy_from_slice(&adj.to_be_bytes());
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glyphs::CapturedGlyph;
    use firefly_layout::Resolved;

    fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
        hay.windows(needle.len()).position(|w| w == needle)
    }

    #[test]
    fn writes_a_well_formed_file() {
        let mut w = PdfWriter::new();
        w.add_page(595.0, 842.0, 4, 2, &[0xFF0000, 0x00FF00, 0x0000FF, 0xFFFFFF, 0, 0, 0, 0]);
        w.add_page(595.0, 842.0, 2, 2, &[0xFFFFFF; 4]);
        let pdf = w.finish("시험 문서", &FontSystem::new());
        assert!(pdf.starts_with(b"%PDF-1.4"));
        assert!(find(&pdf, b"/Count 2").is_some());
        assert!(pdf.trim_ascii_end().ends_with(b"%%EOF"));
        let sx = find(&pdf, b"startxref\n").unwrap();
        let tail = std::str::from_utf8(&pdf[sx + 10..]).unwrap();
        let start: usize = tail.lines().next().unwrap().parse().unwrap();
        assert!(pdf[start..].starts_with(b"xref\n"));
        let table = std::str::from_utf8(&pdf[start..]).unwrap();
        let entries: Vec<&str> = table.lines().skip(3).take_while(|l| l.ends_with(" n ")).collect();
        assert_eq!(entries.len(), 3 + 3 * 2);
        for (i, e) in entries.iter().enumerate() {
            let off: usize = e[..10].parse().unwrap();
            assert!(pdf[off..].starts_with(format!("{} 0 obj", i + 1).as_bytes()), "객체 {}", i + 1);
        }
        assert!(find(&pdf, b"<FEFF").is_some());
    }

    #[test]
    fn to_unicode_maps_glyph_numbers_to_text() {
        let mut m = BTreeMap::new();
        m.insert(0x0102u16, "가".to_string());
        m.insert(0x0103, "fi".to_string());
        m.insert(0x0104, String::new());
        let s = to_unicode_cmap(&m);
        assert!(s.contains("<0102> <AC00>"), "{s}");
        assert!(s.contains("<0103> <00660069>"));
        assert!(!s.contains("<0104>"));
        assert!(s.contains("1 begincodespacerange") && s.contains("endcmap"));
    }

    #[test]
    fn subset_keeps_only_used_glyphs_with_the_same_numbers() {
        let mut fonts = FontSystem::new();
        let r = fonts.resolve("함초롬바탕", false, false);
        let face = fonts.face(r.id);
        if !can_embed(face) {
            return;
        }
        let ga = face.rb.glyph_index('가').unwrap().0;
        let gb = face.rb.glyph_index('나').unwrap().0;
        let gc = face.rb.glyph_index('A').unwrap().0;
        let sub = subset_ttf(&face.rb, &BTreeSet::from([ga, gc])).expect("부분 글꼴");
        let parsed = ttf_parser::Face::parse(&sub, 0).expect("다시 읽힘");
        assert_eq!(parsed.number_of_glyphs(), face.rb.number_of_glyphs());
        let outline = |f: &ttf_parser::Face, g: u16| {
            struct Count(usize);
            impl ttf_parser::OutlineBuilder for Count {
                fn move_to(&mut self, _: f32, _: f32) { self.0 += 1; }
                fn line_to(&mut self, _: f32, _: f32) { self.0 += 1; }
                fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) { self.0 += 1; }
                fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) { self.0 += 1; }
                fn close(&mut self) { self.0 += 1; }
            }
            let mut c = Count(0);
            f.outline_glyph(GlyphId(g), &mut c).map(|r| (r.x_min, r.y_min, r.x_max, r.y_max, c.0))
        };
        assert_eq!(outline(&parsed, ga), outline(&face.rb, ga));
        assert_eq!(outline(&parsed, gc), outline(&face.rb, gc));
        assert!(outline(&face.rb, gb).is_some() && outline(&parsed, gb).is_none(), "쓰지 않은 글리프는 비어야 한다");
        assert_eq!(parsed.glyph_hor_advance(GlyphId(ga)), face.rb.glyph_hor_advance(GlyphId(ga)));
        let orig = face.rb.raw_face().data.len();
        assert!(sub.len() < orig / 4 || sub.len() < 400_000, "{} / {orig}", sub.len());
    }

    #[test]
    fn a_page_with_text_embeds_a_font_and_a_to_unicode_map() {
        let mut fonts = FontSystem::new();
        let r: Resolved = fonts.resolve("함초롬바탕", false, false);
        if !can_embed(fonts.face(r.id)) {
            return;
        }
        let face = fonts.face(r.id);
        let glyph = |c: char| face.rb.glyph_index(c).unwrap().0;
        let run = |c: char, x: f32| CapturedGlyph {
            font: r,
            glyph: glyph(c),
            size_px: 40.0,
            scale_x: 1.0,
            x,
            y: 100.0,
            color: 0x112233,
            text: c.to_string(),
            clip: [0, 0, 200, 200],
        };
        let mut w = PdfWriter::new();
        w.add_page_text(100.0, 100.0, 200, 200, &vec![0xFFFFFF; 200 * 200], &[run('가', 10.0), run('나', 60.0), run('가', 110.0)]);
        let pdf = w.finish("글", &fonts);
        assert!(find(&pdf, b"/Subtype /Type0").is_some());
        assert!(find(&pdf, b"/CIDFontType2").is_some());
        assert!(find(&pdf, b"/FontFile2").is_some());
        assert!(find(&pdf, b"/Identity-H").is_some());
        assert!(find(&pdf, b"/Font << /F0 ").is_some());
        assert!(find(&pdf, b"<AC00>").is_some() && find(&pdf, b"<B098>").is_some());
        assert_eq!(pdf.windows(b"beginbfchar".len()).filter(|w| *w == b"beginbfchar").count(), 1);
        if let Some(name) = ps_name(&face.rb) {
            assert!(find(&pdf, format!("/BaseFont /AAAAAA+{name} ").as_bytes()).is_some(), "{name}");
        }
    }
}
