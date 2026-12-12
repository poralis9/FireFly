pub struct TestFont {
    pub family: &'static str,
    pub ps_name: &'static str,
    pub file: &'static str,
    pub cff: bool,
    pub fs_type: u16,
}

pub const CFF_FONT: TestFont =
    TestFont { family: "Firefly CFF Test", ps_name: "FireflyCFFTest-Regular", file: "FireflyCffTest.otf", cff: true, fs_type: 0 };
pub const NO_EMBED_FONT: TestFont = TestFont {
    family: "Firefly NoEmbed Test",
    ps_name: "FireflyNoEmbedTest-Regular",
    file: "FireflyNoEmbedTest.ttf",
    cff: false,
    fs_type: 2,
};

const UPEM: u16 = 1000;
const ADVANCE: i16 = 600;
const SPACE: i16 = 300;

fn chars() -> Vec<char> {
    (0x21u8..=0x7E).map(char::from).chain("가나다라마바사".chars()).collect()
}

fn glyph_count() -> usize {
    chars().len() + 2
}

fn advance(g: usize) -> i16 {
    if g == 1 { SPACE } else { ADVANCE }
}

fn outline(g: usize) -> Vec<Vec<(i16, i16)>> {
    if g < 2 {
        return Vec::new();
    }
    let y = 90 + ((g - 2) % 7) as i16 * 75;
    vec![
        vec![(60, 0), (540, 0), (540, 700), (60, 700)],
        vec![(120, 60), (120, 640), (480, 640), (480, 60)],
        vec![(160, y), (440, y), (440, y + 50), (160, y + 50)],
    ]
}

fn put16(out: &mut Vec<u8>, vals: &[i32]) {
    for &v in vals {
        out.extend_from_slice(&(v as u16).to_be_bytes());
    }
}

fn put32(out: &mut Vec<u8>, vals: &[u32]) {
    for &v in vals {
        out.extend_from_slice(&v.to_be_bytes());
    }
}

pub fn make(f: &TestFont) -> Vec<u8> {
    let n = glyph_count();
    let mut tables: Vec<([u8; 4], Vec<u8>)> = Vec::new();

    let mut head = Vec::new();
    put32(&mut head, &[0x0001_0000, 0x0001_0000, 0, 0x5F0F_3CF5]);
    put16(&mut head, &[0x000B, UPEM as i32]);
    head.extend_from_slice(&[0; 16]);
    put16(&mut head, &[0, 0, 600, 700, 0, 8, 2, 1, 0]);
    tables.push((*b"head", head));

    let mut hhea = Vec::new();
    put32(&mut hhea, &[0x0001_0000]);
    put16(&mut hhea, &[880, -120, 0, ADVANCE as i32, 0, 0, 540, 1, 0, 0, 0, 0, 0, 0, 0, n as i32]);
    tables.push((*b"hhea", hhea));

    let mut maxp = Vec::new();
    if f.cff {
        put32(&mut maxp, &[0x0000_5000]);
        put16(&mut maxp, &[n as i32]);
    } else {
        put32(&mut maxp, &[0x0001_0000]);
        put16(&mut maxp, &[n as i32, 12, 3, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0]);
    }
    tables.push((*b"maxp", maxp));

    let mut hmtx = Vec::new();
    for g in 0..n {
        put16(&mut hmtx, &[advance(g) as i32, if outline(g).is_empty() { 0 } else { 60 }]);
    }
    tables.push((*b"hmtx", hmtx));

    let mut groups: Vec<(u32, u32, u32)> = vec![(0x20, 0x20, 1)];
    for (i, &c) in chars().iter().enumerate() {
        let (c, g) = (c as u32, i as u32 + 2);
        match groups.last_mut() {
            Some(last) if last.1 + 1 == c && last.2 + (last.1 - last.0) + 1 == g => last.1 = c,
            _ => groups.push((c, c, g)),
        }
    }
    let mut cmap = Vec::new();
    put16(&mut cmap, &[0, 1, 3, 10]);
    put32(&mut cmap, &[12]);
    put16(&mut cmap, &[12, 0]);
    put32(&mut cmap, &[16 + 12 * groups.len() as u32, 0, groups.len() as u32]);
    for (a, b, g) in &groups {
        put32(&mut cmap, &[*a, *b, *g]);
    }
    tables.push((*b"cmap", cmap));

    let names: [(u16, &str); 4] = [(1, f.family), (2, "Regular"), (4, f.family), (6, f.ps_name)];
    let mut name = Vec::new();
    put16(&mut name, &[0, names.len() as i32, 6 + 12 * names.len() as i32]);
    let mut strings = Vec::new();
    for (id, s) in names {
        let utf16: Vec<u8> = s.encode_utf16().flat_map(|u| u.to_be_bytes()).collect();
        put16(&mut name, &[3, 1, 0x409, id as i32, utf16.len() as i32, strings.len() as i32]);
        strings.extend_from_slice(&utf16);
    }
    name.extend_from_slice(&strings);
    tables.push((*b"name", name));

    let mut os2 = Vec::new();
    put16(&mut os2, &[4, ADVANCE as i32, 400, 5, f.fs_type as i32]);
    put16(&mut os2, &[650, 600, 0, 75, 650, 600, 0, 350, 50, 300, 0]);
    os2.extend_from_slice(&[0; 10]);
    put32(&mut os2, &[1, 1 << 24, 0, 0]);
    os2.extend_from_slice(b"GYOL");
    put16(&mut os2, &[0x0040, 0x20, 0xFFFF, 880, -120, 0, 880, 120]);
    put32(&mut os2, &[1 | 1 << 19, 0]);
    put16(&mut os2, &[500, 700, 0, 0x20, 2]);
    debug_assert_eq!(os2.len(), 96);
    tables.push((*b"OS/2", os2));

    let mut post = Vec::new();
    put32(&mut post, &[0x0003_0000, 0]);
    put16(&mut post, &[-100, 50]);
    put32(&mut post, &[0, 0, 0, 0, 0]);
    tables.push((*b"post", post));

    if f.cff {
        tables.push((*b"CFF ", cff_table(f)));
    } else {
        let (glyf, loca) = glyf_table();
        tables.push((*b"glyf", glyf));
        tables.push((*b"loca", loca));
    }
    sfnt(if f.cff { 0x4F54_544F } else { 0x0001_0000 }, tables)
}

