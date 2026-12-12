use std::collections::HashMap;
use std::sync::Arc;

use firefly_model::{
    Affine, Align, BinItem, Border, BorderFill, Bullet, Cell, CharShape, Color, ColSizes, ColumnDef, Document, Drawing, Equation, Fill, FontFace,
    Geom, HeadGap, Heading, HeadingKind, HwpUnit, Field, LatinBreak, Margins, NonLatinBreak, NoteDef, NumFormat, NumStyle,
    Numbering, Object, ObjectKind, PageDef, PageMargin, PageNumber, PageSide, ParaHead, ParaId, ParaShape, Paragraph,
    Picture, Placement, Script, Section, Shadow, ShadowKind, Shape, ShapeText, Source, Story, StoryId, Strikeout, Stroke,
    Style, StyleKind, TabDef, TabKind, TabStop, Table, Underline, UnderlinePos, VAlign,
};

use crate::record::{self, Cur, Rec, ctrl_id, subtree_end};
use crate::{
    Error, FileHeader, HwpRaw, HwpSource, InfoSource, ParaSource, SectionSource, TableRaw, cfb, codes, inflate,
};

pub(crate) const SECD: u32 = ctrl_id(b"secd");
pub(crate) const COLD: u32 = ctrl_id(b"cold");
pub(crate) const TBL: u32 = ctrl_id(b"tbl ");
pub(crate) const GSO: u32 = ctrl_id(b"gso ");
pub(crate) const PIC: u32 = ctrl_id(b"$pic");
pub(crate) const CON: u32 = ctrl_id(b"$con");
pub(crate) const OLE: u32 = ctrl_id(b"$ole");
pub(crate) const HEAD: u32 = ctrl_id(b"head");
pub(crate) const FOOT: u32 = ctrl_id(b"foot");
pub(crate) const FN: u32 = ctrl_id(b"fn  ");
pub(crate) const EN: u32 = ctrl_id(b"en  ");
pub(crate) const PGNP: u32 = ctrl_id(b"pgnp");
pub(crate) const NWNO: u32 = ctrl_id(b"nwno");
pub(crate) const ATNO: u32 = ctrl_id(b"atno");
pub(crate) const EQED: u32 = ctrl_id(b"eqed");
pub(crate) const HLK: u32 = ctrl_id(b"%hlk");
pub(crate) const BOKM: u32 = ctrl_id(b"bokm");

pub(crate) const MARGIN_SCALE: i32 = 2;

fn format_err(s: impl Into<String>) -> Error {
    Error::Format(s.into())
}

pub(crate) fn ctrl_len(u: u16) -> usize {
    match u {
        0 | 10 | 13 | 24..=31 => 1,
        _ => 8,
    }
}

pub(crate) fn is_extended(u: u16) -> bool {
    matches!(u, 1..=3 | 11 | 12 | 14..=18 | 21..=23)
}

pub fn read(bytes: &[u8]) -> Result<Document, Error> {
    let streams = cfb::read(bytes)?;
    let get = |name: &str| streams.iter().find(|s| s.path == name);
    let header = FileHeader::parse(&get("FileHeader").ok_or_else(|| format_err("HWP 문서 머리가 없습니다"))?.data)?;
    if header.encrypted() {
        return Err(format_err("암호가 걸린 문서는 열 수 없습니다"));
    }
    if header.distribution() {
        return Err(format_err("배포용 문서는 열 수 없습니다"));
    }
    if header.version >> 24 != 5 {
        return Err(format_err("HWP 5.0 형식이 아닙니다 (옛 HWP 3.0 등은 열 수 없습니다)"));
    }
    let unpack = |s: &cfb::Stream| if header.compressed() { inflate(&s.data) } else { Ok(s.data.clone()) };

    let mut doc = Document::new();
    doc.fonts = Default::default();
    doc.char_shapes.clear();
    doc.para_shapes.clear();
    doc.styles.clear();
    doc.border_fills.clear();
    doc.numberings.clear();
    doc.bullets.clear();
    doc.sections.clear();

    let info_data = unpack(get("DocInfo").ok_or_else(|| format_err("DocInfo가 없습니다"))?)?;
    let info = read_doc_info(info_data, &mut doc, &streams, header.compressed())?;
    if doc.char_shapes.is_empty() {
        doc.char_shapes.push(CharShape::default());
    }
    if doc.para_shapes.is_empty() {
        doc.para_shapes.push(ParaShape::default());
    }
    if doc.styles.is_empty() {
        doc.styles.push(Document::new().styles.remove(0));
    }
    for (l, list) in doc.fonts.iter_mut().enumerate() {
        if list.is_empty() {
            list.push(FontFace { name: if l == 0 { "함초롬바탕".into() } else { "함초롬바탕".into() } });
        }
    }

    let mut paths: Vec<(u32, &cfb::Stream)> = streams
        .iter()
        .filter_map(|s| s.path.strip_prefix("BodyText/Section").and_then(|n| n.parse().ok()).map(|n| (n, s)))
        .collect();
    paths.sort_by_key(|p| p.0);
    let mut sections = Vec::with_capacity(paths.len());
    for (_, s) in paths {
        let data = unpack(s)?;
        let (mut sec, src) = read_section(data, &mut doc.stories)?;
        sec.origin = Some(doc.sections.len());
        doc.sections.push(sec);
        sections.push(src);
    }
    if doc.sections.is_empty() {
        return Err(format_err("구역(BodyText/Section)이 없습니다"));
    }
    if let Some(id) = sections.first().and_then(|s| s.head.iter().find_map(|(_, recs)| secd_outline(recs))) {
        doc.outline = id;
    }
    doc.source = Some(Source(Arc::new(HwpSource { header, streams, info, sections })));
    Ok(doc)
}

pub(crate) fn media_type(ext: &str) -> String {
    match ext.to_ascii_lowercase().as_str() {
        "png" => "image/png".into(),
        "jpg" | "jpeg" => "image/jpg".into(),
        "bmp" => "image/bmp".into(),
        "gif" => "image/gif".into(),
        "tif" | "tiff" => "image/tiff".into(),
        "wmf" => "image/x-wmf".into(),
        "emf" => "image/x-emf".into(),
        other => format!("application/{other}"),
    }
}

