use std::collections::HashMap;

use firefly_model::{
    Align, BinItem, BorderFill, Bullet, CharShape, ColumnDef, Document, Drawing, Fill, Geom, HeadGap, HeadingKind,
    HwpUnit, LatinBreak, LineSpacing, Margins, NonLatinBreak, NoteDef, NumFormat, NumStyle, Numbering, OBJECT_CHAR, Object, ObjectKind,
    PageDef, PageSide, ParaHead, ParaId, ParaShape, Paragraph, Picture, Placement, Script, Section, ShadowKind, Shape,
    StoryId, Style, StyleKind, TabDef, TabKind, Table, UnderlinePos, VAlign,
};

use crate::reader::{ATNO, COLD, CON, EN, EQED, EQEDIT, FN, FOOT, GSO, HEAD, HLK, MARGIN_SCALE, NWNO, OLE, PGNP, PIC, SECD, TBL};
use crate::record::{self, Buf, Cur, push};
use crate::{HwpRaw, HwpSource, InfoSource, ParaSource, SectionSource, TableRaw, cfb, codes, deflate};

const VERSION: u32 = 0x0501_0001;

pub fn write(doc: &Document) -> Vec<u8> {
    let src = doc.source.as_ref().and_then(|s| s.0.downcast_ref::<HwpSource>());
    let compressed = src.is_none_or(|s| s.header.compressed());
    let bins = Bins::new(doc, src.map(|s| &s.info));
    let info = match src {
        Some(s) => {
            let mut info = splice_doc_info(&s.info, doc, &bins);
            set_section_count(&mut info, doc.sections.len());
            info
        }
        None => generate_doc_info(doc, &bins),
    };
    let n = doc.sections.len();
    let sections: Vec<Vec<u8>> = doc
        .sections
        .iter()
        .enumerate()
        .map(|(i, sec)| {
            let ss = src.and_then(|s| s.sections.get(sec.origin?));
            SecWriter { doc, sec, ss, bins: &bins, last_section: i + 1 == n }.write()
        })
        .collect();
    let pack = |d: &[u8]| if compressed { deflate(d) } else { d.to_vec() };

    let mut streams: Vec<cfb::Stream> = Vec::new();
    let mut put = |path: String, data: Vec<u8>| streams.push(cfb::Stream { path, data });
    match src {
        Some(s) => {
            for st in &s.streams {
                match st.path.as_str() {
                    "DocInfo" => put(st.path.clone(), pack(&info)),
                    "PrvText" => put(st.path.clone(), preview_text(doc)),
                    p if p.starts_with("BodyText/") => {}
                    _ => put(st.path.clone(), st.data.clone()),
                }
            }
        }
        None => {
            put("FileHeader".into(), file_header(compressed));
            put("DocInfo".into(), pack(&info));
            put("PrvText".into(), preview_text(doc));
        }
    }
    for (i, data) in sections.iter().enumerate() {
        put(format!("BodyText/Section{i}"), pack(data));
    }
    for (b, id, ext) in &bins.new {
        let data = if compressed && !store_plain(ext) { deflate(&b.data) } else { b.data.to_vec() };
        put(format!("BinData/BIN{id:04X}.{ext}"), data);
    }
    cfb::write(&streams)
}

fn set_section_count(info: &mut [u8], n: usize) {
    if info.len() >= 6 {
        let head = u32::from_le_bytes(info[..4].try_into().unwrap());
        if (head & 0x3FF) as u16 == record::DOCUMENT_PROPERTIES {
            info[4..6].copy_from_slice(&(n as u16).to_le_bytes());
        }
    }
}

fn file_header(compressed: bool) -> Vec<u8> {
    let mut h = vec![0u8; 256];
    h[..17].copy_from_slice(b"HWP Document File");
    h[32..36].copy_from_slice(&VERSION.to_le_bytes());
    h[36..40].copy_from_slice(&u32::from(compressed).to_le_bytes());
    h
}

fn preview_text(doc: &Document) -> Vec<u8> {
    let text: String = doc.plain_text().chars().take(1000).collect();
    text.replace('\n', "\r\n").encode_utf16().flat_map(|u| u.to_le_bytes()).collect()
}

fn store_plain(ext: &str) -> bool {
    matches!(ext.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "gif")
}

fn ext_of(b: &BinItem) -> String {
    if b.media_type == "application/ole" {
        return "OLE".into();
    }
    b.path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).filter(|e| !e.is_empty() && e.len() <= 4).unwrap_or_else(
        || match b.media_type.as_str() {
            "image/png" => "png".into(),
            "image/jpg" | "image/jpeg" => "jpg".into(),
            "image/gif" => "gif".into(),
            _ => "bmp".into(),
        },
    )
}

struct Bins<'a> {
    index: HashMap<String, u16>,
    new: Vec<(&'a BinItem, u16, String)>,
}

impl<'a> Bins<'a> {
    fn new(doc: &'a Document, info: Option<&InfoSource>) -> Self {
        let mut index = HashMap::new();
        let mut count = 0u16;
        let mut max_id = 0u16;
        if let Some(info) = info {
            for (k, (name, id)) in info.bins.iter().enumerate() {
                if !name.is_empty() {
                    index.insert(name.clone(), k as u16 + 1);
                }
                max_id = max_id.max(*id);
            }
            count = info.bins.len() as u16;
        }
        let mut new = Vec::new();
        for b in &doc.bin_data {
            if index.contains_key(&b.id) {
                continue;
            }
            count += 1;
            max_id += 1;
            index.insert(b.id.clone(), count);
            new.push((b, max_id, ext_of(b)));
        }
        Bins { index, new }
    }

    fn get(&self, name: &str) -> u16 {
        self.index.get(name).copied().unwrap_or(0)
    }
}

fn bin_data_rec(id: u16, ext: &str) -> Vec<u8> {
    let mut b = Buf::default();
    let kind = if ext.eq_ignore_ascii_case("ole") { 2 } else { 1 };
    b.u16(kind | if store_plain(ext) { 2 << 4 } else { 0 }).u16(id).wstr(ext);
    b.0
}

fn face_name_rec(name: &str) -> Vec<u8> {
    let mut b = Buf::default();
    b.u8(1).wstr(name);
    b.0
}

fn border_fill_rec(bf: &BorderFill) -> Vec<u8> {
    let mut b = Buf::default();
    b.u16(0);
    for s in [bf.left, bf.right, bf.top, bf.bottom] {
        b.u8(codes::border_shape_code(s.shape)).u8(codes::line_width_code(s.width)).u32(codes::colorref(s.color));
    }
    b.u8(1).u8(0).u32(0);
    match bf.fill {
        Some(c) => {
            b.u32(1).u32(codes::colorref(c)).u32(0).i32(-1).u32(0).u8(0);
        }
        None => {
            b.u32(0).u32(0);
        }
    }
    b.0
}

fn char_shape_rec(cs: &CharShape) -> Vec<u8> {
    let mut b = Buf::default();
    for f in cs.fonts {
        b.u16(f);
    }
    for v in cs.ratio {
        b.u8(v);
    }
    for v in cs.spacing {
        b.u8(v as u8);
    }
    for v in cs.rel_size {
        b.u8(v);
    }
    for v in cs.offset {
        b.u8(v as u8);
    }
    b.i32(cs.height);
    let mut p = 0u32;
    p |= u32::from(cs.italic);
    p |= u32::from(cs.bold) << 1;
    if let Some(u) = cs.underline {
        let pos = match u.pos {
            UnderlinePos::Bottom => 1,
            UnderlinePos::Center => 2,
            UnderlinePos::Top => 3,
        };
        p |= pos << 2 | codes::line_shape_code(u.shape) << 4;
    }
    p |= (cs.outline as u32 & 7) << 8;
    p |= match cs.shadow.kind {
        ShadowKind::None => 0,
        ShadowKind::Drop => 1,
        ShadowKind::Continuous => 2,
    } << 11;
    p |= u32::from(cs.emboss) << 13 | u32::from(cs.engrave) << 14;
    p |= match cs.script {
        Script::Normal => 0,
        Script::Super => 1 << 15,
        Script::Sub => 1 << 16,
    };
    if let Some(s) = cs.strikeout {
        p |= 1 << 18 | codes::line_shape_code(s.shape) << 26;
    }
    p |= (cs.emphasis as u32 & 0xF) << 21;
    p |= u32::from(cs.use_font_space) << 25 | u32::from(cs.use_kerning) << 30;
    b.u32(p).u8(cs.shadow.x as u8).u8(cs.shadow.y as u8);
    b.u32(codes::colorref(cs.text_color));
    b.u32(codes::colorref(cs.underline.map_or(cs.text_color, |u| u.color)));
    b.u32(codes::colorref_opt(cs.shade_color));
    b.u32(codes::colorref(cs.shadow.color));
    b.u16(cs.border_fill);
    b.u32(codes::colorref(cs.strikeout.map_or(cs.text_color, |s| s.color)));
    b.0
}

fn para_head_rec(b: &mut Buf, h: &ParaHead) {
    let (unit, offset) = match h.gap {
        HeadGap::Percent(v) => (0, v),
        HeadGap::Unit(v) => (1, v),
    };
    let align = match h.align {
        Align::Center => 1,
        Align::Right => 2,
        _ => 0,
    };
    let attr = align | u32::from(h.inst_width) << 2 | u32::from(h.auto_indent) << 3 | unit << 4 | codes::num_format_code(h.format) << 5;
    b.u32(attr).i16(h.width_adjust as i16).u16(offset as u16).u32(h.char_shape.map_or(0xFFFF_FFFF, u32::from));
}