fn sfnt(version: u32, mut tables: Vec<([u8; 4], Vec<u8>)>) -> Vec<u8> {
    tables.sort_by_key(|t| t.0);
    let n = tables.len() as u16;
    let mut sel = 0u16;
    while (1u32 << (sel + 1)) <= n as u32 {
        sel += 1;
    }
    let range = (1u16 << sel) * 16;
    let mut out = version.to_be_bytes().to_vec();
    put16(&mut out, &[n as i32, range as i32, sel as i32, (n * 16 - range) as i32]);
    let mut offset = 12 + tables.len() * 16;
    let mut head_at = 0;
    for (tag, data) in &tables {
        if tag == b"head" {
            head_at = offset;
        }
        out.extend_from_slice(tag);
        put32(&mut out, &[checksum(data), offset as u32, data.len() as u32]);
        offset += data.len().div_ceil(4) * 4;
    }
    for (_, data) in &tables {
        out.extend_from_slice(data);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    }
    let adj = 0xB1B0_AFBAu32.wrapping_sub(checksum(&out));
    out[head_at + 8..head_at + 12].copy_from_slice(&adj.to_be_bytes());
    out
}

fn checksum(data: &[u8]) -> u32 {
    data.chunks(4).fold(0u32, |sum, c| {
        let mut w = [0u8; 4];
        w[..c.len()].copy_from_slice(c);
        sum.wrapping_add(u32::from_be_bytes(w))
    })
}

fn glyf_table() -> (Vec<u8>, Vec<u8>) {
    let (mut glyf, mut loca) = (Vec::new(), Vec::new());
    for g in 0..glyph_count() {
        put32(&mut loca, &[glyf.len() as u32]);
        let cs: Vec<Vec<(i16, i16)>> = outline(g)
            .into_iter()
            .map(|mut c| {
                c.reverse();
                c
            })
            .collect();
        if cs.is_empty() {
            continue;
        }
        let pts = cs.concat();
        let xs = pts.iter().map(|p| p.0 as i32);
        let ys = pts.iter().map(|p| p.1 as i32);
        put16(&mut glyf, &[cs.len() as i32, xs.clone().min().unwrap(), ys.clone().min().unwrap(), xs.max().unwrap(), ys.max().unwrap()]);
        let mut end = 0;
        for c in &cs {
            end += c.len();
            put16(&mut glyf, &[end as i32 - 1]);
        }
        put16(&mut glyf, &[0]);
        glyf.extend(std::iter::repeat_n(1u8, pts.len()));
        let mut prev = 0;
        for p in &pts {
            put16(&mut glyf, &[p.0 as i32 - prev]);
            prev = p.0 as i32;
        }
        prev = 0;
        for p in &pts {
            put16(&mut glyf, &[p.1 as i32 - prev]);
            prev = p.1 as i32;
        }
        while glyf.len() % 4 != 0 {
            glyf.push(0);
        }
    }
    put32(&mut loca, &[glyf.len() as u32]);
    (glyf, loca)
}