fn read_doc_info(data: Vec<u8>, doc: &mut Document, streams: &[cfb::Stream], compressed: bool) -> Result<InfoSource, Error> {
    let recs = record::parse(&data)?;
    let mut counts = [0i64; 18];
    let mut fonts_read = 0usize;
    let mut bins = Vec::new();
    for r in &recs {
        let body = &data[r.body.clone()];
        let mut c = Cur::new(body);
        match r.tag {
            record::ID_MAPPINGS => {
                for v in counts.iter_mut() {
                    if c.left() >= 4 {
                        *v = c.i32() as i64;
                    }
                }
            }
            record::BIN_DATA => {
                let index = bins.len() + 1;
                let props = c.u16();
                let kind = props & 0xF;
                if kind == 0 {
                    bins.push((String::new(), 0));
                    continue;
                }
                let id = c.u16();
                let ext = if kind == 1 || kind == 2 { c.wstr() } else { String::new() };
                let path = format!("BinData/BIN{id:04X}.{ext}");
                let name = index.to_string();
                if let Some(s) = streams.iter().find(|s| s.path.eq_ignore_ascii_case(&path)) {
                    let mode = (props >> 4) & 3;
                    let data = if compressed && mode != 2 || mode == 1 {
                        inflate(&s.data).unwrap_or_else(|_| s.data.clone())
                    } else {
                        s.data.clone()
                    };
                    doc.bin_data.push(BinItem { id: name.clone(), path, media_type: media_type(&ext), data: Arc::from(data) });
                }
                bins.push((name, id));
            }
            record::FACE_NAME => {
                let mut lang = 6;
                let mut sum = 0i64;
                for l in 0..7 {
                    sum += counts[1 + l].max(0);
                    if (fonts_read as i64) < sum {
                        lang = l;
                        break;
                    }
                }
                fonts_read += 1;
                let _props = c.u8();
                doc.fonts[lang].push(FontFace { name: c.wstr() });
            }
            record::TAB_DEF => doc.tab_defs.push(read_tab_def(body)),
            record::NUMBERING => doc.numberings.push(read_numbering(body)),
            record::BULLET => doc.bullets.push(read_bullet(body)),
            record::BORDER_FILL => doc.border_fills.push(read_border_fill(body)),
            record::CHAR_SHAPE => doc.char_shapes.push(read_char_shape(body)),
            record::PARA_SHAPE => doc.para_shapes.push(read_para_shape(body)),
            record::STYLE => {
                let name = c.wstr();
                let eng_name = c.wstr();
                let props = c.u8();
                let next = c.u8();
                let _lang = c.i16();
                let para_shape = c.u16();
                let char_shape = c.u16();
                doc.styles.push(Style {
                    name,
                    eng_name,
                    kind: if props & 7 == 1 { StyleKind::Char } else { StyleKind::Para },
                    para_shape,
                    char_shape,
                    next_style: next as u16,
                });
            }
            _ => {}
        }
    }
    let fonts = std::array::from_fn(|l| doc.fonts[l].len());
    Ok(InfoSource {
        fonts,
        border_fills: doc.border_fills.len(),
        char_shapes: doc.char_shapes.len(),
        para_shapes: doc.para_shapes.len(),
        tab_defs: doc.tab_defs.len(),
        numberings: doc.numberings.len(),
        bins,
        data,
        recs,
    })
}

fn read_para_head(c: &mut Cur) -> ParaHead {
    let attr = c.u32();
    let width_adjust = c.i16() as HwpUnit;
    let offset = c.i16() as i32;
    let shape = c.u32();
    let mut head = ParaHead::new(codes::num_format((attr >> 5) & 0x1F), "");
    head.align = match attr & 3 {
        1 => Align::Center,
        2 => Align::Right,
        _ => Align::Left,
    };
    head.inst_width = attr & 4 != 0;
    head.auto_indent = attr & 8 != 0;
    head.width_adjust = width_adjust;
    head.gap = if attr & 16 != 0 { HeadGap::Unit(offset) } else { HeadGap::Percent(offset) };
    head.char_shape = (shape <= u16::MAX as u32).then_some(shape as u16);
    head.checkable = head.format.circled();
    head
}

fn read_numbering(b: &[u8]) -> Numbering {
    let mut c = Cur::new(b);
    let mut levels = Vec::new();
    for _ in 0..7 {
        if c.left() < 14 {
            break;
        }
        let mut head = read_para_head(&mut c);
        head.text = c.wstr();
        levels.push(head);
    }
    let start = if c.left() >= 2 { c.u16() as u32 } else { 0 };
    for l in levels.iter_mut() {
        if c.left() >= 4 {
            l.start = c.u32();
        }
    }
    let first_extra = levels.len();
    while first_extra == 7 && levels.len() < 10 && c.left() >= 14 {
        let mut head = read_para_head(&mut c);
        head.text = c.wstr();
        levels.push(head);
    }
    for l in levels.iter_mut().skip(first_extra) {
        if c.left() >= 4 {
            l.start = c.u32();
        }
    }
    Numbering { start, levels }
}

fn read_bullet(b: &[u8]) -> Bullet {
    let mut c = Cur::new(b);
    let mut head = read_para_head(&mut c);
    let ch = c.wchar().unwrap_or('●');
    let image = c.i32();
    c.bytes(4);
    let checked = c.wchar();
    head.format = NumFormat::Symbol;
    head.text = if image != 0 { '●' } else { ch }.to_string();
    Bullet { head, checked }
}

fn read_border_fill(b: &[u8]) -> BorderFill {
    let mut c = Cur::new(b);
    let _props = c.u16();
    let mut side = || {
        let t = c.u8();
        let w = c.u8();
        let col = c.u32();
        Border { shape: codes::border_shape(t), width: codes::line_width(w), color: codes::color(col).unwrap_or(Color::BLACK) }
    };
    let (left, right, top, bottom) = (side(), side(), side(), side());
    c.bytes(6);
    let fill_type = c.u32();
    let fill = if fill_type & 1 != 0 { codes::color(c.u32()) } else { None };
    BorderFill { left, right, top, bottom, fill }
}

fn read_char_shape(b: &[u8]) -> CharShape {
    let mut c = Cur::new(b);
    let mut fonts = [0u16; 7];
    for f in &mut fonts {
        *f = c.u16();
    }
    let lang_u8 = |c: &mut Cur| {
        let mut a = [0u8; 7];
        for v in &mut a {
            *v = c.u8();
        }
        a
    };
    let ratio = lang_u8(&mut c);
    let spacing = lang_u8(&mut c).map(|v| v as i8);
    let rel_size = lang_u8(&mut c);
    let offset = lang_u8(&mut c).map(|v| v as i8);
    let height = c.i32();
    let props = c.u32();
    let sx = c.i8();
    let sy = c.i8();
    let text_color = codes::color(c.u32()).unwrap_or(Color::BLACK);
    let underline_color = codes::color(c.u32()).unwrap_or(Color::BLACK);
    let shade_color = codes::color(c.u32());
    let shadow_color = codes::color(c.u32()).unwrap_or(Shadow::default().color);
    let border_fill = if c.left() >= 2 { c.u16() } else { 0 };
    let strike_color = if c.left() >= 4 { codes::color(c.u32()).unwrap_or(Color::BLACK) } else { Color::BLACK };
    let bits = |s: u32, n: u32| (props >> s) & ((1 << n) - 1);
    let underline = match bits(2, 2) {
        0 => None,
        k => Some(Underline {
            pos: match k {
                1 => UnderlinePos::Bottom,
                2 => UnderlinePos::Center,
                _ => UnderlinePos::Top,
            },
            shape: codes::line_shape(bits(4, 4)),
            color: underline_color,
        }),
    };
    CharShape {
        height: if height > 0 { height } else { 1000 },
        text_color,
        shade_color,
        fonts,
        ratio: ratio.map(|v| v.max(1)),
        spacing,
        rel_size: rel_size.map(|v| v.max(1)),
        offset,
        bold: props & 2 != 0,
        italic: props & 1 != 0,
        underline,
        strikeout: (bits(18, 3) != 0).then(|| Strikeout { shape: codes::line_shape(bits(26, 4)), color: strike_color }),
        script: if props & (1 << 15) != 0 {
            Script::Super
        } else if props & (1 << 16) != 0 {
            Script::Sub
        } else {
            Script::Normal
        },
        outline: bits(8, 3) as u8,
        shadow: Shadow {
            kind: match bits(11, 2) {
                1 => ShadowKind::Drop,
                2 => ShadowKind::Continuous,
                _ => ShadowKind::None,
            },
            color: shadow_color,
            x: sx,
            y: sy,
        },
        emboss: props & (1 << 13) != 0,
        engrave: props & (1 << 14) != 0,
        emphasis: bits(21, 4) as u8,
        use_kerning: props & (1 << 30) != 0,
        use_font_space: props & (1 << 25) != 0,
        border_fill,
    }
}