fn numbering_rec(n: &Numbering) -> Vec<u8> {
    let empty = ParaHead::new(NumFormat::Digit, "");
    let level = |k: usize| n.levels.get(k).unwrap_or(&empty);
    let mut b = Buf::default();
    for k in 0..7 {
        para_head_rec(&mut b, level(k));
        b.wstr(&level(k).text);
    }
    b.u16(n.start as u16);
    for k in 0..7 {
        b.u32(level(k).start);
    }
    for k in 7..10 {
        para_head_rec(&mut b, level(k));
        b.wstr(&level(k).text);
    }
    for k in 7..10 {
        b.u32(level(k).start);
    }
    b.0
}

fn bullet_rec(bl: &Bullet) -> Vec<u8> {
    let mut b = Buf::default();
    para_head_rec(&mut b, &bl.head);
    b.wchar(bl.head.text.chars().next()).i32(0).u32(0).wchar(bl.checked.or(Some('☑')));
    b.0
}

fn para_shape_rec(ps: &ParaShape) -> Vec<u8> {
    let (kind, value) = codes::line_spacing_code(ps.line_spacing);
    let stored = if kind == 0 { value } else { value * MARGIN_SCALE };
    let mut p1 = kind.min(2);
    p1 |= codes::align_code(ps.align) << 2;
    p1 |= match ps.latin_break {
        LatinBreak::KeepWord => 0,
        LatinBreak::Hyphenation => 1,
        LatinBreak::BreakWord => 2,
    } << 5;
    p1 |= u32::from(ps.non_latin_break == NonLatinBreak::Char) << 7;
    p1 |= u32::from(ps.snap_to_grid) << 8;
    p1 |= (ps.condense as u32 & 0x7F) << 9;
    p1 |= u32::from(ps.widow_orphan) << 16 | u32::from(ps.keep_with_next) << 17;
    p1 |= u32::from(ps.keep_lines) << 18 | u32::from(ps.page_break_before) << 19;
    p1 |= match ps.valign {
        VAlign::Baseline => 0,
        VAlign::Top => 1,
        VAlign::Center => 2,
        VAlign::Bottom => 3,
    } << 20;
    p1 |= u32::from(ps.font_line_height) << 22;
    p1 |= match ps.heading.kind {
        HeadingKind::None => 0,
        HeadingKind::Outline => 1,
        HeadingKind::Number => 2,
        HeadingKind::Bullet => 3,
    } << 23;
    p1 |= (ps.heading.level as u32).min(6) << 25;
    p1 |= u32::from(ps.border_connect) << 28 | u32::from(ps.border_ignore_margin) << 29;
    let mut b = Buf::default();
    b.u32(p1);
    for v in [ps.margin_left, ps.margin_right, ps.indent, ps.space_before, ps.space_after] {
        b.i32(v * MARGIN_SCALE);
    }
    b.i32(stored).u16(ps.tab_def).u16(ps.heading.id).u16(ps.border_fill);
    for v in ps.border_offset {
        b.i16(v as i16);
    }
    let p2 = ps.line_wrap as u32 & 3 | u32::from(ps.auto_space_eng) << 4 | u32::from(ps.auto_space_num) << 5;
    b.u32(p2).u32(kind).u32(stored as u32).u32(ps.heading.level as u32);
    b.0
}

fn style_rec(s: &Style) -> Vec<u8> {
    let mut b = Buf::default();
    b.wstr(&s.name).wstr(&s.eng_name);
    b.u8(if s.kind == StyleKind::Char { 1 } else { 0 }).u8(s.next_style as u8).i16(0x0412);
    b.u16(s.para_shape).u16(s.char_shape).u16(0);
    b.0
}

fn splice_doc_info(s: &InfoSource, doc: &Document, bins: &Bins) -> Vec<u8> {
    let new_fonts: Vec<Vec<Vec<u8>>> = (0..7)
        .map(|l| doc.fonts[l].iter().skip(s.fonts[l]).map(|f| face_name_rec(&f.name)).collect())
        .collect();
    let new_bf: Vec<Vec<u8>> = doc.border_fills.iter().skip(s.border_fills).map(border_fill_rec).collect();
    let new_cs: Vec<Vec<u8>> = doc.char_shapes.iter().skip(s.char_shapes).map(char_shape_rec).collect();
    let new_ps: Vec<Vec<u8>> = doc.para_shapes.iter().skip(s.para_shapes).map(para_shape_rec).collect();
    let new_bins: Vec<Vec<u8>> = bins.new.iter().map(|(_, id, ext)| bin_data_rec(*id, ext)).collect();
    let new_tabs: Vec<Vec<u8>> = (s.tab_defs..doc.tab_defs.len()).map(|k| tab_def_rec(k, doc.tab_defs.get(k))).collect();
    let new_nums: Vec<Vec<u8>> = doc.numberings.iter().skip(s.numberings).map(numbering_rec).collect();
    if new_fonts.iter().all(Vec::is_empty)
        && new_bf.is_empty()
        && new_cs.is_empty()
        && new_ps.is_empty()
        && new_bins.is_empty()
        && new_tabs.is_empty()
        && new_nums.is_empty()
    {
        return s.data.clone();
    }

    let recs = &s.recs;
    let mapping = recs.iter().position(|r| r.tag == record::ID_MAPPINGS);
    let counts: Vec<i64> = mapping
        .map(|i| s.data[recs[i].body.clone()].chunks_exact(4).map(|c| i32::from_le_bytes(c.try_into().unwrap()) as i64).collect())
        .unwrap_or_default();
    let last = |tag: u16| recs.iter().rposition(|r| r.tag == tag);
    let mut font_last = [None; 7];
    let mut ordinal = 0i64;
    for (i, r) in recs.iter().enumerate() {
        if r.tag == record::FACE_NAME {
            let mut sum = 0;
            for l in 0..7 {
                sum += counts.get(1 + l).copied().unwrap_or(0).max(0);
                if ordinal < sum {
                    font_last[l] = Some(i);
                    break;
                }
            }
            ordinal += 1;
        }
    }
    let mut at = mapping;
    let mut spot = |found: Option<usize>| {
        if found.is_some() {
            at = found;
        }
        at
    };
    let bin_at = spot(last(record::BIN_DATA));
    let font_at: Vec<Option<usize>> = (0..7).map(|l| spot(font_last[l])).collect();
    let bf_at = spot(last(record::BORDER_FILL));
    let cs_at = spot(last(record::CHAR_SHAPE));
    let tab_at = spot(last(record::TAB_DEF));
    let num_at = spot(last(record::NUMBERING));
    let _ = spot(last(record::BULLET));
    let ps_at = spot(last(record::PARA_SHAPE));

    let mut inserts: Vec<(usize, &[u8], u16)> = Vec::new();
    let groups = [(bin_at, &new_bins, record::BIN_DATA)]
        .into_iter()
        .chain((0..7).map(|l| (font_at[l], &new_fonts[l], record::FACE_NAME)))
        .chain([
            (bf_at, &new_bf, record::BORDER_FILL),
            (cs_at, &new_cs, record::CHAR_SHAPE),
            (tab_at, &new_tabs, record::TAB_DEF),
            (num_at, &new_nums, record::NUMBERING),
            (ps_at, &new_ps, record::PARA_SHAPE),
        ]);
    for (at, items, tag) in groups {
        if let Some(i) = at {
            inserts.extend(items.iter().map(|it| (i, it.as_slice(), tag)));
        }
    }
    inserts.sort_by_key(|x| x.0);

    let mut out = Vec::with_capacity(s.data.len() + 4096);
    let mut k = 0;
    for (i, r) in recs.iter().enumerate() {
        if Some(i) == mapping {
            let mut c = counts.clone();
            c.resize(c.len().max(14), 0);
            c[0] += new_bins.len() as i64;
            for l in 0..7 {
                c[1 + l] += new_fonts[l].len() as i64;
            }
            c[8] += new_bf.len() as i64;
            c[9] += new_cs.len() as i64;
            c[10] += new_tabs.len() as i64;
            c[11] += new_nums.len() as i64;
            c[13] += new_ps.len() as i64;
            let body: Vec<u8> = c.iter().flat_map(|v| (*v as i32).to_le_bytes()).collect();
            push(&mut out, r.tag, r.level, &body);
        } else {
            out.extend_from_slice(&s.data[r.all.clone()]);
        }
        while k < inserts.len() && inserts[k].0 == i {
            let level = if Some(i) == mapping { r.level + 1 } else { r.level };
            push(&mut out, inserts[k].2, level, inserts[k].1);
            k += 1;
        }
    }
    out
}

fn tab_def_rec(k: usize, def: Option<&TabDef>) -> Vec<u8> {
    let mut b = Buf::default();
    let stops = def.map_or(&[][..], |d| &d.stops[..]);
    let auto_right = def.is_some_and(|d| d.auto_right);
    b.u32(if k == 1 { 1 } else { 0 } | if auto_right { 2 } else { 0 }).i32(stops.len() as i32);
    for s in stops {
        let kind = match s.kind {
            TabKind::Left => 0,
            TabKind::Right => 1,
            TabKind::Center => 2,
            TabKind::Decimal => 3,
        };
        b.u32((s.pos.max(0) * 2) as u32).u8(kind).u8(codes::border_shape_code(s.leader)).u8(0).u8(0);
    }
    b.0
}