fn cff_table(f: &TestFont) -> Vec<u8> {
    let charstrings: Vec<Vec<u8>> = (0..glyph_count()).map(charstring).collect();
    let name_index = cff_index(&[f.ps_name.as_bytes().to_vec()]);
    let empty = cff_index(&[]);
    let cs_index = cff_index(&charstrings);
    let private = vec![139, 20, 139, 21];
    let top_len = 17;
    let top_index_len = 2 + 1 + 2 + top_len;
    let cs_off = 4 + name_index.len() + top_index_len + empty.len() * 2;
    let priv_off = cs_off + cs_index.len();
    let mut top = Vec::new();
    for (vals, op) in [(vec![cs_off as i32], 17u8), (vec![private.len() as i32, priv_off as i32], 18)] {
        for v in vals {
            top.push(29);
            top.extend_from_slice(&v.to_be_bytes());
        }
        top.push(op);
    }
    let top_index = cff_index(&[top]);
    assert_eq!(top_index.len(), top_index_len);
    let mut out = vec![1, 0, 4, 4];
    for part in [&name_index, &top_index, &empty, &empty, &cs_index, &private] {
        out.extend_from_slice(part);
    }
    out
}

fn cff_index(items: &[Vec<u8>]) -> Vec<u8> {
    let mut out = (items.len() as u16).to_be_bytes().to_vec();
    if items.is_empty() {
        return out;
    }
    let total = items.iter().map(Vec::len).sum::<usize>() + 1;
    let size = match total {
        0..0x100 => 1,
        0x100..0x1_0000 => 2,
        0x1_0000..0x100_0000 => 3,
        _ => 4,
    };
    out.push(size as u8);
    let mut off = 1usize;
    out.extend_from_slice(&(off as u32).to_be_bytes()[4 - size..]);
    for it in items {
        off += it.len();
        out.extend_from_slice(&(off as u32).to_be_bytes()[4 - size..]);
    }
    for it in items {
        out.extend_from_slice(it);
    }
    out
}

fn charstring(g: usize) -> Vec<u8> {
    let mut out = Vec::new();
    cs_int(&mut out, advance(g) as i32);
    let mut cur = (0i32, 0i32);
    for c in outline(g) {
        for (k, &(x, y)) in c.iter().enumerate() {
            let p = (x as i32, y as i32);
            cs_int(&mut out, p.0 - cur.0);
            cs_int(&mut out, p.1 - cur.1);
            cur = p;
            if k == 0 {
                out.push(21);
            }
        }
        out.push(5);
    }
    out.push(14);
    out
}