fn read_tab_def(b: &[u8]) -> TabDef {
    let mut c = Cur::new(b);
    let attr = c.u32();
    let n = c.i32().clamp(0, 256);
    let mut stops = Vec::new();
    for _ in 0..n {
        if c.left() < 8 {
            break;
        }
        let pos = (c.u32() / 2) as HwpUnit;
        let kind = match c.u8() {
            1 => TabKind::Right,
            2 => TabKind::Center,
            3 => TabKind::Decimal,
            _ => TabKind::Left,
        };
        let leader = codes::border_shape(c.u8());
        c.bytes(2);
        stops.push(TabStop { pos, kind, leader });
    }
    TabDef { auto_right: attr & 2 != 0, stops }
}
fn read_para_shape(b: &[u8]) -> ParaShape {
    let mut c = Cur::new(b);
    let p1 = c.u32();
    let margin_left = c.i32() / MARGIN_SCALE;
    let margin_right = c.i32() / MARGIN_SCALE;
    let indent = c.i32() / MARGIN_SCALE;
    let space_before = c.i32() / MARGIN_SCALE;
    let space_after = c.i32() / MARGIN_SCALE;
    let old_spacing = c.i32();
    let tab_def = c.u16();
    let heading_id = c.u16();
    let border_fill = c.u16();
    let border_offset = [c.i16(), c.i16(), c.i16(), c.i16()].map(|v| v as HwpUnit);
    let p2 = c.u32();
    let p3 = c.u32();
    let spacing = c.u32() as i32;
    let level_tail = (b.len() >= 58).then(|| c.u32());
    let bit = |p: u32, s: u32| p & (1 << s) != 0;
    let bits = |p: u32, s: u32, n: u32| (p >> s) & ((1 << n) - 1);
    let line_spacing = if b.len() >= 54 {
        let kind = bits(p3, 0, 5);
        codes::line_spacing(kind, if kind == 0 { spacing } else { spacing / MARGIN_SCALE })
    } else {
        let kind = bits(p1, 0, 2);
        codes::line_spacing(kind, if kind == 0 { old_spacing } else { old_spacing / MARGIN_SCALE })
    };
    ParaShape {
        align: codes::align(bits(p1, 2, 3)),
        valign: match bits(p1, 20, 2) {
            1 => VAlign::Top,
            2 => VAlign::Center,
            3 => VAlign::Bottom,
            _ => VAlign::Baseline,
        },
        heading: Heading {
            kind: match bits(p1, 23, 2) {
                1 => HeadingKind::Outline,
                2 => HeadingKind::Number,
                3 => HeadingKind::Bullet,
                _ => HeadingKind::None,
            },
            id: heading_id,
            level: level_tail.filter(|&v| v < 10).unwrap_or(bits(p1, 25, 3)) as u8,
        },
        indent,
        margin_left,
        margin_right,
        space_before,
        space_after,
        line_spacing,
        latin_break: match bits(p1, 5, 2) {
            1 => LatinBreak::Hyphenation,
            2 => LatinBreak::BreakWord,
            _ => LatinBreak::KeepWord,
        },
        non_latin_break: if bit(p1, 7) { NonLatinBreak::Char } else { NonLatinBreak::Word },
        widow_orphan: bit(p1, 16),
        keep_with_next: bit(p1, 17),
        keep_lines: bit(p1, 18),
        page_break_before: bit(p1, 19),
        snap_to_grid: bit(p1, 8),
        auto_space_eng: bit(p2, 4),
        auto_space_num: bit(p2, 5),
        condense: bits(p1, 9, 7) as u8,
        font_line_height: bit(p1, 22),
        line_wrap: bits(p2, 0, 2) as u8,
        suppress_line_numbers: false,
        checked: false,
        tab_def,
        border_fill,
        border_offset,
        border_connect: bit(p1, 28),
        border_ignore_margin: bit(p1, 29),
    }
}

pub(crate) fn secd_outline(recs: &[u8]) -> Option<u16> {
    let rs = record::parse(recs).ok()?;
    let mut c = Cur::new(&recs[rs.first()?.body.clone()]);
    (c.u32() == SECD).then(|| {
        c.bytes(14);
        c.u16()
    })
}

type SecDef = (PageDef, NoteDef, u32, firefly_model::SectionView);

fn read_sec_def(data: &[u8], recs: &[Rec]) -> SecDef {
    let mut page = PageDef::a4();
    let mut notes = NoteDef::default();
    let mut c = Cur::new(&data[recs[0].body.clone()]);
    c.bytes(4);
    let view = codes::section_view(c.u32());
    c.bytes(12);
    let start_page = c.u16() as u32;
    let mut footnote_seen = false;
    for r in &recs[1..] {
        let mut c = Cur::new(&data[r.body.clone()]);
        match r.tag {
            record::PAGE_DEF => {
                page.width = c.u32() as HwpUnit;
                page.height = c.u32() as HwpUnit;
                page.margin = PageMargin {
                    left: c.u32() as HwpUnit,
                    right: c.u32() as HwpUnit,
                    top: c.u32() as HwpUnit,
                    bottom: c.u32() as HwpUnit,
                    header: c.u32() as HwpUnit,
                    footer: c.u32() as HwpUnit,
                    gutter: c.u32() as HwpUnit,
                };
                page.landscape = c.u32() & 1 != 0;
            }
            record::FOOTNOTE_SHAPE if !footnote_seen => {
                footnote_seen = true;
                let props = c.u32();
                let user = c.wchar();
                let prefix = c.wchar();
                let suffix = c.wchar();
                let start = c.u16();
                let length = c.i32();
                let above = c.u16() as HwpUnit;
                let below = c.u16() as HwpUnit;
                let between = c.u16() as HwpUnit;
                let line_type = c.u8();
                let line_width = c.u8();
                notes = NoteDef {
                    style: NumStyle {
                        format: codes::num_format(props & 0xFF),
                        user,
                        prefix,
                        suffix,
                        superscript: props & (1 << 12) != 0,
                    },
                    line_length: if line_type == 0 && length == 0 { 0 } else { length },
                    line_width: codes::line_width(line_width),
                    above_line: above,
                    below_line: below,
                    between,
                    numbering: match (props >> 10) & 3 {
                        1 => firefly_model::NoteNumbering::PerSection,
                        2 => firefly_model::NoteNumbering::PerPage,
                        _ => firefly_model::NoteNumbering::Continuous,
                    },
                    start: u32::from(start.max(1)),
                };
            }
            _ => {}
        }
    }
    (page, notes, start_page, view)
}

pub(crate) struct Common {
    pub props: u32,
    pub vert: HwpUnit,
    pub horz: HwpUnit,
    pub width: HwpUnit,
    pub height: HwpUnit,
    pub z: i32,
    pub margin: Margins,
}

pub(crate) const EQEDIT: u16 = record::BEGIN + 72;

pub(crate) fn read_eqedit(b: &[u8], common: &Common) -> Equation {
    let mut c = Cur::new(b);
    let props = c.u32();
    let wstr = |c: &mut Cur| {
        let n = c.u16() as usize;
        let units: Vec<u16> = (0..n).map(|_| c.u16()).collect();
        String::from_utf16_lossy(&units)
    };
    let script = wstr(&mut c);
    let font_size = c.u32() as HwpUnit;
    let color = codes::color(c.u32()).unwrap_or(Color(0));
    let baseline = c.i16() as i32;
    let _ = c.u16();
    let version = wstr(&mut c);
    let font = wstr(&mut c);
    Equation {
        script,
        font_size: if font_size > 0 { font_size } else { 1000 },
        color,
        baseline: if (1..=100).contains(&baseline) { baseline } else { 85 },
        width: common.width,
        height: common.height,
        version: if version.is_empty() { "Equation Version 60".into() } else { version },
        font: if font.is_empty() { "HancomEQN".into() } else { font },
        line_mode: props & 1 != 0,
        out_margin: common.margin,
        place: common.placement(),
    }
}

pub(crate) fn read_common(b: &[u8]) -> Common {
    let mut c = Cur::new(b);
    c.bytes(4);
    let props = c.u32();
    let vert = c.i32();
    let horz = c.i32();
    let width = c.u32() as HwpUnit;
    let height = c.u32() as HwpUnit;
    let z = c.i32();
    let margin = Margins { left: c.i16() as _, right: c.i16() as _, top: c.i16() as _, bottom: c.i16() as _ };
    Common { props, vert, horz, width, height, z, margin }
}