fn generate_doc_info(doc: &Document, bins: &Bins) -> Vec<u8> {
    let mut out = Vec::new();
    let mut props = Buf::default();
    props.u16(doc.sections.len() as u16);
    for _ in 0..6 {
        props.u16(1);
    }
    props.u32(0).u32(0).u32(0);
    push(&mut out, record::DOCUMENT_PROPERTIES, 0, &props.0);
    let tab_defs = doc.para_shapes.iter().map(|p| p.tab_def as usize + 1).max().unwrap_or(1).max(3).max(doc.tab_defs.len());
    let max_id = |f: &dyn Fn(HeadingKind) -> bool| {
        doc.para_shapes.iter().filter(|p| f(p.heading.kind)).map(|p| p.heading.id as usize).max().unwrap_or(0)
    };
    let numberings = max_id(&|k| matches!(k, HeadingKind::Outline | HeadingKind::Number)).max(doc.numberings.len()).max(1);
    let bullets = max_id(&|k| k == HeadingKind::Bullet).max(doc.bullets.len());
    let mut counts = [0i32; 18];
    counts[0] = bins.new.len() as i32;
    for l in 0..7 {
        counts[1 + l] = doc.fonts[l].len().max(1) as i32;
    }
    counts[8] = doc.border_fills.len() as i32;
    counts[9] = doc.char_shapes.len() as i32;
    counts[10] = tab_defs as i32;
    counts[11] = numberings as i32;
    counts[12] = bullets as i32;
    counts[13] = doc.para_shapes.len() as i32;
    counts[14] = doc.styles.len() as i32;
    let body: Vec<u8> = counts.iter().flat_map(|v| v.to_le_bytes()).collect();
    push(&mut out, record::ID_MAPPINGS, 0, &body);
    for (_, id, ext) in &bins.new {
        push(&mut out, record::BIN_DATA, 1, &bin_data_rec(*id, ext));
    }
    for l in 0..7 {
        if doc.fonts[l].is_empty() {
            push(&mut out, record::FACE_NAME, 1, &face_name_rec("함초롬바탕"));
        }
        for f in &doc.fonts[l] {
            push(&mut out, record::FACE_NAME, 1, &face_name_rec(&f.name));
        }
    }
    for bf in &doc.border_fills {
        push(&mut out, record::BORDER_FILL, 1, &border_fill_rec(bf));
    }
    for cs in &doc.char_shapes {
        push(&mut out, record::CHAR_SHAPE, 1, &char_shape_rec(cs));
    }
    for k in 0..tab_defs {
        push(&mut out, record::TAB_DEF, 1, &tab_def_rec(k, doc.tab_defs.get(k)));
    }
    for k in 0..numberings {
        let def = doc.numberings.get(k).cloned().unwrap_or_else(Numbering::outline);
        push(&mut out, record::NUMBERING, 1, &numbering_rec(&def));
    }
    for k in 0..bullets {
        let def = doc.bullets.get(k).cloned().unwrap_or_else(|| Bullet { head: ParaHead::new(NumFormat::Symbol, "●"), checked: None });
        push(&mut out, record::BULLET, 1, &bullet_rec(&def));
    }
    for ps in &doc.para_shapes {
        push(&mut out, record::PARA_SHAPE, 1, &para_shape_rec(ps));
    }
    for s in &doc.styles {
        push(&mut out, record::STYLE, 1, &style_rec(s));
    }
    out
}

fn push_relevel(out: &mut Vec<u8>, recs: &[u8], level: u16) {
    if level == 0 {
        out.extend_from_slice(recs);
        return;
    }
    if let Ok(rs) = record::parse(recs) {
        record::push_shifted(out, recs, &rs, level as i32);
    }
}

fn first_body(recs: &[u8]) -> &[u8] {
    record::parse(recs).ok().and_then(|rs| rs.first().map(|r| &recs[r.body.clone()])).unwrap_or(&[])
}

fn name_param_set(name: &str) -> Vec<u8> {
    let units: Vec<u16> = name.encode_utf16().take(u16::MAX as usize).collect();
    let mut b = Buf::default();
    b.u16(0x021B).u16(1).u32(0x4000_0000).u16(1).u16(units.len() as u16);
    for &u in &units {
        b.u16(u);
    }
    b.0
}

fn ext_text(code: u16, id: u32) -> Vec<u16> {
    vec![code, id as u16, (id >> 16) as u16, 0, 0, 0, 0, code]
}

fn caption_list(c: &firefly_model::Caption, base: Option<&[u8]>) -> Vec<u8> {
    let mut l = base.filter(|b| b.len() >= 22).map_or_else(|| vec![0u8; 30], <[u8]>::to_vec);
    let side = match c.side {
        firefly_model::CaptionSide::Left => 0,
        firefly_model::CaptionSide::Right => 1,
        firefly_model::CaptionSide::Top => 2,
        firefly_model::CaptionSide::Bottom => 3,
    };
    let old = Cur::new(&l[8..12]).u32();
    set_u32(&mut l, 8, (old & !7) | side | u32::from(c.full) << 2);
    set_u32(&mut l, 12, c.width.max(0) as u32);
    set_u16(&mut l, 16, c.gap.clamp(0, u16::MAX as i32) as u16);
    set_u32(&mut l, 18, c.last_width.max(0) as u32);
    l
}

fn set_u16(b: &mut [u8], at: usize, v: u16) {
    if let Some(s) = b.get_mut(at..at + 2) {
        s.copy_from_slice(&v.to_le_bytes());
    }
}

fn set_u32(b: &mut [u8], at: usize, v: u32) {
    if let Some(s) = b.get_mut(at..at + 4) {
        s.copy_from_slice(&v.to_le_bytes());
    }
}

fn set_f64(b: &mut [u8], at: usize, v: f64) {
    if let Some(s) = b.get_mut(at..at + 8) {
        s.copy_from_slice(&v.to_le_bytes());
    }
}

fn common_props(pl: &Placement, numbering: u32) -> u32 {
    let mut p = u32::from(pl.inline);
    p |= codes::vert_rel_code(pl.vert_rel) << 3;
    p |= codes::side_code(pl.vert_align) << 5;
    p |= codes::horz_rel_code(pl.horz_rel) << 8;
    p |= codes::side_code(pl.horz_align) << 10;
    p |= u32::from(pl.flow_with_text) << 13 | u32::from(pl.allow_overlap) << 14;
    p |= 4 << 15 | 2 << 18;
    p |= codes::wrap_code(pl.wrap) << 21;
    p |= codes::flow_code(pl.flow) << 24;
    p | numbering << 26
}

fn patch_common_props(orig: u32, pl: &Placement) -> u32 {
    let keep = !(1 | 3 << 3 | 7 << 5 | 3 << 8 | 7 << 10 | 7 << 21 | 3 << 24);
    let new = common_props(pl, 0) & !(1 << 13 | 1 << 14 | 4 << 15 | 2 << 18);
    orig & keep | new
}

fn common_rec(id: u32, props: u32, pl: &Placement, size: (HwpUnit, HwpUnit), m: &Margins, inst: u32) -> Vec<u8> {
    let mut b = Buf::default();
    b.u32(id).u32(props).i32(pl.vert_offset).i32(pl.horz_offset).u32(size.0 as u32).u32(size.1 as u32).i32(pl.z_order);
    b.i16(m.left as i16).i16(m.right as i16).i16(m.top as i16).i16(m.bottom as i16);
    b.u32(inst).i32(0).u16(0);
    b.0
}

pub(crate) fn ole_recs(x: &firefly_model::Ole, bin: u16, inst: u32) -> Vec<u8> {
    let mut out = Vec::new();
    push(&mut out, record::CTRL_HEADER, 0, &common_rec(GSO, common_props(&x.place, 1), &x.place, (x.width, x.height), &x.out_margin, inst));
    let h = &x.head;
    let mut b = Buf::default();
    b.u32(OLE).u32(OLE).i32(h.offset.0).i32(h.offset.1).u16(0).u16(1);
    b.u32(h.org.0 as u32).u32(h.org.1 as u32).u32(h.cur.0 as u32).u32(h.cur.1 as u32);
    b.u32(u32::from(h.flip_h) | u32::from(h.flip_v) << 1).u16(h.angle.rem_euclid(360) as u16).i32(h.center.0).i32(h.center.1);
    let id = firefly_model::ShapeHead::new(1, 1).matrices;
    let ms = if h.matrices.len() % 2 == 1 { &h.matrices } else { &id };
    b.u16((ms.len() / 2) as u16);
    for v in ms.iter().flatten() {
        b.bytes(&v.to_le_bytes());
    }
    push(&mut out, record::SHAPE_COMPONENT, 1, &b.0);
    let mut c = Buf::default();
    c.u32(x.hwp_props()).i32(x.extent.0).i32(x.extent.1).u16(bin);
    let line = u32::from(codes::border_shape_code(x.border.shape)) | x.border.rest & !0x3F;
    c.u32(codes::colorref(x.border.color)).i32(x.border.width).u32(line).u32(x.inst);
    push(&mut out, record::SHAPE_OLE, 2, &c.0);
    out
}