fn cs_int(out: &mut Vec<u8>, v: i32) {
    match v {
        -107..=107 => out.push((v + 139) as u8),
        108..=1131 => out.extend_from_slice(&[((v - 108) / 256 + 247) as u8, ((v - 108) % 256) as u8]),
        -1131..=-108 => out.extend_from_slice(&[((-v - 108) / 256 + 251) as u8, ((-v - 108) % 256) as u8]),
        _ => {
            out.push(28);
            out.extend_from_slice(&(v as i16).to_be_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use firefly_layout::FontSystem;
    use firefly_model::Document;
    use rustybuzz::ttf_parser::{self, OutlineBuilder};

    use super::*;
    use crate::pdf::can_embed;
    use crate::ui::Ui;

    fn find(hay: &[u8], needle: &[u8]) -> bool {
        hay.windows(needle.len()).any(|w| w == needle)
    }

    struct Count(usize);
    impl OutlineBuilder for Count {
        fn move_to(&mut self, _: f32, _: f32) {
            self.0 += 1;
        }
        fn line_to(&mut self, _: f32, _: f32) {
            self.0 += 1;
        }
        fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) {
            self.0 += 1;
        }
        fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {
            self.0 += 1;
        }
        fn close(&mut self) {
            self.0 += 1;
        }
    }

    fn fonts_with_test_fonts() -> FontSystem {
        let mut fonts = FontSystem::new();
        fonts.load_font_data(make(&CFF_FONT));
        fonts.load_font_data(make(&NO_EMBED_FONT));
        fonts
    }

    #[test]
    fn generated_fonts_parse_with_the_expected_outlines() {
        for f in [&CFF_FONT, &NO_EMBED_FONT] {
            let data = make(f);
            let face = ttf_parser::Face::parse(&data, 0).unwrap_or_else(|e| panic!("{}: {e}", f.family));
            assert_eq!(face.number_of_glyphs() as usize, glyph_count());
            assert_eq!(face.tables().cff.is_some(), f.cff, "{}", f.family);
            assert_eq!(face.tables().glyf.is_some(), !f.cff, "{}", f.family);
            assert_eq!(matches!(face.permissions(), Some(ttf_parser::Permissions::Restricted)), f.fs_type == 2);
            for c in ['Q', '가', '사'] {
                let g = face.glyph_index(c).unwrap_or_else(|| panic!("{} {c}", f.family));
                assert_eq!(face.glyph_hor_advance(g), Some(600));
                let mut n = Count(0);
                let bb = face.outline_glyph(g, &mut n).unwrap_or_else(|| panic!("{} {c} 윤곽", f.family));
                assert_eq!((bb.x_min, bb.y_min, bb.x_max, bb.y_max), (60, 0, 540, 700));
                assert!(n.0 >= 3 * 5, "{} {c}: 윤곽 셋 × (이동 + 선 셋 + 닫기) — {}", f.family, n.0);
            }
            assert_eq!(face.glyph_hor_advance(face.glyph_index(' ').unwrap()), Some(300));
        }
    }

    #[test]
    fn text_in_fonts_that_cannot_be_embedded_stays_in_the_page_picture() {
        let mut fonts = fonts_with_test_fonts();
        for f in [&CFF_FONT, &NO_EMBED_FONT] {
            let r = fonts.resolve(f.family, false, false);
            assert_eq!(fonts.face(r.id).family, f.family);
            assert!(!can_embed(fonts.face(r.id)), "{}", f.family);
        }
        let mut ui = Ui::new(Document::new(), fonts);
        ui.set_viewport(900, 600, 1.0);
        ui.type_text("Normal abc ");
        ui.set_font(CFF_FONT.family);
        ui.type_text("QQQ ");
        ui.set_font(NO_EMBED_FONT.family);
        ui.type_text("XXX");

        let (_, _, bg, glyphs) = ui.render_page_text(0, 144.0).unwrap();
        let text: String = glyphs.iter().map(|g| g.text.as_str()).collect();
        assert!(!text.contains('Q') && !text.contains('X'), "{text}");
        let (_, _, full) = ui.render_page(0, 144.0).unwrap();
        let dark = |px: &[u32]| px.iter().filter(|&&p| p & 0xFF < 0x60).count();
        assert!(dark(&bg) > 6 * 20, "{}", dark(&bg));
        let pdf = crate::app::pdf_bytes(&mut ui, "글꼴");
        assert!(!find(&pdf, b"FireflyCFFTest") && !find(&pdf, b"FireflyNoEmbedTest"));
        if text.contains("Normal") {
            assert!(dark(&bg) < dark(&full));
            assert!(find(&pdf, b"/FontFile2"));
        }
    }

    #[test]
    #[ignore]
    fn make_font_fixtures() {
        let dir = PathBuf::from(std::env::var_os("FIREFLY_OUT").expect("FIREFLY_OUT 폴더"));
        std::fs::create_dir_all(&dir).unwrap();
        for f in [&CFF_FONT, &NO_EMBED_FONT] {
            std::fs::write(dir.join(f.file), make(f)).unwrap();
        }
        let mut ui = Ui::new(Document::new(), fonts_with_test_fonts());
        ui.set_viewport(900, 600, 1.0);
        ui.type_text("첫째 줄은 보통 글꼴이다. 이 글은 PDF에서 선택하고 찾을 수 있다. Normal 123");
        ui.split_paragraph();
        ui.set_font(CFF_FONT.family);
        ui.type_text("CFF TEST 123 가나다");
        ui.split_paragraph();
        ui.set_font(NO_EMBED_FONT.family);
        ui.type_text("NOEMBED TEST 456 라마바");
        ui.split_paragraph();
        ui.set_font("함초롬바탕");
        ui.type_text("넷째 줄은 다시 보통 글꼴이다. Normal 789");
        let bytes = firefly_hwpx::write(&ui.editor.doc).unwrap();
        std::fs::write(dir.join("fonts_test.hwpx"), bytes).unwrap();
    }
}