impl Common {
    pub fn placement(&self) -> Placement {
        let p = self.props;
        let bits = |s: u32, n: u32| (p >> s) & ((1 << n) - 1);
        Placement {
            inline: p & 1 != 0,
            wrap: codes::wrap(bits(21, 3)),
            flow: codes::flow(bits(24, 2)),
            vert_rel: codes::vert_rel(bits(3, 2)),
            horz_rel: codes::horz_rel(bits(8, 2)),
            vert_align: codes::side(bits(5, 3)),
            horz_align: codes::side(bits(10, 3)),
            vert_offset: self.vert,
            horz_offset: self.horz,
            flow_with_text: bits(13, 1) != 0,
            allow_overlap: bits(14, 1) != 0,
            z_order: self.z,
        }
    }

    pub fn inline_size(&self) -> Option<(HwpUnit, HwpUnit)> {
        let m = self.margin;
        (self.props & 1 != 0).then_some((self.width + m.left + m.right, self.height + m.top + m.bottom))
    }
}

fn read_section(data: Vec<u8>, stories: &mut Vec<Story>) -> Result<(Section, SectionSource), Error> {
    let recs = record::parse(&data)?;
    let mut r =
        SecReader { data: &data, recs: &recs, stories, paras: HashMap::new(), head: Vec::new(), sec: None, columns: None, shadow: None };
    let mut i = 0;
    let mut paras = Vec::new();
    while i < recs.len() {
        if recs[i].tag == record::PARA_HEADER && recs[i].level == 0 {
            let first = paras.is_empty();
            paras.push(r.read_para(&mut i, first));
        } else {
            i += 1;
        }
    }
    if paras.is_empty() {
        paras.push(Paragraph::new(0, 0, 0));
    }
    let (mut page, notes, start_page, view) = r.sec.unwrap_or_else(|| (PageDef::a4(), NoteDef::default(), 0, Default::default()));
    page.columns = r.columns.unwrap_or_default();
    let sec = Section { page, notes, start_page, paras, origin: None, view };
    let (head, paras) = (std::mem::take(&mut r.head), std::mem::take(&mut r.paras));
    let src = SectionSource { data, head, page, notes, start_page, paras };
    Ok((sec, src))
}

struct SecReader<'a> {
    data: &'a [u8],
    recs: &'a [Rec],
    stories: &'a mut Vec<Story>,
    paras: HashMap<ParaId, ParaSource>,
    head: Vec<(Vec<u16>, Vec<u8>)>,
    sec: Option<SecDef>,
    columns: Option<ColumnDef>,
    shadow: Option<firefly_model::DrawShadow>,
}

pub(crate) fn parse_cold(body: &[u8]) -> ColumnDef {
    let mut c = Cur::new(body);
    c.bytes(4);
    let attr = c.u16();
    let gap = c.i16() as HwpUnit;
    let count = ((attr >> 2) & 0xFF).clamp(1, 255) as u8;
    let same = attr & 0x1000 != 0;
    let mut sizes = None;
    if !same && count > 1 {
        let vals: Vec<u16> = (0..2 * count as usize - 1).map(|_| c.u16()).collect();
        sizes = ColSizes::new(count as usize, &vals);
    }
    let _attr2 = c.u16();
    let line_type = c.u8();
    let line_width = c.u8();
    ColumnDef { count, gap: gap.max(0), line: line_type != 0 && line_width != 0 && count > 1, sizes }
}

struct TextSink {
    buf: String,
    shape: u16,
}

impl TextSink {
    fn push(&mut self, para: &mut Paragraph, s: &str, shape: u16) {
        if shape != self.shape {
            self.flush(para);
            self.shape = shape;
        }
        self.buf.push_str(s);
    }
    fn flush(&mut self, para: &mut Paragraph) {
        if !self.buf.is_empty() {
            para.push_str(&self.buf, self.shape);
            self.buf.clear();
        }
    }
}