pub(crate) fn equation_recs(e: &firefly_model::Equation, inst: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let props = common_props(&e.place, 3) | 1 << 13;
    let mut head = common_rec(EQED, props, &e.place, (e.width, e.height), &e.out_margin, inst);
    head.truncate(head.len() - 2);
    let desc: Vec<u16> = "수식입니다.".encode_utf16().collect();
    let mut b = Buf(head);
    b.u16(desc.len() as u16);
    for u in &desc {
        b.u16(*u);
    }
    push(&mut out, record::CTRL_HEADER, 0, &b.0);
    let wstr = |b: &mut Buf, s: &str| {
        let units: Vec<u16> = s.encode_utf16().collect();
        b.u16(units.len() as u16);
        for u in units {
            b.u16(u);
        }
    };
    let mut q = Buf::default();
    q.u32(u32::from(e.line_mode));
    wstr(&mut q, &e.script);
    q.u32(e.font_size as u32).u32(codes::colorref(e.color)).i16(e.baseline as i16).u16(0);
    wstr(&mut q, &e.version);
    wstr(&mut q, &e.font);
    push(&mut out, EQEDIT, 1, &q.0);
    out
}

fn patch_common(body: &mut [u8], pl: &Placement, size: (HwpUnit, HwpUnit), m: &Margins) {
    let props = Cur::new(body.get(4..8).unwrap_or(&[])).u32();
    set_u32(body, 4, patch_common_props(props, pl));
    set_u32(body, 8, pl.vert_offset as u32);
    set_u32(body, 12, pl.horz_offset as u32);
    set_u32(body, 16, size.0 as u32);
    set_u32(body, 20, size.1 as u32);
    for (k, v) in [m.left, m.right, m.top, m.bottom].into_iter().enumerate() {
        set_u16(body, 28 + k * 2, v as i16 as u16);
    }
}

struct SecWriter<'a> {
    doc: &'a Document,
    sec: &'a Section,
    ss: Option<&'a SectionSource>,
    bins: &'a Bins<'a>,
    last_section: bool,
}