impl SecReader<'_> {
    fn raw(&self, a: usize, b: usize) -> Vec<u8> {
        let mut out = Vec::new();
        record::push_shifted(&mut out, self.data, &self.recs[a..b], -(self.recs[a].level as i32));
        out
    }

    fn body(&self, i: usize) -> &[u8] {
        &self.data[self.recs[i].body.clone()]
    }

    fn read_paras(&mut self, i: &mut usize, end: usize, level: u16, max: usize) -> Vec<Paragraph> {
        let mut out = Vec::new();
        while *i < end && out.len() < max {
            let r = &self.recs[*i];
            if r.level != level || r.tag != record::PARA_HEADER {
                break;
            }
            out.push(self.read_para(i, false));
        }
        out
    }

    fn read_para(&mut self, i: &mut usize, first: bool) -> Paragraph {
        let start = *i;
        let end = subtree_end(self.recs, start);
        *i = end;
        let level = self.recs[start].level;
        let mut c = Cur::new(self.body(start));
        let _nchars = c.u32();
        let _mask = c.u32();
        let para_shape = c.u16();
        let style = c.u8();
        let brk = c.u8();

        let mut text: &[u8] = &[];
        let mut shapes: Vec<(u32, u16)> = Vec::new();
        let mut line_seg = None;
        let mut ctrls: Vec<usize> = Vec::new();
        let mut k = start + 1;
        while k < end {
            let r = &self.recs[k];
            if r.level == level + 1 {
                let b = &self.data[r.body.clone()];
                match r.tag {
                    record::PARA_TEXT => text = b,
                    record::PARA_CHAR_SHAPE => {
                        shapes = b
                            .chunks_exact(8)
                            .map(|p| {
                                (u32::from_le_bytes(p[..4].try_into().unwrap()), u32::from_le_bytes(p[4..].try_into().unwrap()) as u16)
                            })
                            .collect()
                    }
                    record::PARA_LINE_SEG => line_seg = Some(r.all.clone()),
                    record::CTRL_HEADER => ctrls.push(k),
                    _ => {}
                }
                k = subtree_end(self.recs, k);
            } else {
                k += 1;
            }
        }

        let units: Vec<u16> = text.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let first_shape = shapes.first().map_or(0, |s| s.1);
        let mut para = Paragraph::new(first_shape, para_shape, style as u16);
        para.page_break = brk & 4 != 0;
        para.column_break = brk & 8 != 0;
        let shape_at = |pos: usize| -> u16 {
            let n = shapes.partition_point(|s| s.0 as usize <= pos);
            shapes.get(n.saturating_sub(1)).map_or(0, |s| s.1)
        };
        let mut sink = TextSink { buf: String::new(), shape: first_shape };
        let mut next_ctrl = 0;
        let mut open_links: Vec<(u32, u32)> = Vec::new();
        let mut has_head = false;
        let mut pos = 0;
        while pos < units.len() {
            let u = units[pos];
            let shape = shape_at(pos);
            if u >= 32 {
                let n = if (0xD800..0xDC00).contains(&u) && pos + 1 < units.len() { 2 } else { 1 };
                let s: String = char::decode_utf16(units[pos..pos + n].iter().copied()).map(|r| r.unwrap_or('\u{FFFD}')).collect();
                let s = s.replace(firefly_model::OBJECT_CHAR, "\u{FFFD}");
                sink.push(&mut para, &s, shape);
                pos += n;
                continue;
            }
            if u == 13 {
                break;
            }
            let len = ctrl_len(u);
            let cu = units[pos..(pos + len).min(units.len())].to_vec();
            pos += len;
            if len == 1 {
                let s = match u {
                    10 => "\n",
                    24 => "\u{AD}",
                    30 => "\u{A0}",
                    31 => "\u{2007}",
                    _ => continue,
                };
                sink.push(&mut para, s, shape);
                continue;
            }
            if u == 9 {
                sink.push(&mut para, "\t", shape);
                continue;
            }
            sink.flush(&mut para);
            if !is_extended(u) {
                let field_end = |ctrl: u32| u == 4 && cu.get(1) == Some(&(ctrl as u16)) && cu.get(2).map(|v| v & 0xFF) == Some((ctrl >> 16) as u16 & 0xFF);
                let kind = match open_links.pop() {
                    Some((id, ctrl)) if field_end(ctrl) => ObjectKind::Field { end: true, id },
                    other => {
                        open_links.extend(other);
                        ObjectKind::Marker
                    }
                };
                let raw = HwpRaw { text: cu, recs: Vec::new(), kind, story: None, table: None, picture: None, drawing: None, equation: None, ole: None, caption: None };
                para.push_object(Arc::new(Object { raw: Arc::new(raw), ..Object::new(kind) }), shape);
                continue;
            }
            let id = cu.get(1).copied().unwrap_or(0) as u32 | (cu.get(2).copied().unwrap_or(0) as u32) << 16;
            let found = (next_ctrl..ctrls.len()).find(|&n| {
                let b = self.body(ctrls[n]);
                b.len() >= 4 && u32::from_le_bytes(b[..4].try_into().unwrap()) == id
            });
            let Some(n) = found else {
                let raw = HwpRaw { text: cu, recs: Vec::new(), kind: ObjectKind::Control, story: None, table: None, picture: None, drawing: None, equation: None, ole: None, caption: None };
                para.push_object(Arc::new(Object { raw: Arc::new(raw), ..Object::new(ObjectKind::Control) }), shape);
                continue;
            };
            next_ctrl = n + 1;
            let ci = ctrls[n];
            let ce = subtree_end(self.recs, ci);
            if first && para.is_empty() && (id == SECD || id == COLD) {
                if id == SECD && self.sec.is_none() {
                    self.sec = Some(read_sec_def(self.data, &self.recs[ci..ce]));
                }
                if id == COLD && self.columns.is_none() {
                    self.columns = Some(parse_cold(self.body(ci)));
                }
                self.head.push((cu, self.raw(ci, ce)));
                has_head = true;
                continue;
            }
            let obj = self.read_ctrl(ci, ce, id, cu);
            if let (ObjectKind::Field { end: false, id: fid }, Some(f)) = (obj.kind, &obj.field) {
                open_links.push((fid, u32::from_be_bytes(f.ctrl)));
            }
            para.push_object(obj, shape);
        }
        sink.flush(&mut para);
        if para.is_empty() {
            para.map_shapes(0..0, |_| first_shape);
        }
        let all = self.recs[start].all.start..self.recs[end - 1].all.end;
        self.paras.insert(
            para.id(),
            ParaSource {
                rev: para.rev(),
                para_shape: para.para_shape,
                style: para.style,
                page_break: para.page_break,
                column_break: para.column_break,
                raw: all,
                level,
                header: self.recs[start].body.clone(),
                line_seg,
                has_head,
            },
        );
        para
    }

    fn read_ctrl(&mut self, ci: usize, ce: usize, id: u32, text: Vec<u16>) -> Arc<Object> {
        let recs = self.raw(ci, ce);
        match id {
            TBL => return self.read_table(ci, ce, text, recs),
            GSO => return self.read_gso(ci, ce, text, recs),
            _ => {}
        }
        let body = self.body(ci).to_vec();
        let mut c = Cur::new(&body);
        c.bytes(4);
        let raw = |kind, story, table, picture, recs| HwpRaw { text: text.clone(), recs, kind, story, table, picture, drawing: None, equation: None, ole: None, caption: None };
        match id {
            HEAD | FOOT | FN | EN => {
                let props = c.u32();
                let level = self.recs[ci].level + 1;
                let mut i = ci + 1;
                while i < ce && !(self.recs[i].tag == record::LIST_HEADER && self.recs[i].level == level) {
                    i += 1;
                }
                let list = if i < ce { self.body(i).to_vec() } else { Vec::new() };
                let n = Cur::new(&list).u16() as usize;
                i += 1;
                let paras = self.read_paras(&mut i, ce, level, n.max(1));
                let ids: Vec<ParaId> = paras.iter().map(Paragraph::id).collect();
                let story = self.add_story(paras);
                let pages = match props & 3 {
                    1 => PageSide::Even,
                    2 => PageSide::Odd,
                    _ => PageSide::Both,
                };
                let kind = match id {
                    HEAD => ObjectKind::HeaderFooter { footer: false, pages, story },
                    FOOT => ObjectKind::HeaderFooter { footer: true, pages, story },
                    FN => ObjectKind::Note { endnote: false, story },
                    _ => ObjectKind::Note { endnote: true, story },
                };
                let r = raw(kind, Some((list, ids)), None, None, recs);
                return Arc::new(Object { raw: Arc::new(r), ..Object::new(kind) });
            }
            _ => {}
        }
        let mut field = None;
        let (kind, inline_size) = match id {
            _ if firefly_model::field_type(id.to_be_bytes()).is_some() => {
                let props = c.u32();
                let extra = c.u8();
                let n = c.u16() as usize;
                let units: Vec<u16> = (0..n).map(|_| c.u16()).collect();
                let fid = c.u32();
                let name = self.ctrl_data_name(ci, ce).unwrap_or_default();
                let f = Field { name, props, extra, ..Field::new(id.to_be_bytes(), &String::from_utf16_lossy(&units)) };
                field = Some(Box::new(f));
                (ObjectKind::Field { end: false, id: fid }, None)
            }
            BOKM => {
                field = Some(Box::new(Field::bookmark(&self.ctrl_data_name(ci, ce).unwrap_or_default())));
                (ObjectKind::Bookmark, None)
            }
            PGNP => {
                let props = c.u32();
                let _user = c.wchar();
                let _prefix = c.wchar();
                let _suffix = c.wchar();
                let side = c.wchar();
                let pn = PageNumber {
                    pos: codes::page_num_pos((props >> 8) & 0xF),
                    format: codes::num_format(props & 0xFF),
                    side,
                };
                (ObjectKind::PageNum(pn), None)
            }
            NWNO => {
                let props = c.u32();
                let num = c.u16() as u32;
                if props & 0xF == 0 { (ObjectKind::NewPageNum(num), None) } else { (ObjectKind::Control, None) }
            }
            ATNO => {
                let props = c.u32();
                let num = c.u16() as u32;
                let user = c.wchar();
                let prefix = c.wchar();
                let suffix = c.wchar();
                let style = NumStyle {
                    format: codes::num_format((props >> 4) & 0xFF),
                    user,
                    prefix,
                    suffix,
                    superscript: props & (1 << 12) != 0,
                };
                (ObjectKind::AutoNum { kind: codes::num_kind(props & 0xF), style, num }, None)
            }
            EQED => {
                let common = read_common(&body);
                let size = common.inline_size();
                let cap = self.read_caption(ci, ce);
                let model = cap.as_ref().map(|c| Box::new(c.0));
                if let Some(eq) = (ci + 1..ce).find(|&i| self.recs[i].tag == EQEDIT).map(|i| read_eqedit(self.body(i), &common)) {
                    let r = HwpRaw { equation: Some(eq.clone()), caption: cap, ..raw(ObjectKind::Equation, None, None, None, recs) };
                    return Arc::new(Object { raw: Arc::new(r), caption: model, ..Object::new_equation(eq) });
                }
                let r = HwpRaw { caption: cap, ..raw(ObjectKind::Equation, None, None, None, recs) };
                return Arc::new(Object { inline_size: size, caption: model, raw: Arc::new(r), ..Object::new(ObjectKind::Equation) });
            }
            COLD => (ObjectKind::Columns(parse_cold(&body)), None),
            _ => (ObjectKind::Control, None),
        };
        let r = raw(kind, None, None, None, recs);
        Arc::new(Object { inline_size, field, raw: Arc::new(r), ..Object::new(kind) })
    }

    fn ctrl_data_name(&self, ci: usize, ce: usize) -> Option<String> {
        let level = self.recs[ci].level + 1;
        let i = (ci + 1..ce).find(|&i| self.recs[i].tag == record::CTRL_DATA && self.recs[i].level == level)?;
        let body = self.body(i);
        let mut c = Cur::new(body);
        let (_set, count) = (c.u16(), c.u16());
        for _ in 0..count {
            let (item, kind) = (c.u32(), c.u16());
            if kind != 1 {
                return None;
            }
            let n = c.u16() as usize;
            let units: Vec<u16> = (0..n).map(|_| c.u16()).collect();
            if item == 0x4000_0000 {
                return Some(String::from_utf16_lossy(&units));
            }
        }
        None
    }

    fn read_caption(&mut self, ci: usize, ce: usize) -> Option<(firefly_model::Caption, Vec<u8>, Vec<ParaId>)> {
        let level = self.recs[ci].level + 1;
        let first = ci + 1;
        if first >= ce || self.recs[first].tag != record::LIST_HEADER || self.recs[first].level != level {
            return None;
        }
        let list = self.body(first).to_vec();
        let mut c = Cur::new(&list);
        let n = c.u16() as usize;
        c.u16();
        c.u32();
        let attr = c.u32();
        let width = (c.u32() as HwpUnit).clamp(0, 1_000_000);
        let gap = c.u16() as HwpUnit;
        let last_width = (c.u32() as HwpUnit).clamp(0, 10_000_000);
        let side = match attr & 3 {
            0 => firefly_model::CaptionSide::Left,
            1 => firefly_model::CaptionSide::Right,
            2 => firefly_model::CaptionSide::Top,
            _ => firefly_model::CaptionSide::Bottom,
        };
        let mut i = first + 1;
        let paras = self.read_paras(&mut i, ce, level, n.max(1));
        let ids: Vec<ParaId> = paras.iter().map(Paragraph::id).collect();
        let story = self.add_story(paras);
        Some((firefly_model::Caption { story, side, full: attr & 4 != 0, width, gap, last_width }, list, ids))
    }

    fn add_story(&mut self, mut paras: Vec<Paragraph>) -> StoryId {
        if paras.is_empty() {
            paras.push(Paragraph::new(0, 0, 0));
        }
        self.stories.push(Story { paras });
        StoryId((self.stories.len() - 1) as u32)
    }

    fn read_table(&mut self, ci: usize, ce: usize, text: Vec<u16>, recs: Vec<u8>) -> Arc<Object> {
        let common = read_common(self.body(ci));
        let cap = self.read_caption(ci, ce);
        let level = self.recs[ci].level + 1;
        let mut i = ci + 1;
        while i < ce && !(self.recs[i].tag == record::TABLE && self.recs[i].level == level) {
            i = subtree_end(self.recs, i);
        }
        let pre = if i > ci + 1 {
            let mut out = Vec::new();
            record::push_shifted(&mut out, self.data, &self.recs[ci + 1..i], -(self.recs[ci].level as i32));
            out
        } else {
            Vec::new()
        };
        let table_rec = if i < ce { self.body(i).to_vec() } else { Vec::new() };
        let mut c = Cur::new(&table_rec);
        let props = c.u32();
        let rows = c.u16().max(1);
        let cols = c.u16().max(1);
        let spacing = c.i16() as HwpUnit;
        let in_margin = Margins { left: c.i16() as _, right: c.i16() as _, top: c.i16() as _, bottom: c.i16() as _ };
        c.bytes(rows as usize * 2);
        let border_fill = c.u16();
        let mut table = Table {
            rows,
            cols,
            cells: Vec::new(),
            spacing,
            border_fill,
            in_margin,
            out_margin: common.margin,
            split: codes::table_split(props & 3),
            repeat_header: props & 4 != 0,
            place: common.placement(),
        };
        i += 1;
        let mut cells = Vec::new();
        while i < ce {
            let r = &self.recs[i];
            if !(r.tag == record::LIST_HEADER && r.level == level) {
                i = subtree_end(self.recs, i);
                continue;
            }
            let list = self.body(i).to_vec();
            let mut c = Cur::new(&list);
            let n = c.u16() as usize;
            c.u16();
            let lprops = c.u32();
            let col = c.u16();
            let row = c.u16();
            let col_span = c.u16().max(1);
            let row_span = c.u16().max(1);
            let width = c.u32() as HwpUnit;
            let height = c.u32() as HwpUnit;
            let margin = Margins { left: c.i16() as _, right: c.i16() as _, top: c.i16() as _, bottom: c.i16() as _ };
            let cell_bf = c.u16();
            i += 1;
            let paras = self.read_paras(&mut i, ce, level, n.max(1));
            let ids: Vec<ParaId> = paras.iter().map(Paragraph::id).collect();
            let story = self.add_story(paras);
            table.cells.push(Cell {
                row: row.min(9999),
                col: col.min(9999),
                row_span: row_span.min(9999),
                col_span: col_span.min(9999),
                width,
                height,
                margin,
                has_margin: margin != in_margin,
                border_fill: cell_bf,
                valign: codes::cell_align((lprops >> 5) & 3),
                header: codes::CELL_HEADER_BIT.is_some_and(|b| lprops & (1 << b) != 0),
                story,
            });
            cells.push((list, ids));
        }
        for c in &table.cells {
            table.rows = table.rows.max(c.row + c.row_span);
            table.cols = table.cols.max(c.col + c.col_span);
        }
        let mut pairs: Vec<_> = std::mem::take(&mut table.cells).into_iter().zip(cells).collect();
        pairs.sort_by_key(|(c, _)| (c.row, c.col));
        let (sorted, cells): (Vec<Cell>, Vec<_>) = pairs.into_iter().unzip();
        table.cells = sorted;
        let inline_size = common.inline_size();
        let raw = HwpRaw {
            text,
            recs,
            kind: ObjectKind::Table,
            story: None,
            table: Some(TableRaw { table: table.clone(), pre, table_rec, cells }),
            picture: None,
            drawing: None,
            equation: None,
            ole: None,
            caption: None,
        };
        let model = cap.as_ref().map(|c| Box::new(c.0));
        let raw = HwpRaw { caption: cap, ..raw };
        Arc::new(Object { inline_size, table: Some(Box::new(table)), caption: model, raw: Arc::new(raw), ..Object::new(ObjectKind::Table) })
    }

    fn read_ole(&self, k: usize, common: &Common) -> Option<firefly_model::Ole> {
        let level = self.recs[k].level + 1;
        let o = (k + 1..subtree_end(self.recs, k)).find(|&j| self.recs[j].tag == record::SHAPE_OLE && self.recs[j].level == level)?;
        let mut c = Cur::new(self.body(o));
        let props = c.u32();
        let extent = (c.i32(), c.i32());
        let bin = c.u16();
        let (color, width, line) = (codes::color(c.u32()).unwrap_or(Color::BLACK), c.i32(), c.u32());
        let border = firefly_model::OleBorder { color, width, shape: codes::border_shape((line & 0x3F) as u8), rest: line & !0x3F };
        let inst = c.u32();
        let (aspect, moniker, baseline, kind) = firefly_model::Ole::from_hwp_props(props);
        Some(firefly_model::Ole {
            bin: bin.to_string(),
            width: common.width,
            height: common.height,
            head: shape_head(self.body(k)),
            extent,
            aspect,
            kind,
            moniker,
            baseline,
            border,
            inst,
            out_margin: common.margin,
            place: common.placement(),
        })
    }

    fn read_gso(&mut self, ci: usize, ce: usize, text: Vec<u16>, recs: Vec<u8>) -> Arc<Object> {
        let common = read_common(self.body(ci));
        let inline_size = common.inline_size();
        let cap = self.read_caption(ci, ce);
        let caption = cap.as_ref().map(|c| Box::new(c.0));
        let level = self.recs[ci].level + 1;
        let comp = (ci + 1..ce).find(|&k| self.recs[k].tag == record::SHAPE_COMPONENT && self.recs[k].level == level);
        let is_pic = comp.is_some_and(|k| Cur::new(self.body(k)).u32() == PIC);
        let pic_rec = comp
            .filter(|_| is_pic)
            .and_then(|k| (k + 1..subtree_end(self.recs, k)).find(|&j| self.recs[j].tag == record::SHAPE_PICTURE));
        let mut raw = HwpRaw { text, recs, kind: ObjectKind::Drawing, story: None, table: None, picture: None, drawing: None, equation: None, ole: None, caption: cap };
        if let Some(ole) = comp.filter(|&k| Cur::new(self.body(k)).u32() == OLE).and_then(|k| self.read_ole(k, &common)) {
            raw.ole = Some(ole.clone());
            return Arc::new(Object { inline_size, ole: Some(Box::new(ole)), caption, raw: Arc::new(raw), ..Object::new(ObjectKind::Drawing) });
        }
        let Some(pr) = pic_rec else {
            let kind = if is_pic { ObjectKind::Picture } else { ObjectKind::Drawing };
            raw.kind = kind;
            let (mut shapes, mut texts) = (Vec::new(), Vec::new());
            self.shadow = None;
            if let Some(k) = comp.filter(|_| !is_pic) {
                self.read_shape(k, &mut shapes, &mut texts, 0);
            }
            let drawing = (!shapes.is_empty()).then(|| Drawing {
                place: common.placement(),
                width: common.width,
                height: common.height,
                out_margin: common.margin,
                shapes,
                shadow: self.shadow.take(),
            });
            if let Some(d) = &drawing {
                raw.drawing = Some((d.clone(), texts));
            }
            let drawing = drawing.map(Box::new);
            return Arc::new(Object { inline_size, drawing, caption, raw: Arc::new(raw), ..Object::new(kind) });
        };
        let b = self.body(pr);
        let mut c = Cur::new(b);
        c.bytes(12 + 32);
        let clip = [c.i32(), c.i32(), c.i32(), c.i32()];
        c.bytes(8);
        let (bright, contrast, fx) = (c.u8() as i8, c.u8() as i8, c.u8());
        let bin = c.u16();
        let mut look = firefly_model::PicLook {
            bright: bright.clamp(-100, 100),
            contrast: contrast.clamp(-100, 100),
            effect: match fx {
                1 => firefly_model::PicEffect::Gray,
                2 => firefly_model::PicEffect::BlackWhite,
                _ => firefly_model::PicEffect::Real,
            },
            ..Default::default()
        };
        if let Some(k) = comp {
            let body = self.body(k);
            let mut s = Cur::new(body);
            s.u32();
            if body.len() >= 8 && body[4..8] == body[0..4] {
                s.u32();
            }
            s.bytes(4 + 4 + 2 + 2 + 8 + 8);
            let flip = s.u32();
            let angle = s.u16();
            look.flip_h = flip & 1 != 0;
            look.flip_v = flip & 2 != 0;
            look.rotation = i32::from(angle) % 360;
        }
        c.bytes(1 + 4);
        let effect = c.u32();
        let dim = if effect == 0 && b.len() >= 90 {
            let mut d = Cur::new(&b[82..90]);
            (d.i32(), d.i32())
        } else {
            (clip[2] - clip[0], clip[3] - clip[1])
        };
        let pic = Picture {
            bin: bin.to_string(),
            width: common.width,
            height: common.height,
            dim,
            clip,
            out_margin: common.margin,
            place: common.placement(),
            look,
        };
        raw.kind = ObjectKind::Picture;
        raw.picture = Some(pic.clone());
        Arc::new(Object { inline_size, picture: Some(Box::new(pic)), caption, raw: Arc::new(raw), ..Object::new(ObjectKind::Picture) })
    }

    fn read_shape(&mut self, k: usize, out: &mut Vec<Shape>, texts: &mut Vec<(StoryId, Vec<ParaId>)>, depth: usize) {
        let (recs, data) = (self.recs, self.data);
        let body = &data[recs[k].body.clone()];
        let mut c = Cur::new(body);
        let id = c.u32();
        if body.len() >= 8 && body[4..8] == body[0..4] {
            c.u32();
        }
        c.bytes(4 + 4 + 2 + 2);
        let org = (c.u32() as f32, c.u32() as f32);
        let cur = (c.u32() as f32, c.u32() as f32);
        c.bytes(4 + 2 + 4 + 4);
        let pairs = c.u16() as usize;
        let scale = Affine {
            a: if org.0 > 0.0 { cur.0 / org.0 } else { 1.0 },
            d: if org.1 > 0.0 { cur.1 / org.1 } else { 1.0 },
            ..Affine::IDENTITY
        };
        let m = if pairs <= 32 && c.left() >= 48 * (1 + 2 * pairs) {
            let mut matrix = || Affine::from_hwpx([(); 6].map(|_| c.f64() as f32));
            let mut m = matrix();
            for _ in 0..2 * pairs {
                m = m.mul(matrix());
            }
            m
        } else {
            scale
        };
        let m = if [m.a, m.b, m.c, m.d, m.e, m.f].iter().all(|v| v.is_finite()) { m } else { scale };
        let (stroke, fill) = if id == CON || c.left() < 13 {
            (None, Fill::None)
        } else {
            let (color, width, props) = (c.u32(), c.i32(), c.u32());
            c.u8();
            let (head, tail) = codes::arrows(props);
            let stroke = codes::border_shape((props & 0x3F) as u8).map(|shape| Stroke {
                color: codes::color(color).unwrap_or(Color::BLACK),
                width: width.max(0) as f32,
                shape,
                head,
                tail,
            });
            let fill_kind = Cur::new(&c.b[c.i.min(c.b.len())..]).u32();
            let (fill, known) = shape_fill(&mut c);
            if depth == 0 && known {
                let extra = c.u32() as usize;
                c.bytes(extra.min(c.left()));
                if fill_kind != 0 {
                    c.u8();
                }
                let (kind, color, dx, dy) = (c.u32(), c.u32(), c.i32(), c.i32());
                if kind != 0 && kind < 16 {
                    self.shadow = Some(firefly_model::DrawShadow {
                        color: codes::color(color).unwrap_or(Color::rgb(0xB2, 0xB2, 0xB2)),
                        dx: dx as f32,
                        dy: dy as f32,
                    });
                }
            }
            (stroke, fill)
        };

        let (ow, oh) = if org.0 > 0.0 && org.1 > 0.0 { org } else { cur };
        let level = recs[k].level + 1;
        let end = subtree_end(recs, k);
        let (mut geom, mut text, mut nested) = (None, None, Vec::new());
        let mut i = k + 1;
        while i < end {
            let r = &recs[i];
            if r.level != level {
                i += 1;
                continue;
            }
            let b = &data[r.body.clone()];
            match r.tag {
                record::LIST_HEADER => {
                    let mut l = Cur::new(b);
                    let n = l.u16() as usize;
                    l.u16();
                    let props = l.u32();
                    let margin = [(); 4].map(|_| l.i16() as HwpUnit);
                    i += 1;
                    let paras = self.read_paras(&mut i, end, level, n.max(1));
                    let ids: Vec<ParaId> = paras.iter().map(Paragraph::id).collect();
                    let story = self.add_story(paras);
                    texts.push((story, ids));
                    text = Some(ShapeText { story, margin, valign: codes::cell_align((props >> 5) & 3) });
                    continue;
                }
                record::SHAPE_COMPONENT if depth < 16 => self.read_shape(i, &mut nested, texts, depth + 1),
                tag if geom.is_none() => geom = shape_geom(tag, b, (ow, oh), &m),
                _ => {}
            }
            i = subtree_end(recs, i);
        }
        if let Some(geom) = geom {
            let closed = geom.is_closed();
            out.push(Shape { geom, fill: if closed { fill } else { Fill::None }, stroke, text });
        }
        out.append(&mut nested);
    }
}

fn shape_geom(tag: u16, b: &[u8], (ow, oh): (f32, f32), m: &Affine) -> Option<Geom> {
    let mut c = Cur::new(b);
    let pt = |c: &mut Cur| (c.i32() as f32, c.i32() as f32);
    match tag {
        record::SHAPE_RECT => {
            let round = c.u8().min(50);
            let q = if b.len() >= 33 { [(); 4].map(|_| pt(&mut c)) } else { [(0.0, 0.0), (ow, 0.0), (ow, oh), (0.0, oh)] };
            Some(Geom::Rect { pts: q.map(|v| m.apply(v)), round })
        }
        record::SHAPE_ELLIPSE => {
            c.u32();
            let (c0, a1, a2) = (pt(&mut c), pt(&mut c), pt(&mut c));
            let (c0, v1, v2) = if b.len() >= 28 {
                (c0, (a1.0 - c0.0, a1.1 - c0.1), (a2.0 - c0.0, a2.1 - c0.1))
            } else {
                ((ow / 2.0, oh / 2.0), (ow / 2.0, 0.0), (0.0, oh / 2.0))
            };
            Some(Geom::Ellipse { center: m.apply(c0), ax1: m.apply_vec(v1), ax2: m.apply_vec(v2) })
        }
        record::SHAPE_ARC if b.len() >= 25 => {
            let close = if (b.len() - 1) % 4 == 0 { c.u8() } else { c.u32() as u8 };
            let (c0, a1, a2) = (pt(&mut c), pt(&mut c), pt(&mut c));
            Some(Geom::Arc {
                center: m.apply(c0),
                ax1: m.apply_vec((a1.0 - c0.0, a1.1 - c0.1)),
                ax2: m.apply_vec((a2.0 - c0.0, a2.1 - c0.1)),
                close: close.min(2),
            })
        }
        record::SHAPE_LINE => {
            let (a, z) = if b.len() >= 16 { (pt(&mut c), pt(&mut c)) } else { ((0.0, 0.0), (ow, oh)) };
            Some(Geom::Line(vec![m.apply(a), m.apply(z)]))
        }
        record::SHAPE_POLYGON | record::SHAPE_CURVE => {
            let pts = shape_points(b, tag == record::SHAPE_POLYGON, (ow, oh));
            let pts: Vec<(f32, f32)> = pts.into_iter().map(|v| m.apply(v)).collect();
            let n = pts.len();
            let at = 4 + 8 * n;
            let exact = b.len() >= 4 && i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize == n;
            let curved: Vec<bool> = match b.get(at..at + n.saturating_sub(1)) {
                Some(kinds) if exact && tag == record::SHAPE_CURVE => kinds.iter().map(|&k| k == 1).collect(),
                _ => Vec::new(),
            };
            match (tag, n) {
                (record::SHAPE_POLYGON, 3..) => Some(Geom::Polygon(pts)),
                (_, 2..) if curved.iter().any(|&c| c) => Some(Geom::Curve { pts, curved }),
                (_, 2..) => Some(Geom::Line(pts)),
                _ => None,
            }
        }
        _ => None,
    }
}