impl<'a> SecWriter<'a> {
    fn meta(&self, para: &Paragraph) -> Option<&'a ParaSource> {
        self.ss?.paras.get(&para.id())
    }

    fn para_unchanged(&self, para: &Paragraph) -> bool {
        self.meta(para).is_some_and(|m| {
            m.rev == para.rev()
                && m.para_shape == para.para_shape
                && m.style == para.style
                && m.page_break == para.page_break
                && m.column_break == para.column_break
                && para.objects().iter().all(|o| self.object_unchanged(o))
        })
    }

    fn object_unchanged(&self, o: &Object) -> bool {
        let Some(x) = o.raw.downcast_ref::<HwpRaw>() else { return false };
        if x.kind != o.kind {
            return false;
        }
        let caption_same = match (o.caption.as_deref(), &x.caption) {
            (None, None) => true,
            (Some(c), Some((oc, _, ids))) => c == oc && self.story_unchanged(c.story, ids),
            _ => false,
        };
        if !caption_same {
            return false;
        }
        if let Some(t) = &o.table {
            return x.table.as_ref().is_some_and(|tr| {
                **t == tr.table && t.cells.iter().zip(&tr.cells).all(|(c, (_, ids))| self.story_unchanged(c.story, ids))
            });
        }
        if let Some(pic) = &o.picture {
            return x.picture.as_ref() == Some(&**pic);
        }
        if let Some(e) = &o.equation {
            return x.equation.as_ref() == Some(&**e);
        }
        if let Some(ole) = &o.ole {
            return x.ole.as_ref() == Some(&**ole);
        }
        if let Some(d) = &o.drawing {
            return x
                .drawing
                .as_ref()
                .is_some_and(|(od, texts)| **d == *od && texts.iter().all(|(id, ids)| self.story_unchanged(*id, ids)));
        }
        let Some(id) = o.kind.story() else { return true };
        self.story_unchanged(id, x.story.as_ref().map_or(&[], |s| &s.1))
    }

    fn story_unchanged(&self, id: StoryId, ids: &[ParaId]) -> bool {
        let paras = &self.doc.story(id).paras;
        if ids.is_empty() {
            return paras.len() == 1 && paras[0].is_empty();
        }
        paras.len() == ids.len() && paras.iter().zip(ids).all(|(p, id)| p.id() == *id && self.para_unchanged(p))
    }

    fn head(&self) -> (Vec<(Vec<u16>, Vec<u8>)>, bool) {
        let sec = self.sec;
        match self.ss {
            Some(s) if !s.head.is_empty() => {
                let changed = s.page != sec.page || s.notes != sec.notes || s.start_page != sec.start_page;
                if !changed {
                    return (s.head.clone(), false);
                }
                let cols = s.page.columns != sec.page.columns;
                let head = s
                    .head
                    .iter()
                    .map(|(t, recs)| {
                        if cols && *t == ext_text(2, COLD) {
                            return (t.clone(), cold_records(&sec.page.columns));
                        }
                        (t.clone(), patch_sec_def(recs, sec))
                    })
                    .collect();
                (head, s.page != sec.page)
            }
            _ => (generated_head(sec, self.doc.outline), false),
        }
    }

    fn write(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.ss.map_or(4096, |s| s.data.len() + 1024));
        let (head, page_changed) = self.head();
        let mut clean = !page_changed;
        self.write_paras(&mut out, &self.sec.paras, 0, Some(&head), &mut clean, self.last_section, None);
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn write_paras(
        &self,
        out: &mut Vec<u8>,
        paras: &[Paragraph],
        level: u16,
        head: Option<&[(Vec<u16>, Vec<u8>)]>,
        clean: &mut bool,
        last_list: bool,
        seg: Option<i32>,
    ) {
        let body = head.is_some();
        let head = head.unwrap_or(&[]);
        let mut vpos = 0;
        for (i, para) in paras.iter().enumerate() {
            let last = last_list && i + 1 == paras.len();
            let lead: &[(Vec<u16>, Vec<u8>)] = if i == 0 { head } else { &[] };
            let raw = self.meta(para).filter(|m| {
                let head_ok = if body && i == 0 { m.has_head && head == self.ss.map_or(&[][..], |s| &s.head[..]) } else { !m.has_head };
                head_ok && self.para_unchanged(para)
            });
            match (raw, self.ss) {
                (Some(m), Some(s)) => self.copy_para(out, s, m, level, last, *clean || seg.is_some()),
                _ => {
                    *clean = false;
                    let seg = seg.map(|w| (w, &mut vpos));
                    self.write_para(out, para, level, lead, last, body && i == 0, seg);
                }
            }
        }
    }

    fn copy_para(&self, out: &mut Vec<u8>, s: &SectionSource, m: &ParaSource, level: u16, last: bool, clean: bool) {
        let src = &s.data[m.raw.clone()];
        let Ok(recs) = record::parse(src) else { return };
        let delta = level as i32 - m.level as i32;
        let drop_seg = !clean && m.line_seg.is_some();
        let mut header = src[recs[0].body.clone()].to_vec();
        let n = Cur::new(&header).u32() & 0x7FFF_FFFF;
        set_u32(&mut header, 0, n | if last { 0x8000_0000 } else { 0 });
        if drop_seg {
            set_u16(&mut header, 16, 0);
        }
        push(out, record::PARA_HEADER, level, &header);
        let rest: Vec<_> = recs[1..]
            .iter()
            .filter(|r| !(drop_seg && r.tag == record::PARA_LINE_SEG && r.level == m.level + 1))
            .cloned()
            .collect();
        if delta == 0 && !drop_seg {
            if let (Some(f), Some(l)) = (rest.first(), rest.last()) {
                out.extend_from_slice(&src[f.all.start..l.all.end]);
            }
        } else {
            record::push_shifted(out, src, &rest, delta);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn write_para(
        &self,
        out: &mut Vec<u8>,
        para: &Paragraph,
        level: u16,
        head: &[(Vec<u16>, Vec<u8>)],
        last: bool,
        first: bool,
        seg: Option<(i32, &mut i32)>,
    ) {
        let meta = self.meta(para);
        let mut line_starts: Vec<u32> = vec![0];
        let mut units: Vec<u16> = Vec::with_capacity(para.len() + 16);
        let mut mask = 0u32;
        let mut ctrls: Vec<u8> = Vec::new();
        for (t, recs) in head {
            if let Some(&c) = t.first() {
                mask |= 1 << c;
            }
            units.extend(t);
            push_relevel(&mut ctrls, recs, level + 1);
        }
        let mut shapes: Vec<(u32, u32)> = Vec::new();
        let text = para.text();
        let mut obj = 0;
        for (start, end, shape) in para.segments_iter() {
            let at = if shapes.is_empty() { 0 } else { units.len() as u32 };
            if shapes.last().map(|s| s.1) != Some(shape as u32) {
                shapes.push((at, shape as u32));
            }
            for c in text[start..end].chars() {
                match c {
                    OBJECT_CHAR => {
                        let o = &para.objects()[obj];
                        obj += 1;
                        if !o.raw.is::<HwpRaw>() && !para.field_paired(obj - 1) {
                            continue;
                        }
                        if let (ObjectKind::Field { end: true, id }, false) = (o.kind, o.raw.is::<HwpRaw>()) {
                            let start = para.objects().iter().find_map(|s| match s.kind {
                                ObjectKind::Field { end: false, id: i } if i == id => s.field.as_deref(),
                                _ => None,
                            });
                            let code = start.map_or(HLK & 0x00FF_FFFF, |f| u32::from_be_bytes(f.ctrl) & 0x00FF_FFFF | u32::from(f.extra) << 24);
                            let mut t = ext_text(4, code);
                            t[3] = start.map_or(0, |f| (f.props & 1) as u16);
                            mask |= 1 << 4;
                            units.extend(t);
                            continue;
                        }
                        if let Some(t) = self.write_object(&mut ctrls, o, level + 1) {
                            if let Some(&c) = t.first() {
                                mask |= 1 << c;
                            }
                            units.extend(t);
                        }
                    }
                    '\n' => {
                        mask |= 1 << 10;
                        units.push(10);
                        line_starts.push(units.len() as u32);
                    }
                    '\t' => {
                        mask |= 1 << 9;
                        units.extend([9, 4000, 0, 0x0100, 0, 0, 0, 9]);
                    }
                    '\u{AD}' => units.push(24),
                    '\u{A0}' => units.push(30),
                    '\u{2007}' => units.push(31),
                    c if (c as u32) < 32 => {}
                    c => {
                        let mut buf = [0u16; 2];
                        units.extend_from_slice(c.encode_utf16(&mut buf));
                    }
                }
            }
        }
        if shapes.is_empty() {
            shapes.push((0, para.shape_at(0) as u32));
        }
        units.push(13);

        let orig = meta.and_then(|m| self.ss.map(|s| &s.data[m.header.clone()]));
        let orig_break = orig.and_then(|h| h.get(11)).copied().unwrap_or(if first { 3 } else { 0 });
        let brk = orig_break & 3 | u8::from(para.page_break) << 2 | u8::from(para.column_break) << 3;
        let inst = orig.map_or(0, |h| Cur::new(h.get(18..22).unwrap_or(&[])).u32());
        let segs = seg.map(|(w, vpos)| self.line_segs(para, &shapes, &line_starts, w, vpos)).unwrap_or_default();
        let mut h = Buf::default();
        h.u32(units.len() as u32 | if last { 0x8000_0000 } else { 0 }).u32(mask);
        h.u16(para.para_shape).u8(para.style as u8).u8(brk);
        h.u16(shapes.len() as u16).u16(0).u16((segs.len() / 36) as u16).u32(inst).u16(0);
        push(out, record::PARA_HEADER, level, &h.0);
        if units.len() > 1 {
            let b: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
            push(out, record::PARA_TEXT, level + 1, &b);
        }
        let b: Vec<u8> = shapes.iter().flat_map(|(p, s)| [p.to_le_bytes(), s.to_le_bytes()]).flatten().collect();
        push(out, record::PARA_CHAR_SHAPE, level + 1, &b);
        if !segs.is_empty() {
            push(out, record::PARA_LINE_SEG, level + 1, &segs);
        }
        out.extend_from_slice(&ctrls);
    }

    fn line_segs(&self, para: &Paragraph, shapes: &[(u32, u32)], starts: &[u32], width: i32, vpos: &mut i32) -> Vec<u8> {
        let h = shapes
            .iter()
            .filter_map(|&(_, s)| self.doc.char_shapes.get(s as usize).map(|c| c.height))
            .max()
            .unwrap_or(1000)
            .max(1);
        let gap = match self.doc.para_shapes.get(para.para_shape as usize).map(|p| p.line_spacing) {
            Some(LineSpacing::Percent(p)) => h * (p - 100) / 100,
            Some(LineSpacing::Fixed(v)) => v as i32 - h,
            Some(LineSpacing::BetweenLines(v)) => v as i32,
            Some(LineSpacing::AtLeast(v)) => v as i32 - h,
            None => h * 6 / 10,
        }
        .max(0);
        let mut b = Buf::default();
        for &s in starts {
            b.u32(s).i32(*vpos).i32(h).i32(h).i32(h * 85 / 100).i32(gap).i32(0).i32(width.max(0)).u32(0x0006_0000);
            *vpos += h + gap;
        }
        b.0
    }

    fn write_story(&self, out: &mut Vec<u8>, id: StoryId, level: u16) {
        let mut clean = true;
        self.write_paras(out, &self.doc.story(id).paras, level, None, &mut clean, true, None);
    }

    fn write_box_story(&self, out: &mut Vec<u8>, id: StoryId, level: u16, width: i32) {
        let mut clean = true;
        self.write_paras(out, &self.doc.story(id).paras, level, None, &mut clean, true, Some(width));
    }

    fn write_object(&self, out: &mut Vec<u8>, o: &Object, level: u16) -> Option<Vec<u16>> {
        let raw = o.raw.downcast_ref::<HwpRaw>();
        if let Some(x) = raw {
            if self.object_unchanged(o) {
                push_relevel(out, &x.recs, level);
                return Some(x.text.clone());
            }
        }
        if o.caption.is_some() || raw.is_some_and(|x| x.caption.is_some()) {
            let mut tmp = Vec::new();
            let text = self.write_object_body(&mut tmp, o, level)?;
            out.extend_from_slice(&self.fix_caption(&tmp, o, raw, level));
            return Some(text);
        }
        self.write_object_body(out, o, level)
    }

    fn fix_caption(&self, recs: &[u8], o: &Object, raw: Option<&HwpRaw>, level: u16) -> Vec<u8> {
        let Ok(rs) = record::parse(recs) else { return recs.to_vec() };
        let Some(head) = rs.first().filter(|r| r.tag == record::CTRL_HEADER && r.level == level) else { return recs.to_vec() };
        let mut end = 1;
        if rs.get(1).is_some_and(|r| r.tag == record::LIST_HEADER && r.level == level + 1) {
            end = 2;
            while end < rs.len() && (rs[end].level > level + 1 || (rs[end].tag == record::PARA_HEADER && rs[end].level == level + 1)) {
                end += 1;
            }
        }
        let mut out = Vec::with_capacity(recs.len() + 256);
        let mut hb = recs[head.body.clone()].to_vec();
        let attr = Cur::new(hb.get(4..8).unwrap_or(&[])).u32();
        let attr = if o.caption.is_some() { attr | 1 << 29 } else { attr & !(1 << 29) };
        set_u32(&mut hb, 4, attr);
        push(&mut out, record::CTRL_HEADER, level, &hb);
        if let Some(c) = o.caption.as_deref() {
            let base = raw.and_then(|x| x.caption.as_ref()).map(|(_, l, _)| &l[..]);
            let mut list = caption_list(c, base);
            set_u16(&mut list, 0, self.doc.story(c.story).paras.len() as u16);
            push(&mut out, record::LIST_HEADER, level + 1, &list);
            self.write_story(&mut out, c.story, level + 1);
        }
        let rest = rs.get(end).map_or(recs.len(), |r| r.all.start);
        out.extend_from_slice(&recs[rest..]);
        out
    }

    fn write_object_body(&self, out: &mut Vec<u8>, o: &Object, level: u16) -> Option<Vec<u16>> {
        let raw = o.raw.downcast_ref::<HwpRaw>();
        if let Some(t) = &o.table {
            return Some(self.write_table(out, t, raw, level));
        }
        if let Some(pic) = &o.picture {
            return Some(self.write_picture(out, pic, raw.filter(|x| x.picture.is_some()), level));
        }
        if let Some(e) = &o.equation {
            if let Some(x) = raw.filter(|x| x.kind == o.kind && x.equation.as_ref() == Some(&**e)) {
                push_relevel(out, &x.recs, level);
                return Some(x.text.clone());
            }
            let inst = raw.map(|x| first_body(&x.recs)).filter(|b| b.len() >= 40).map_or(0x4745_5100 ^ (out.len() as u32).wrapping_mul(2_654_435_761), |b| {
                Cur::new(b.get(36..40).unwrap_or(&[])).u32()
            });
            push_relevel(out, &equation_recs(e, inst), level);
            return Some(ext_text(11, EQED));
        }
        if let Some(ole) = &o.ole {
            if let Some(x) = raw.filter(|x| x.kind == o.kind && x.ole.as_ref() == Some(&**ole)) {
                push_relevel(out, &x.recs, level);
                return Some(x.text.clone());
            }
            let inst = raw.map(|x| first_body(&x.recs)).filter(|b| b.len() >= 40).map_or(0x474F_4C00 ^ (out.len() as u32).wrapping_mul(2_654_435_761), |b| {
                Cur::new(b.get(36..40).unwrap_or(&[])).u32()
            });
            push_relevel(out, &ole_recs(ole, self.bins.get(&ole.bin), inst), level);
            return Some(ext_text(11, GSO));
        }
        if let Some(d) = &o.drawing {
            if let Some((x, (od, texts))) = raw.and_then(|x| x.drawing.as_ref().map(|dr| (x, dr))) {
                if d.shapes == od.shapes && (d.width, d.height) == (od.width, od.height) {
                    self.patch_drawing(out, x, texts, d, level);
                    return Some(x.text.clone());
                }
            }
            return Some(self.drawing_recs(out, d, level));
        }
        if let Some(x) = raw {
            if let (Some(id), Some((list, _)), true) = (o.kind.story(), &x.story, x.kind == o.kind) {
                push(out, record::CTRL_HEADER, level, first_body(&x.recs));
                let mut list = list.clone();
                set_u16(&mut list, 0, self.doc.story(id).paras.len() as u16);
                push(out, record::LIST_HEADER, level + 1, &list);
                self.write_story(out, id, level + 1);
                return Some(x.text.clone());
            }
        }
        let (bw, m) = (self.sec.page.body().2, self.sec.page.margin);
        match o.kind {
            ObjectKind::HeaderFooter { footer, pages, story } => {
                let id = if footer { FOOT } else { HEAD };
                let side = match pages {
                    PageSide::Both => 0,
                    PageSide::Even => 1,
                    PageSide::Odd => 2,
                };
                let mut b = Buf::default();
                b.u32(id).u32(side).u32(0);
                push(out, record::CTRL_HEADER, level, &b.0);
                let mut l = Buf::default();
                let h = if footer { m.footer } else { m.header };
                l.u16(self.doc.story(story).paras.len() as u16).u16(0).u32(if footer { 2 << 5 } else { 0 });
                l.u32(bw as u32).u32(h as u32).bytes(&[0; 18]);
                push(out, record::LIST_HEADER, level + 1, &l.0);
                self.write_story(out, story, level + 1);
                Some(ext_text(16, id))
            }
            ObjectKind::Note { endnote, story } => {
                let id = if endnote { EN } else { FN };
                let n = self.doc.sections.iter().flat_map(|s| &s.paras).flat_map(|p| p.objects()).filter(|x| {
                    matches!(x.kind, ObjectKind::Note { endnote: e, .. } if e == endnote)
                });
                let number = n.take_while(|x| !std::ptr::eq(x.as_ref(), o)).count() as u32 + 1;
                let st = self.sec.notes.style;
                let inst = 0x4759_0000u32 ^ story.0.wrapping_mul(2_654_435_761);
                let mut b = Buf::default();
                b.u32(id).u32(number).wchar(st.prefix).wchar(st.suffix).u32(0).u32(inst);
                push(out, record::CTRL_HEADER, level, &b.0);
                let mut l = Buf::default();
                l.u16(self.doc.story(story).paras.len() as u16).u16(0).u32(0).bytes(&[0; 8]);
                push(out, record::LIST_HEADER, level + 1, &l.0);
                self.write_story(out, story, level + 1);
                Some(ext_text(17, id))
            }
            ObjectKind::PageNum(pn) => {
                let mut b = Buf::default();
                b.u32(PGNP).u32(codes::num_format_code(pn.format) | codes::page_num_pos_code(pn.pos) << 8);
                b.u16(0).u16(0).u16(0).wchar(pn.side);
                push(out, record::CTRL_HEADER, level, &b.0);
                Some(ext_text(21, PGNP))
            }
            ObjectKind::NewPageNum(n) => {
                let mut b = Buf::default();
                b.u32(NWNO).u32(0).u16(n as u16);
                push(out, record::CTRL_HEADER, level, &b.0);
                Some(ext_text(21, NWNO))
            }
            ObjectKind::Columns(def) => {
                push_relevel(out, &cold_records(&def), level);
                Some(ext_text(2, COLD))
            }
            ObjectKind::AutoNum { kind, style, num } => {
                let mut b = Buf::default();
                let props = codes::num_kind_code(kind) | codes::num_format_code(style.format) << 4 | u32::from(style.superscript) << 12;
                b.u32(ATNO).u32(props).u16(num as u16).wchar(style.user).wchar(style.prefix).wchar(style.suffix);
                push(out, record::CTRL_HEADER, level, &b.0);
                Some(ext_text(18, ATNO))
            }
            ObjectKind::Field { end: true, .. } => match raw {
                Some(x) => Some(x.text.clone()),
                None => Some(ext_text(4, HLK & 0x00FF_FFFF)),
            },
            ObjectKind::Field { end: false, id } if raw.is_none() => {
                let f = o.field.as_ref()?;
                let ctrl = u32::from_be_bytes(f.ctrl);
                let units: Vec<u16> = f.command.encode_utf16().take(u16::MAX as usize).collect();
                let mut b = Buf::default();
                b.u32(ctrl).u32(f.props).u8(f.extra).u16(units.len() as u16);
                for &u in &units {
                    b.u16(u);
                }
                b.u32(id).u32(0);
                push(out, record::CTRL_HEADER, level, &b.0);
                if !f.name.is_empty() {
                    push(out, record::CTRL_DATA, level + 1, &name_param_set(&f.name));
                }
                Some(ext_text(3, ctrl))
            }
            ObjectKind::Bookmark if raw.is_none() => {
                let f = o.field.as_ref()?;
                let ctrl = u32::from_be_bytes(firefly_model::BOOKMARK);
                push(out, record::CTRL_HEADER, level, &ctrl.to_le_bytes());
                push(out, record::CTRL_DATA, level + 1, &name_param_set(&f.name));
                Some(ext_text(22, ctrl))
            }
            _ => {
                let x = raw?;
                push_relevel(out, &x.recs, level);
                Some(x.text.clone())
            }
        }
    }

    fn write_table(&self, out: &mut Vec<u8>, t: &Table, x: Option<&HwpRaw>, level: u16) -> Vec<u16> {
        let tr = x.and_then(|x| x.table.as_ref().map(|tr| (x, tr)));
        let size = (t.width(), *t.row_bounds().last().unwrap_or(&0));
        match tr {
            Some((x, tr)) if tr.table == *t => {
                push(out, record::CTRL_HEADER, level, first_body(&x.recs));
                push_relevel(out, &tr.pre, level);
                push(out, record::TABLE, level + 1, &tr.table_rec);
                for (c, (list, _)) in t.cells.iter().zip(&tr.cells) {
                    let mut list = list.clone();
                    set_u16(&mut list, 0, self.doc.story(c.story).paras.len() as u16);
                    push(out, record::LIST_HEADER, level + 1, &list);
                    self.write_story(out, c.story, level + 1);
                }
                x.text.clone()
            }
            Some((x, tr)) => {
                let mut head = first_body(&x.recs).to_vec();
                patch_common(&mut head, &t.place, size, &t.out_margin);
                push(out, record::CTRL_HEADER, level, &head);
                push_relevel(out, &tr.pre, level);
                let props = Cur::new(&tr.table_rec).u32();
                self.write_table_body(out, t, props, Some(tr), level);
                x.text.clone()
            }
            None => {
                let inst = 0x4759_1000u32 ^ t.cells.first().map_or(0, |c| c.story.0).wrapping_mul(2_654_435_761);
                let head = common_rec(TBL, common_props(&t.place, 2), &t.place, size, &t.out_margin, inst);
                push(out, record::CTRL_HEADER, level, &head);
                self.write_table_body(out, t, 0x0400_0000, None, level);
                ext_text(11, TBL)
            }
        }
    }

    fn write_table_body(&self, out: &mut Vec<u8>, t: &Table, orig_props: u32, orig: Option<&TableRaw>, level: u16) {
        let cell_tmpl = orig.and_then(|tr| tr.cells.first()).map(|c| &c.0[..]);
        let orig_list = |c: &firefly_model::Cell| -> Option<&[u8]> {
            let tr = orig?;
            let k = tr.table.cells.iter().position(|o| o.story == c.story)?;
            tr.cells.get(k).map(|l| &l.0[..])
        };
        let mut b = Buf::default();
        let props = orig_props & !7 | codes::table_split_code(t.split) | u32::from(t.repeat_header) << 2;
        b.u32(props).u16(t.rows).u16(t.cols).i16(t.spacing as i16);
        let m = t.in_margin;
        b.i16(m.left as i16).i16(m.right as i16).i16(m.top as i16).i16(m.bottom as i16);
        for r in 0..t.rows {
            b.u16(t.cells.iter().filter(|c| c.row == r).count() as u16);
        }
        b.u16(t.border_fill).u16(0);
        push(out, record::TABLE, level + 1, &b.0);
        for c in &t.cells {
            let mut l = Buf::default();
            let n = self.doc.story(c.story).paras.len() as u16;
            let mine = orig_list(c);
            let header = codes::CELL_HEADER_BIT.map_or(0, |b| 1 << b);
            let base = mine.filter(|b| b.len() >= 8).map_or(0, |b| Cur::new(&b[4..8]).u32() & !(3 << 5) & !header);
            let props = base | codes::cell_align_code(c.valign) << 5 | if c.header { header } else { 0 };
            l.u16(n).u16(0).u32(props);
            l.u16(c.col).u16(c.row).u16(c.col_span).u16(c.row_span).u32(c.width as u32).u32(c.height as u32);
            let cm = t.cell_margin(c);
            l.i16(cm.left as i16).i16(cm.right as i16).i16(cm.top as i16).i16(cm.bottom as i16);
            l.u16(c.border_fill);
            match mine.or(cell_tmpl).filter(|t| t.len() > 34) {
                Some(tail) => {
                    let mut tail = tail[34..].to_vec();
                    set_u32(&mut tail, 0, c.width as u32);
                    l.bytes(&tail);
                }
                None => {
                    l.u32(c.width as u32).bytes(&[0; 9]);
                }
            }
            push(out, record::LIST_HEADER, level + 1, &l.0);
            self.write_story(out, c.story, level + 1);
        }
    }

    fn write_picture(&self, out: &mut Vec<u8>, pic: &Picture, x: Option<&HwpRaw>, level: u16) -> Vec<u16> {
        let size = (pic.width, pic.height);
        if let Some(x) = x {
            if let Ok(recs) = record::parse(&x.recs) {
                for (k, r) in recs.iter().enumerate() {
                    let mut body = x.recs[r.body.clone()].to_vec();
                    if k == 0 {
                        patch_common(&mut body, &pic.place, size, &pic.out_margin);
                    } else if r.tag == record::SHAPE_COMPONENT && r.level == 1 && Cur::new(&body).u32() == PIC {
                        let orig = (Cur::new(&body[20..]).i32(), Cur::new(&body[24..]).i32());
                        set_u32(&mut body, 28, pic.width as u32);
                        set_u32(&mut body, 32, pic.height as u32);
                        set_u32(&mut body, 42, (pic.width / 2) as u32);
                        set_u32(&mut body, 46, (pic.height / 2) as u32);
                        if orig.0 > 0 && orig.1 > 0 && body.len() >= 140 {
                            set_f64(&mut body, 100, pic.width as f64 / orig.0 as f64);
                            set_f64(&mut body, 132, pic.height as f64 / orig.1 as f64);
                        }
                        if body.len() >= 42 {
                            let flip = Cur::new(&body[36..]).u32() & !3 | flip_bits(&pic.look);
                            set_u32(&mut body, 36, flip);
                            set_u16(&mut body, 40, pic.look.rotation.rem_euclid(360) as u16);
                        }
                        if body.len() >= 196 {
                            for (i, v) in rot_matrix(pic.look.rotation, pic.width, pic.height).into_iter().enumerate() {
                                set_f64(&mut body, 148 + i * 8, v);
                            }
                        }
                    } else if r.tag == record::SHAPE_PICTURE {
                        for (i, v) in pic.clip.iter().enumerate() {
                            set_u32(&mut body, 44 + i * 4, *v as u32);
                        }
                        if body.len() >= 71 {
                            body[68] = pic.look.bright as u8;
                            body[69] = pic.look.contrast as u8;
                            body[70] = effect_code(pic.look.effect);
                        }
                        set_u16(&mut body, 71, self.bins.get(&pic.bin));
                    }
                    push(out, r.tag, r.level + level, &body);
                }
                return x.text.clone();
            }
        }
        let inst = 0x4759_2000u32 ^ (out.len() as u32).wrapping_mul(2_654_435_761);
        let head = common_rec(GSO, common_props(&pic.place, 1), &pic.place, size, &pic.out_margin, inst);
        push(out, record::CTRL_HEADER, level, &head);
        let (w, h) = size;
        let mut c = Buf::default();
        c.u32(PIC).u32(PIC).i32(0).i32(0).u16(0).u16(1);
        let angle = pic.look.rotation.rem_euclid(360) as u16;
        c.u32(w as u32).u32(h as u32).u32(w as u32).u32(h as u32).u32(0x0408_0000 | flip_bits(&pic.look)).u16(angle).i32(w / 2).i32(h / 2);
        c.u16(1);
        let unit = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0f64];
        for m in [unit, unit, rot_matrix(pic.look.rotation, w, h)] {
            for v in m {
                c.bytes(&v.to_le_bytes());
            }
        }
        push(out, record::SHAPE_COMPONENT, level + 1, &c.0);
        let mut p = Buf::default();
        p.u32(0).i32(0).u32(0);
        for (px, py) in [(0, 0), (w, 0), (w, h), (0, h)] {
            p.i32(px).i32(py);
        }
        for v in pic.clip {
            p.i32(v);
        }
        p.bytes(&[0; 8])
            .u8(pic.look.bright as u8)
            .u8(pic.look.contrast as u8)
            .u8(effect_code(pic.look.effect))
            .u16(self.bins.get(&pic.bin))
            .u8(0)
            .u32(inst ^ 1)
            .u32(0);
        p.u32(pic.dim.0 as u32).u32(pic.dim.1 as u32).u8(0);
        push(out, record::SHAPE_PICTURE, level + 2, &p.0);
        ext_text(11, GSO)
    }
}