fn shape_points(b: &[u8], exact: bool, (ow, oh): (f32, f32)) -> Vec<(f32, f32)> {
    let read = |size: usize| -> Option<Vec<i32>> {
        let mut c = Cur::new(b);
        let n = if size == 4 { c.i32() as i64 } else { c.i16() as i64 };
        if !(2..=100_000).contains(&n) || size + n as usize * 8 > b.len() {
            return None;
        }
        Some((0..2 * n).map(|_| c.i32()).collect())
    };
    let tol = (ow.max(oh) * 0.05).max(100.0);
    let fits = |p: &[(f32, f32)]| p.iter().all(|&(x, y)| x >= -tol && x <= ow + tol && y >= -tol && y <= oh + tol);
    let as_pairs = |v: &[i32]| -> Vec<(f32, f32)> { v.chunks_exact(2).map(|q| (q[0] as f32, q[1] as f32)).collect() };
    if let Some(v) = read(4) {
        let pairs = as_pairs(&v);
        if fits(&pairs) {
            return pairs;
        }
    }
    let mut tries: Vec<(usize, Vec<i32>)> = [4usize, 2].into_iter().filter_map(|s| read(s).map(|v| (s, v))).collect();
    tries.sort_by_key(|(s, v)| !(exact && s + v.len() * 4 == b.len()));
    let mut fallback = None;
    for (_, v) in tries {
        let n = v.len() / 2;
        let pairs: Vec<(f32, f32)> = (0..n).map(|k| (v[2 * k] as f32, v[2 * k + 1] as f32)).collect();
        let split: Vec<(f32, f32)> = (0..n).map(|k| (v[k] as f32, v[n + k] as f32)).collect();
        if fits(&split) && !fits(&pairs) {
            return split;
        }
        if fits(&pairs) {
            return pairs;
        }
        fallback.get_or_insert(pairs);
    }
    fallback.unwrap_or_default()
}