impl SecWriter<'_> {
    fn patch_drawing(&self, out: &mut Vec<u8>, x: &HwpRaw, texts: &[(StoryId, Vec<ParaId>)], d: &Drawing, level: u16) {
        let Ok(recs) = record::parse(&x.recs) else {
            push_relevel(out, &x.recs, level);
            return;
        };
        let mut boxes = texts.iter();
        let mut i = 0;
        while i < recs.len() {
            let r = &recs[i];
            let mut body = x.recs[r.body.clone()].to_vec();
            if i == 0 {
                patch_common(&mut body, &d.place, (d.width, d.height), &d.out_margin);
                set_u32(&mut body, 24, d.place.z_order as u32);
            } else if r.tag == record::LIST_HEADER && parent_tag(&recs, i) == Some(record::SHAPE_COMPONENT) {
                if let Some((id, _)) = boxes.next().filter(|(id, ids)| !self.story_unchanged(*id, ids)) {
                    set_u16(&mut body, 0, self.doc.story(*id).paras.len() as u16);
                    push(out, record::LIST_HEADER, r.level + level, &body);
                    let mut l = Cur::new(&body);
                    l.bytes(8);
                    let (ml, mr) = (l.i16() as i32, l.i16() as i32);
                    l.bytes(4);
                    let width = l.u32() as i32 - ml - mr;
                    self.write_box_story(out, *id, r.level + level, width);
                    let lv = r.level;
                    i += 1;
                    while i < recs.len() && (recs[i].level > lv || (recs[i].level == lv && recs[i].tag == record::PARA_HEADER)) {
                        i += 1;
                    }
                    continue;
                }
            }
            push(out, r.tag, r.level + level, &body);
            i += 1;
        }
    }

    fn drawing_recs(&self, out: &mut Vec<u8>, d: &Drawing, level: u16) -> Vec<u16> {
        let inst = 0x4759_3000u32 ^ (out.len() as u32).wrapping_mul(2_654_435_761);
        let size = (d.width.max(1), d.height.max(1));
        let props = common_props(&d.place, 1);
        let mut head = common_rec(GSO, props, &d.place, size, &d.out_margin, inst);
        set_u32(&mut head, 24, d.place.z_order as u32);
        push(out, record::CTRL_HEADER, level, &head);
        if let [s] = d.shapes.as_slice() {
            self.shape_recs(out, s, d.shadow, None, level + 1, (0.0, 0.0), size, inst);
        } else {
            let mut c = component_head(CON, true, (0, 0), 0, size, 0);
            c.u16(d.shapes.len() as u16);
            for s in &d.shapes {
                c.u32(shape_id(&s.geom));
            }
            push(out, record::SHAPE_COMPONENT, level + 1, &c.0);
            for (k, s) in d.shapes.iter().enumerate() {
                let (bx, by, bw, bh) = s.geom.bounds();
                let sz = ((bw.round() as i32).max(1), (bh.round() as i32).max(1));
                self.shape_recs(out, s, d.shadow, Some(1), level + 2, (bx.round(), by.round()), sz, inst.wrapping_add(k as u32 + 1));
            }
        }
        ext_text(11, GSO)
    }

    #[allow(clippy::too_many_arguments)]
    fn shape_recs(
        &self,
        out: &mut Vec<u8>,
        s: &Shape,
        shadow: Option<firefly_model::DrawShadow>,
        group: Option<u16>,
        level: u16,
        o: (f32, f32),
        size: (i32, i32),
        inst: u32,
    ) {
        let id = shape_id(&s.geom);
        let text = s.text.filter(|t| (t.story.0 as usize) < self.doc.stories.len());
        let mut c = component_head(id, group.is_none(), (o.0 as i32, o.1 as i32), group.unwrap_or(0), size, group.unwrap_or(0) as usize);
        if text.is_some() {
            let at = if group.is_none() { 36 } else { 32 };
            let v = Cur::new(&c.0[at..at + 4]).u32();
            set_u32(&mut c.0, at, v | 1 << 24);
        }
        let (color, width, kind, arrows) = match s.stroke {
            Some(st) => {
                (codes::colorref(st.color), st.width.round().max(0.0) as i32, codes::border_shape_code(Some(st.shape)) as u32, codes::arrow_bits(st.head, st.tail))
            }
            None => (0, 33, 0, 0),
        };
        c.u32(color).i32(width).u32(kind | 1 << 6 | arrows).u8(0);
        match &s.fill {
            Fill::Solid(col) => {
                c.u32(1).u32(codes::colorref(*col)).u32(0).u32(0xFFFF_FFFF).u32(0).u8(0);
            }
            Fill::Gradient { from, to, angle } => {
                c.u32(4).u8(1).i32(angle.round() as i32).u32(0).u32(0).u32(255).u32(2);
                c.u32(codes::colorref(*from)).u32(codes::colorref(*to)).u32(1).u8(50).u8(0);
            }
            Fill::None => {
                c.u32(0).u32(0);
            }
        }
        match shadow {
            Some(sh) => {
                let kind = 1 + u32::from(sh.dx >= 0.0) + 2 * u32::from(sh.dy >= 0.0);
                c.u32(kind).u32(codes::colorref(sh.color)).i32(sh.dx.round() as i32).i32(sh.dy.round() as i32);
            }
            None => {
                c.u32(0).u32(0x00B2_B2B2).i32(0).i32(0);
            }
        }
        c.u32(inst ^ 0x4000_0001).u8(0).u8(0);
        push(out, record::SHAPE_COMPONENT, level, &c.0);
        let sub = level + 1;
        if let Some(t) = text {
            let mut l = Buf::default();
            l.u16(self.doc.story(t.story).paras.len() as u16).u16(0).u32(codes::cell_align_code(t.valign) << 5);
            for m in t.margin {
                l.i16(m as i16);
            }
            l.u32(size.0 as u32).bytes(&[0; 13]);
            push(out, record::LIST_HEADER, sub, &l.0);
            self.write_box_story(out, t.story, sub, size.0 - t.margin[0] as i32 - t.margin[1] as i32);
        }
        let mut g = Buf::default();
        let pt = |g: &mut Buf, v: (f32, f32)| {
            g.i32((v.0 - o.0).round() as i32).i32((v.1 - o.1).round() as i32);
        };
        let tag = match &s.geom {
            Geom::Rect { pts, round } => {
                g.u8(*round);
                for &v in pts {
                    pt(&mut g, v);
                }
                record::SHAPE_RECT
            }
            Geom::Ellipse { center, ax1, ax2 } => {
                g.u32(0);
                pt(&mut g, *center);
                pt(&mut g, (center.0 + ax1.0, center.1 + ax1.1));
                pt(&mut g, (center.0 + ax2.0, center.1 + ax2.1));
                g.bytes(&[0; 32]);
                record::SHAPE_ELLIPSE
            }
            Geom::Arc { center, ax1, ax2, close } => {
                g.u8(*close);
                pt(&mut g, *center);
                pt(&mut g, (center.0 + ax1.0, center.1 + ax1.1));
                pt(&mut g, (center.0 + ax2.0, center.1 + ax2.1));
                record::SHAPE_ARC
            }
            Geom::Line(p) if p.len() == 2 => {
                pt(&mut g, p[0]);
                pt(&mut g, p[1]);
                g.u16(0);
                record::SHAPE_LINE
            }
            Geom::Polygon(p) | Geom::Line(p) | Geom::Curve { pts: p, .. } => {
                g.i32(p.len() as i32);
                for &v in p {
                    pt(&mut g, v);
                }
                if !matches!(s.geom, Geom::Polygon(_)) {
                    let curved = match &s.geom {
                        Geom::Curve { curved, .. } => curved.as_slice(),
                        _ => &[],
                    };
                    let kinds: Vec<u8> = (0..p.len().saturating_sub(1)).map(|i| curved.get(i).copied().unwrap_or(false) as u8).collect();
                    g.bytes(&kinds).u32(0);
                    record::SHAPE_CURVE
                } else {
                    record::SHAPE_POLYGON
                }
            }
        };
        push(out, tag, sub, &g.0);
    }
}