fn shape_fill(c: &mut Cur) -> (Fill, bool) {
    let kind = c.u32();
    let mut fill = Fill::None;
    if kind & 1 != 0 {
        let bg = c.u32();
        c.u32();
        c.i32();
        if let Some(col) = codes::color(bg) {
            fill = Fill::Solid(col);
        }
    }
    if kind & 4 != 0 {
        match shape_gradient(c) {
            Some(g) => fill = g,
            None => return (fill, false),
        }
    }
    (fill, kind & 2 == 0)
}

fn shape_gradient(c: &mut Cur) -> Option<Fill> {
    let _kind = c.u8();
    let angle = c.i32();
    for _ in 0..3 {
        c.u32();
    }
    let n = c.u32();
    if !(1..=64).contains(&n) {
        return None;
    }
    let n = n as usize;
    if n > 2 {
        c.bytes(4 * n);
    }
    if c.left() < 4 * n {
        return None;
    }
    let colors: Vec<Option<Color>> = (0..n).map(|_| codes::color(c.u32())).collect();
    let from = colors[0]?;
    let to = colors[n - 1]?;
    Some(Fill::Gradient { from, to, angle: angle as f32 })
}

pub(crate) fn shape_head(b: &[u8]) -> firefly_model::ShapeHead {
    let mut c = Cur::new(b);
    c.u32();
    if b.len() >= 8 && b[4..8] == b[0..4] {
        c.u32();
    }
    let offset = (c.i32(), c.i32());
    c.bytes(4);
    let org = (c.u32() as HwpUnit, c.u32() as HwpUnit);
    let cur = (c.u32() as HwpUnit, c.u32() as HwpUnit);
    let flip = c.u32();
    let angle = i32::from(c.u16()) % 360;
    let center = (c.i32(), c.i32());
    let pairs = (c.u16() as usize).min(16);
    let mut matrices = Vec::with_capacity(1 + 2 * pairs);
    for _ in 0..1 + 2 * pairs {
        if c.left() < 48 {
            break;
        }
        matrices.push([c.f64(), c.f64(), c.f64(), c.f64(), c.f64(), c.f64()]);
    }
    firefly_model::ShapeHead { offset, org, cur, flip_h: flip & 1 != 0, flip_v: flip & 2 != 0, angle, center, matrices }
}