fn parent_tag(recs: &[record::Rec], i: usize) -> Option<u16> {
    let lv = recs[i].level.checked_sub(1)?;
    recs[..i].iter().rev().find(|r| r.level <= lv).filter(|r| r.level == lv).map(|r| r.tag)
}

fn shape_id(g: &Geom) -> u32 {
    record::ctrl_id(match g {
        Geom::Rect { .. } => b"$rec",
        Geom::Polygon(_) => b"$pol",
        Geom::Ellipse { .. } => b"$ell",
        Geom::Arc { .. } => b"$arc",
        Geom::Line(p) if p.len() == 2 => b"$lin",
        Geom::Line(_) | Geom::Curve { .. } => b"$cur",
    })
}

fn component_head(id: u32, top: bool, offset: (i32, i32), group: u16, (w, h): (i32, i32), extra_pairs: usize) -> Buf {
    let mut c = Buf::default();
    c.u32(id);
    if top {
        c.u32(id);
    }
    c.i32(offset.0).i32(offset.1).u16(group).u16(1);
    c.u32(w as u32).u32(h as u32).u32(w as u32).u32(h as u32).u32(0x0008_0000).u16(0).i32(w / 2).i32(h / 2);
    let pairs = 1 + extra_pairs;
    c.u16(pairs as u16);
    let mut m = |e: [f64; 6]| {
        for v in e {
            c.bytes(&v.to_le_bytes());
        }
    };
    m([1.0, 0.0, offset.0 as f64, 0.0, 1.0, offset.1 as f64]);
    for _ in 0..2 * pairs {
        m([1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    }
    c
}

fn patch_sec_def(recs: &[u8], sec: &Section) -> Vec<u8> {
    let Ok(rs) = record::parse(recs) else { return recs.to_vec() };
    let is_secd = rs.first().is_some_and(|r| Cur::new(&recs[r.body.clone()]).u32() == SECD);
    if !is_secd {
        return recs.to_vec();
    }
    let mut out = Vec::with_capacity(recs.len());
    let mut footnote_done = false;
    for (k, r) in rs.iter().enumerate() {
        let mut body = recs[r.body.clone()].to_vec();
        if k == 0 {
            set_u16(&mut body, 20, sec.start_page as u16);
        } else if r.tag == record::PAGE_DEF {
            body = page_def_rec(&sec.page, Cur::new(body.get(36..40).unwrap_or(&[])).u32());
        } else if r.tag == record::FOOTNOTE_SHAPE && !footnote_done {
            footnote_done = true;
            body = footnote_shape_rec(&sec.notes, Some(&body));
        }
        push(&mut out, r.tag, r.level, &body);
    }
    out
}

fn page_def_rec(p: &PageDef, orig_props: u32) -> Vec<u8> {
    let m = p.margin;
    let mut b = Buf::default();
    b.u32(p.width as u32).u32(p.height as u32);
    for v in [m.left, m.right, m.top, m.bottom, m.header, m.footer, m.gutter] {
        b.u32(v as u32);
    }
    b.u32(orig_props & !1 | u32::from(p.landscape));
    b.0
}

fn footnote_shape_rec(n: &NoteDef, orig: Option<&[u8]>) -> Vec<u8> {
    let numbering: u32 = match n.numbering {
        firefly_model::NoteNumbering::Continuous => 0,
        firefly_model::NoteNumbering::PerSection => 1,
        firefly_model::NoteNumbering::PerPage => 2,
    };
    let props = orig.map_or(0, |o| Cur::new(o).u32()) & !0x1CFF
        | codes::num_format_code(n.style.format)
        | numbering << 10
        | u32::from(n.style.superscript) << 12;
    let start = n.start.clamp(1, u16::MAX as u32) as u16;
    let color = orig.map_or(0, |o| Cur::new(o.get(24..28).unwrap_or(&[])).u32());
    let mut b = Buf::default();
    b.u32(props).wchar(n.style.user).wchar(n.style.prefix).wchar(n.style.suffix).u16(start);
    b.i32(n.line_length).u16(n.above_line as u16).u16(n.below_line as u16).u16(n.between as u16);
    b.u8(if n.line_length == 0 { 0 } else { 1 }).u8(codes::line_width_code(n.line_width)).u32(color);
    b.0
}

fn generated_head(sec: &Section, outline: u16) -> Vec<(Vec<u16>, Vec<u8>)> {
    let mut secd = Vec::new();
    let mut b = Buf::default();
    b.u32(SECD).u32(codes::section_view_bits(&sec.view)).i16(1134).i16(0).i16(0).u32(8000).u16(outline).u16(sec.start_page as u16);
    b.u16(0).u16(0).u16(0).bytes(&[0; 19]);
    push(&mut secd, record::CTRL_HEADER, 0, &b.0);
    push(&mut secd, record::PAGE_DEF, 1, &page_def_rec(&sec.page, 0));
    push(&mut secd, record::FOOTNOTE_SHAPE, 1, &footnote_shape_rec(&sec.notes, None));
    let endnote = NoteDef { style: NumStyle { suffix: Some(')'), ..NumStyle::default() }, line_length: 0, ..NoteDef::default() };
    push(&mut secd, record::FOOTNOTE_SHAPE, 1, &footnote_shape_rec(&endnote, None));
    for _ in 0..3 {
        let mut p = Buf::default();
        p.u32(1).i16(1417).i16(1417).i16(1417).i16(1417).u16(1);
        push(&mut secd, record::PAGE_BORDER_FILL, 1, &p.0);
    }
    vec![(ext_text(2, SECD), secd), (ext_text(2, COLD), cold_records(&sec.page.columns))]
}

fn cold_records(def: &ColumnDef) -> Vec<u8> {
    let count = def.count.max(1) as u16;
    let ratios = def.size_ratios();
    let attr = count << 2 | if ratios.is_some() { 0 } else { 0x1000 };
    let (line_type, line_width) = if def.line && count > 1 { (1u8, 1u8) } else { (0, 0) };
    let mut c = Buf::default();
    c.u32(COLD).u16(attr).i16(def.gap.clamp(0, i16::MAX as i32) as i16);
    for &v in ratios.unwrap_or(&[]) {
        c.u16(v);
    }
    c.u16(0).u8(line_type).u8(line_width).u32(0);
    let mut out = Vec::new();
    push(&mut out, record::CTRL_HEADER, 0, &c.0);
    out
}

fn flip_bits(l: &firefly_model::PicLook) -> u32 {
    u32::from(l.flip_h) | u32::from(l.flip_v) << 1
}

fn effect_code(e: firefly_model::PicEffect) -> u8 {
    match e {
        firefly_model::PicEffect::Real => 0,
        firefly_model::PicEffect::Gray => 1,
        firefly_model::PicEffect::BlackWhite => 2,
    }
}

pub(crate) fn rot_matrix(deg: i32, w: i32, h: i32) -> [f64; 6] {
    if deg.rem_euclid(360) == 0 {
        return [1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    }
    let r = (deg as f64).to_radians();
    let (s, c) = r.sin_cos();
    let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
    [c, -s, cx - cx * c + cy * s, s, c, cy - cx * s - cy * c]
}
