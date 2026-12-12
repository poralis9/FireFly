use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use firefly_model::{
    Affine, Border, BorderFill, Bullet, Cell, ColSizes, ColumnDef, TabDef, TabKind, TabStop, CellAlign, CharShape, Color, Document, Drawing, Equation, Fill, FontFace, Geom, HeadGap,
    Heading, HwpUnit, Field, Lang, Margins, NoteDef, NumFormat, NumStyle, Numbering, OBJECT_CHAR, Object, ObjectKind, PageDef, PageMargin, PageNumber, ParaHead,
    ParaId, ParaShape, Paragraph, Picture, Placement, Script, Section, Shadow, Shape, ShapeText, Source, Story, StoryId, Strikeout, Stroke, Style,
    StyleKind, Table, Underline, BinItem,
};

use crate::codes::{self, LANG_ATTRS, LANGS};
use crate::xml::{Event, Parser, Tag, local};
use crate::{CaptionRaw, DrawRaw, Error, HeaderSource, HwpxSource, ListSpot, ParaSource, SectionSource, TableRaw, XmlRaw, zip};

fn format_err(s: impl Into<String>) -> Error {
    Error::Format(s.into())
}

pub fn read(bytes: &[u8]) -> Result<Document, Error> {
    let mut entries = zip::read(bytes).map_err(Error::Format)?;
    let find = |entries: &[zip::Entry], name: &str| entries.iter().position(|e| e.name == name);
    if let Some(i) = find(&entries, "mimetype") {
        if !entries[i].data.starts_with(b"application/hwp") {
            return Err(format_err("HWPX 파일이 아닙니다 (mimetype)"));
        }
    }
    let (header_path, section_paths, bins) = package_parts(&entries);
    let text_of = |entries: &mut [zip::Entry], path: &str| -> Result<String, Error> {
        let i = find(entries, path).ok_or_else(|| format_err(format!("{path}가 없습니다")))?;
        let data = std::mem::take(&mut entries[i].data);
        String::from_utf8(data).map_err(|_| format_err(format!("{path}가 UTF-8이 아닙니다")))
    };

    let mut doc = Document::new();
    doc.fonts = Default::default();
    doc.char_shapes.clear();
    doc.para_shapes.clear();
    doc.styles.clear();
    doc.border_fills.clear();
    doc.numberings.clear();
    doc.bullets.clear();
    doc.sections.clear();

    let header_text = text_of(&mut entries, &header_path)?;
    let header = read_header(header_path, header_text, &mut doc)?;
    if doc.char_shapes.is_empty() {
        doc.char_shapes.push(CharShape::default());
    }
    if doc.para_shapes.is_empty() {
        doc.para_shapes.push(ParaShape::default());
    }
    if doc.styles.is_empty() {
        doc.styles.push(Document::new().styles.remove(0));
    }

    let mut sections = Vec::with_capacity(section_paths.len());
    for path in section_paths {
        let text = text_of(&mut entries, &path)?;
        let (mut sec, src) = read_section(path, text, &mut doc.stories)?;
        sec.origin = Some(doc.sections.len());
        doc.sections.push(sec);
        sections.push(src);
    }
    if doc.sections.is_empty() {
        return Err(format_err("구역(section)이 없습니다"));
    }
    if let Some(id) = sections.first().and_then(|s| outline_ref(&s.sec_pr)) {
        doc.outline = id;
    }
    for (id, path, media_type) in bins {
        if let Some(e) = entries.iter().find(|e| e.name == path) {
            doc.bin_data.push(BinItem { id, path, media_type, data: Arc::from(e.data.as_slice()) });
        }
    }
    doc.source = Some(Source(Arc::new(HwpxSource { entries, header, sections })));
    Ok(doc)
}

fn outline_ref(sec_pr: &str) -> Option<u16> {
    let tag = &sec_pr[..sec_pr.find('>')?];
    let at = tag.find("outlineShapeIDRef=")? + "outlineShapeIDRef=".len();
    let rest = tag[at..].strip_prefix(['"', '\''])?;
    rest[..rest.find(['"', '\''])?].parse().ok()
}

fn package_parts(entries: &[zip::Entry]) -> (String, Vec<String>, Vec<(String, String, String)>) {
    let text = |name: &str| entries.iter().find(|e| e.name == name).and_then(|e| std::str::from_utf8(&e.data).ok());
    let mut hpf_path = "Contents/content.hpf".to_string();
    if let Some(c) = text("META-INF/container.xml") {
        let mut p = Parser::new(c);
        while let Ok(ev) = p.next() {
            match ev {
                Event::Start(t) if t.local() == "rootfile" => {
                    if let Some(fp) = t.get("full-path").filter(|v| v.ends_with(".hpf")) {
                        hpf_path = fp.into_owned();
                        break;
                    }
                }
                Event::Eof => break,
                _ => {}
            }
        }
    }
    let mut items: HashMap<String, String> = HashMap::new();
    let mut spine: Vec<String> = Vec::new();
    let mut bins = Vec::new();
    if let Some(c) = text(&hpf_path) {
        let mut p = Parser::new(c);
        while let Ok(ev) = p.next() {
            match ev {
                Event::Start(t) if t.local() == "item" => {
                    if let (Some(id), Some(href)) = (t.get("id"), t.get("href")) {
                        if href.starts_with("BinData/") {
                            let media = t.get("media-type").unwrap_or_default().into_owned();
                            bins.push((id.to_string(), href.to_string(), media));
                        }
                        items.insert(id.into_owned(), href.into_owned());
                    }
                }
                Event::Start(t) if t.local() == "itemref" => {
                    if let Some(id) = t.get("idref") {
                        spine.push(id.into_owned());
                    }
                }
                Event::Eof => break,
                _ => {}
            }
        }
    }
    let is_section = |href: &str| href.rsplit('/').next().is_some_and(|n| n.starts_with("section"));
    let header = items
        .get("header")
        .cloned()
        .or_else(|| items.values().find(|h| h.ends_with("header.xml")).cloned())
        .unwrap_or_else(|| "Contents/header.xml".into());
    let mut sections: Vec<String> =
        spine.iter().filter_map(|id| items.get(id)).filter(|h| is_section(h)).cloned().collect();
    if sections.is_empty() {
        let mut found: Vec<(u32, String)> = entries
            .iter()
            .filter_map(|e| {
                let n = e.name.strip_prefix("Contents/section")?.strip_suffix(".xml")?;
                Some((n.parse().ok()?, e.name.clone()))
            })
            .collect();
        found.sort();
        sections = found.into_iter().map(|(_, n)| n).collect();
    }
    (header, sections, bins)
}

fn attr_value_span(text: &str, t: &Tag, key: &str) -> Option<Range<usize>> {
    let tag = &text[t.start..t.end];
    let pat = format!(" {key}=");
    let at = tag.find(&pat)? + pat.len();
    let q = tag[at..].chars().next()?;
    let close = tag[at + 1..].find(q)?;
    Some(t.start + at + 1..t.start + at + 1 + close)
}

fn read_header(path: String, text: String, doc: &mut Document) -> Result<HeaderSource, Error> {
    let mut fontfaces: [Option<ListSpot>; 7] = Default::default();
    let mut char_props = None;
    let mut para_props = None;
    let mut border_props = None;
    let (mut tab_props, mut num_props) = (None, None);
    let mut border_fills = 0;
    let mut open_font: Option<(usize, Option<Range<usize>>)> = None;
    let mut open_list: Option<(&'static str, Option<Range<usize>>)> = None;

    let mut p = Parser::new(&text);
    loop {
        let before = p.pos();
        match p.next()? {
            Event::Start(t) => match t.local() {
                "fontface" => {
                    let lang = t.get("lang").and_then(|l| LANGS.iter().position(|n| *n == l));
                    open_font = match lang {
                        Some(l) if !t.empty => Some((l, attr_value_span(&text, &t, "fontCnt"))),
                        _ => None,
                    };
                }
                "font" => {
                    if let Some((l, _)) = open_font {
                        let name = t.get("face").unwrap_or_default().into_owned();
                        doc.fonts[l].push(FontFace { name });
                    }
                    p.skip(&t)?;
                }
                "borderFill" => {
                    border_fills += 1;
                    let id = t.int_or("id", border_fills as i64).clamp(1, 60000) as usize;
                    let bf = read_border_fill(&mut p, &t)?;
                    if doc.border_fills.len() < id {
                        doc.border_fills.resize(id, BorderFill::EMPTY);
                    }
                    doc.border_fills[id - 1] = bf;
                }
                "charProperties" | "paraProperties" | "borderFills" | "tabProperties" | "numberings" if !t.empty => {
                    let name = match t.local() {
                        "charProperties" => "char",
                        "paraProperties" => "para",
                        "tabProperties" => "tab",
                        "numberings" => "num",
                        _ => "border",
                    };
                    open_list = Some((name, attr_value_span(&text, &t, "itemCnt")));
                }
                "tabPr" => doc.tab_defs.push(read_tab_pr(&mut p, &t)?),
                "numbering" => {
                    let (id, def) = read_numbering(&mut p, &t)?;
                    put_def(&mut doc.numberings, id, def, || Numbering { start: 0, levels: Vec::new() });
                }
                "bullet" => {
                    let (id, def) = read_bullet(&mut p, &t)?;
                    put_def(&mut doc.bullets, id, def, || Bullet { head: ParaHead::new(NumFormat::Symbol, ""), checked: None });
                }
                "charPr" => doc.char_shapes.push(read_char_pr(&mut p, &t)?),
                "paraPr" => doc.para_shapes.push(read_para_pr(&mut p, &t)?),
                "style" => {
                    doc.styles.push(Style {
                        name: t.get("name").unwrap_or_default().into_owned(),
                        eng_name: t.get("engName").unwrap_or_default().into_owned(),
                        kind: if t.get("type").as_deref() == Some("CHAR") { StyleKind::Char } else { StyleKind::Para },
                        para_shape: t.int_or("paraPrIDRef", 0) as u16,
                        char_shape: t.int_or("charPrIDRef", 0) as u16,
                        next_style: t.int_or("nextStyleIDRef", 0) as u16,
                    });
                    p.skip(&t)?;
                }
                _ => {}
            },
            Event::End(name) => match local(name) {
                "fontface" => {
                    if let Some((l, count)) = open_font.take() {
                        fontfaces[l] = Some(ListSpot { count, insert_at: before, orig: doc.fonts[l].len() });
                    }
                }
                "charProperties" | "paraProperties" | "borderFills" | "tabProperties" | "numberings" => {
                    if let Some((which, count)) = open_list.take() {
                        match which {
                            "tab" => tab_props = Some(ListSpot { count, insert_at: before, orig: doc.tab_defs.len() }),
                            "num" => num_props = Some(ListSpot { count, insert_at: before, orig: doc.numberings.len() }),
                            "char" => {
                                char_props = Some(ListSpot { count, insert_at: before, orig: doc.char_shapes.len() })
                            }
                            "para" => {
                                para_props = Some(ListSpot { count, insert_at: before, orig: doc.para_shapes.len() })
                            }
                            _ => {
                                border_props =
                                    Some(ListSpot { count, insert_at: before, orig: doc.border_fills.len() })
                            }
                        }
                    }
                }
                _ => {}
            },
            Event::Text(_) => {}
            Event::Eof => break,
        }
    }
    let (tab_count, num_count) = (doc.tab_defs.len(), doc.numberings.len());
    Ok(HeaderSource { path, text, fontfaces, char_props, para_props, border_props, border_fills, tab_props, num_props, tab_count, num_count })
}

fn put_def<T>(list: &mut Vec<T>, id: usize, def: T, empty: impl Fn() -> T) {
    let id = id.clamp(1, 4096);
    while list.len() < id {
        list.push(empty());
    }
    list[id - 1] = def;
}

fn read_para_head<'a>(p: &mut Parser<'a>, c: &Tag<'a>) -> Result<(usize, ParaHead), Error> {
    let mut text = String::new();
    if c.empty {
        p.skip(c)?;
    } else {
        loop {
            match p.next()? {
                Event::Text(s) => text.push_str(&s),
                Event::Start(x) => {
                    p.skip(&x)?;
                }
                Event::End(_) => break,
                Event::Eof => return Err(format_err("paraHead가 닫히지 않았습니다")),
            }
        }
    }
    let offset = c.int_or("textOffset", 50) as i32;
    let head = ParaHead {
        start: c.int_or("start", 1).clamp(0, 65535) as u32,
        align: codes::align(&c.get("align").unwrap_or_default()),
        inst_width: c.flag("useInstWidth"),
        auto_indent: c.flag("autoIndent"),
        width_adjust: c.int_or("widthAdjust", 0) as HwpUnit,
        gap: if c.get("textOffsetType").as_deref() == Some("HWPUNIT") { HeadGap::Unit(offset) } else { HeadGap::Percent(offset) },
        format: codes::num_format(&c.get("numFormat").unwrap_or_default()),
        char_shape: c.int("charPrIDRef").filter(|&v| (0..=u16::MAX as i64).contains(&v)).map(|v| v as u16),
        checkable: c.flag("checkable"),
        text,
    };
    Ok((c.int_or("level", 1).clamp(1, 10) as usize, head))
}

fn read_numbering<'a>(p: &mut Parser<'a>, t: &Tag<'a>) -> Result<(usize, Numbering), Error> {
    let mut levels: Vec<ParaHead> = Vec::new();
    for_children(p, t, |p, c| {
        if c.local() == "paraHead" {
            let (level, head) = read_para_head(p, c)?;
            while levels.len() < level {
                levels.push(ParaHead::new(NumFormat::Digit, ""));
            }
            levels[level - 1] = head;
        }
        Ok(())
    })?;
    Ok((t.int_or("id", 1).max(1) as usize, Numbering { start: t.int_or("start", 0).max(0) as u32, levels }))
}

fn read_bullet<'a>(p: &mut Parser<'a>, t: &Tag<'a>) -> Result<(usize, Bullet), Error> {
    let mut head = ParaHead::new(NumFormat::Symbol, "");
    for_children(p, t, |p, c| {
        if c.local() == "paraHead" {
            head = read_para_head(p, c)?.1;
        }
        Ok(())
    })?;
    let ch = if t.flag("useImage") { None } else { t.get("char").and_then(|v| v.chars().next()) };
    head.format = NumFormat::Symbol;
    head.text = ch.unwrap_or('●').to_string();
    Ok((t.int_or("id", 1).max(1) as usize, Bullet { head, checked: one_char(t, "checkedChar") }))
}

fn read_border_fill<'a>(p: &mut Parser<'a>, t: &Tag<'a>) -> Result<BorderFill, Error> {
    let mut bf = BorderFill::EMPTY;
    let border = |c: &Tag| Border {
        shape: codes::border_shape(&c.get("type").unwrap_or_default()),
        width: c.get("width").and_then(|w| codes::line_width(&w)).unwrap_or(34),
        color: c.get("color").and_then(|v| codes::color(&v)).unwrap_or(firefly_model::Color::BLACK),
    };
    for_children(p, t, |p, c| {
        match c.local() {
            "leftBorder" => bf.left = border(c),
            "rightBorder" => bf.right = border(c),
            "topBorder" => bf.top = border(c),
            "bottomBorder" => bf.bottom = border(c),
            "fillBrush" => for_children(p, c, |p, b| {
                match b.local() {
                    "winBrush" => bf.fill = b.get("faceColor").and_then(|v| codes::color(&v)),
                    "gradation" => for_children(p, b, |_, g| {
                        if g.local() == "color" && bf.fill.is_none() {
                            bf.fill = g.get("value").and_then(|v| codes::color(&v));
                        }
                        Ok(())
                    })?,
                    _ => {}
                }
                Ok(())
            })?,
            _ => {}
        }
        Ok(())
    })?;
    Ok(bf)
}

fn lang_values(t: &Tag, default: i64) -> [i64; Lang::COUNT] {
    std::array::from_fn(|i| t.int_or(LANG_ATTRS[i], default))
}

fn for_children<'a>(
    p: &mut Parser<'a>,
    t: &Tag<'a>,
    mut f: impl FnMut(&mut Parser<'a>, &Tag<'a>) -> Result<(), Error>,
) -> Result<(), Error> {
    if t.empty {
        p.skip(t)?;
        return Ok(());
    }
    loop {
        match p.next()? {
            Event::Start(c) => {
                let before = p.pos();
                f(p, &c)?;
                if p.pos() == before {
                    p.skip(&c)?;
                }
            }
            Event::End(_) => return Ok(()),
            Event::Text(_) => {}
            Event::Eof => return Err(format_err("요소가 닫히지 않았습니다")),
        }
    }
}

fn read_char_pr<'a>(p: &mut Parser<'a>, t: &Tag<'a>) -> Result<CharShape, Error> {
    let mut cs = CharShape {
        height: t.int_or("height", 1000) as i32,
        text_color: t.get("textColor").and_then(|v| codes::color(&v)).unwrap_or(Color::BLACK),
        shade_color: t.get("shadeColor").and_then(|v| codes::color(&v)),
        use_font_space: t.flag("useFontSpace"),
        use_kerning: t.flag("useKerning"),
        emphasis: t.get("symMark").map_or(0, |v| codes::index_of(&codes::EMPHASIS, &v)),
        border_fill: t.int_or("borderFillIDRef", 0) as u16,
        ..CharShape::default()
    };
    for_children(p, t, |_, c| {
        match c.local() {
            "fontRef" => cs.fonts = lang_values(c, 0).map(|v| v.clamp(0, u16::MAX as i64) as u16),
            "ratio" => cs.ratio = lang_values(c, 100).map(|v| v.clamp(1, 255) as u8),
            "spacing" => cs.spacing = lang_values(c, 0).map(|v| v.clamp(-128, 127) as i8),
            "relSz" => cs.rel_size = lang_values(c, 100).map(|v| v.clamp(1, 255) as u8),
            "offset" => cs.offset = lang_values(c, 0).map(|v| v.clamp(-128, 127) as i8),
            "bold" => cs.bold = true,
            "italic" => cs.italic = true,
            "underline" => {
                cs.underline = c.get("type").and_then(|v| codes::underline_pos(&v)).map(|pos| Underline {
                    pos,
                    shape: codes::line_shape(&c.get("shape").unwrap_or_default()),
                    color: c.get("color").and_then(|v| codes::color(&v)).unwrap_or(Color::BLACK),
                });
            }
            "strikeout" => {
                let shape = c.get("shape").unwrap_or_default();
                if shape != "NONE" && !shape.is_empty() {
                    cs.strikeout = Some(Strikeout {
                        shape: codes::line_shape(&shape),
                        color: c.get("color").and_then(|v| codes::color(&v)).unwrap_or(Color::BLACK),
                    });
                }
            }
            "outline" => cs.outline = codes::index_of(&codes::OUTLINES, &c.get("type").unwrap_or_default()),
            "shadow" => {
                let d = Shadow::default();
                cs.shadow = Shadow {
                    kind: codes::shadow_kind(&c.get("type").unwrap_or_default()),
                    color: c.get("color").and_then(|v| codes::color(&v)).unwrap_or(d.color),
                    x: c.int_or("offsetX", d.x as i64).clamp(-128, 127) as i8,
                    y: c.int_or("offsetY", d.y as i64).clamp(-128, 127) as i8,
                };
            }
            "emboss" => cs.emboss = true,
            "engrave" => cs.engrave = true,
            "supscript" => cs.script = Script::Super,
            "subscript" => cs.script = Script::Sub,
            _ => {}
        }
        Ok(())
    })?;
    Ok(cs)
}

type Measure = Option<(i32, bool)>;

#[derive(Default)]
struct MarginSet {
    v: [Measure; 5],
    line: Option<(String, i32, bool)>,
}

fn read_margin_set<'a>(p: &mut Parser<'a>, t: &Tag<'a>, set: &mut MarginSet) -> Result<(), Error> {
    for_children(p, t, |p, c| {
        match c.local() {
            "margin" => for_children(p, c, |_, m| {
                let i = match m.local() {
                    "intent" => 0,
                    "left" => 1,
                    "right" => 2,
                    "prev" => 3,
                    "next" => 4,
                    _ => return Ok(()),
                };
                let hwpunit = m.get("unit").is_none_or(|u| u == "HWPUNIT");
                set.v[i] = Some((m.int_or("value", 0) as i32, hwpunit));
                Ok(())
            })?,
            "lineSpacing" => {
                let hwpunit = c.get("unit").is_none_or(|u| u == "HWPUNIT");
                set.line =
                    Some((c.get("type").unwrap_or_default().into_owned(), c.int_or("value", 160) as i32, hwpunit));
            }
            _ => {}
        }
        Ok(())
    })
}

fn read_para_pr<'a>(p: &mut Parser<'a>, t: &Tag<'a>) -> Result<ParaShape, Error> {
    let mut ps = ParaShape {
        tab_def: t.int_or("tabPrIDRef", 0) as u16,
        condense: t.int_or("condense", 0).clamp(0, 255) as u8,
        font_line_height: t.flag("fontLineHeight"),
        snap_to_grid: t.get("snapToGrid").is_none_or(|v| v == "1" || v == "true"),
        suppress_line_numbers: t.flag("suppressLineNumbers"),
        checked: t.flag("checked"),
        ..ParaShape::default()
    };
    let mut case = MarginSet::default();
    let mut default = MarginSet::default();
    let mut plain = MarginSet::default();
    let mut plain_seen = false;
    for_children(p, t, |p, c| {
        match c.local() {
            "align" => {
                ps.align = codes::align(&c.get("horizontal").unwrap_or_default());
                ps.valign = codes::valign(&c.get("vertical").unwrap_or_default());
            }
            "heading" => {
                ps.heading = Heading {
                    kind: codes::heading_kind(&c.get("type").unwrap_or_default()),
                    id: c.int_or("idRef", 0) as u16,
                    level: c.int_or("level", 0).clamp(0, 255) as u8,
                };
            }
            "breakSetting" => {
                ps.latin_break = codes::latin_break(&c.get("breakLatinWord").unwrap_or_default());
                ps.non_latin_break = codes::non_latin_break(&c.get("breakNonLatinWord").unwrap_or_default());
                ps.widow_orphan = c.flag("widowOrphan");
                ps.keep_with_next = c.flag("keepWithNext");
                ps.keep_lines = c.flag("keepLines");
                ps.page_break_before = c.flag("pageBreakBefore");
                ps.line_wrap = codes::index_of(&codes::LINE_WRAPS, &c.get("lineWrap").unwrap_or_default());
            }
            "autoSpacing" => {
                ps.auto_space_eng = c.flag("eAsianEng");
                ps.auto_space_num = c.flag("eAsianNum");
            }
            "border" => {
                ps.border_fill = c.int_or("borderFillIDRef", 0) as u16;
                ps.border_offset = ["offsetLeft", "offsetRight", "offsetTop", "offsetBottom"]
                    .map(|k| c.int_or(k, 0) as HwpUnit);
                ps.border_connect = c.flag("connect");
                ps.border_ignore_margin = c.flag("ignoreMargin");
            }
            "switch" => for_children(p, c, |p, b| {
                match b.local() {
                    "case" if b.get("required-namespace").is_some_and(|ns| ns.contains("HwpUnitChar")) => {
                        read_margin_set(p, b, &mut case)?;
                    }
                    "default" => read_margin_set(p, b, &mut default)?,
                    _ => {}
                }
                Ok(())
            })?,
            "margin" | "lineSpacing" => {
                plain_seen = true;
                read_single(p, c, &mut plain)?;
            }
            _ => {}
        }
        Ok(())
    })?;
    let pick = |i: usize| -> HwpUnit {
        match (case.v[i], default.v[i], plain.v[i]) {
            (Some((v, true)), _, _) => v,
            (_, Some((v, _)), _) => v / 2,
            (_, _, Some((v, _))) if plain_seen => v / 2,
            _ => 0,
        }
    };
    ps.indent = pick(0);
    ps.margin_left = pick(1);
    ps.margin_right = pick(2);
    ps.space_before = pick(3);
    ps.space_after = pick(4);
    ps.line_spacing = match (&case.line, &default.line, &plain.line) {
        (Some((k, v, true)), _, _) => codes::line_spacing(k, *v),
        (_, Some((k, v, _)), _) | (_, _, Some((k, v, _))) => {
            if k == "PERCENT" { codes::line_spacing(k, *v) } else { codes::line_spacing(k, *v / 2) }
        }
        _ => ps.line_spacing,
    };
    Ok(ps)
}

fn read_single<'a>(p: &mut Parser<'a>, c: &Tag<'a>, set: &mut MarginSet) -> Result<(), Error> {
    if c.local() == "lineSpacing" {
        let hwpunit = c.get("unit").is_none_or(|u| u == "HWPUNIT");
        set.line = Some((c.get("type").unwrap_or_default().into_owned(), c.int_or("value", 160) as i32, hwpunit));
        p.skip(c)?;
        return Ok(());
    }
    for_children(p, c, |_, m| {
        let i = match m.local() {
            "intent" => 0,
            "left" => 1,
            "right" => 2,
            "prev" => 3,
            "next" => 4,
            _ => return Ok(()),
        };
        set.v[i] = Some((m.int_or("value", 0) as i32, true));
        Ok(())
    })
}

fn object_kind(name: &str) -> ObjectKind {
    match name {
        "tbl" => ObjectKind::Table,
        "pic" => ObjectKind::Picture,
        "equation" => ObjectKind::Equation,
        "rect" | "ellipse" | "arc" | "polygon" | "curve" | "connectLine" | "line" | "container" | "textart" | "ole"
        | "chart" | "compose" | "dutmal" => ObjectKind::Drawing,
        _ => ObjectKind::Control,
    }
}

fn scan_object<'a>(p: &mut Parser<'a>, t: &Tag<'a>) -> Result<(usize, Option<(HwpUnit, HwpUnit)>, String), Error> {
    let mut sz = None;
    let mut as_char = false;
    let mut out_margin = [0; 4];
    let mut first_child = String::new();
    if t.empty {
        return Ok((p.skip(t)?, None, first_child));
    }
    let mut depth = 0usize;
    loop {
        match p.next()? {
            Event::Start(c) => {
                if depth == 0 {
                    if first_child.is_empty() {
                        first_child = c.local().to_string();
                    }
                    match c.local() {
                        "sz" => sz = Some((c.int_or("width", 0) as HwpUnit, c.int_or("height", 0) as HwpUnit)),
                        "pos" => as_char = c.flag("treatAsChar"),
                        "outMargin" => out_margin = ["left", "right", "top", "bottom"].map(|k| c.int_or(k, 0) as HwpUnit),
                        _ => {}
                    }
                }
                depth += 1;
            }
            Event::End(_) if depth == 0 => break,
            Event::End(_) => depth -= 1,
            Event::Text(_) => {}
            Event::Eof => return Err(format_err("개체 요소가 닫히지 않았습니다")),
        }
    }
    let [l, r, top, b] = out_margin;
    let inline = sz.filter(|_| as_char).map(|(w, h)| (w + l + r, h + top + b));
    Ok((p.pos(), inline, first_child))
}

fn one_char(t: &Tag, key: &str) -> Option<char> {
    t.get(key).and_then(|v| v.chars().next())
}

fn num_style(t: &Tag) -> NumStyle {
    NumStyle {
        format: codes::num_format(&t.get("type").unwrap_or_default()),
        user: one_char(t, "userChar"),
        prefix: one_char(t, "prefixChar"),
        suffix: one_char(t, "suffixChar"),
        superscript: t.flag("supscript"),
    }
}

type SecDef = (PageDef, NoteDef, u32, firefly_model::SectionView);

fn read_sec_pr<'a>(p: &mut Parser<'a>, t: &Tag<'a>) -> Result<SecDef, Error> {
    let mut page = PageDef::a4();
    let mut notes = NoteDef::default();
    let mut start_page = 0;
    let mut view = firefly_model::SectionView::default();
    for_children(p, t, |p, c| {
        match c.local() {
            "startNum" => start_page = c.int_or("page", 0).max(0) as u32,
            "visibility" => {
                let on = |name: &str| c.int_or(name, 0) != 0;
                view = firefly_model::SectionView {
                    hide_first_header: on("hideFirstHeader"),
                    hide_first_footer: on("hideFirstFooter"),
                    hide_first_master: on("hideFirstMasterPage"),
                    hide_first_page_num: on("hideFirstPageNum"),
                    hide_empty_line: on("hideFirstEmptyLine"),
                };
            }
            "pagePr" => {
                page.width = c.int_or("width", page.width as i64) as HwpUnit;
                page.height = c.int_or("height", page.height as i64) as HwpUnit;
                page.landscape = c.get("landscape").as_deref() == Some("NARROWLY");
                for_children(p, c, |_, m| {
                    if m.local() == "margin" {
                        let g = |k: &str| m.int_or(k, 0) as HwpUnit;
                        page.margin = PageMargin {
                            left: g("left"),
                            right: g("right"),
                            top: g("top"),
                            bottom: g("bottom"),
                            header: g("header"),
                            footer: g("footer"),
                            gutter: g("gutter"),
                        };
                    }
                    Ok(())
                })?;
            }
            "footNotePr" => for_children(p, c, |_, n| {
                match n.local() {
                    "autoNumFormat" => notes.style = num_style(n),
                    "noteLine" => {
                        notes.line_length = n.int_or("length", -1) as HwpUnit;
                        if n.get("type").as_deref() == Some("NONE") {
                            notes.line_length = 0;
                        }
                        if let Some(w) = n.get("width").and_then(|w| codes::line_width(&w)) {
                            notes.line_width = w;
                        }
                    }
                    "noteSpacing" => {
                        notes.between = n.int_or("betweenNotes", notes.between as i64) as HwpUnit;
                        notes.below_line = n.int_or("belowLine", notes.below_line as i64) as HwpUnit;
                        notes.above_line = n.int_or("aboveLine", notes.above_line as i64) as HwpUnit;
                    }
                    "numbering" => {
                        notes.numbering = match n.get("type").as_deref() {
                            Some("ON_SECTION") => firefly_model::NoteNumbering::PerSection,
                            Some("ON_PAGE") => firefly_model::NoteNumbering::PerPage,
                            _ => firefly_model::NoteNumbering::Continuous,
                        };
                        notes.start = n.int_or("newNum", 1).clamp(1, u16::MAX as i64) as u32;
                    }
                    _ => {}
                }
                Ok(())
            })?,
            _ => {}
        }
        Ok(())
    })?;
    Ok((page, notes, start_page, view))
}

fn read_col_pr<'a>(p: &mut Parser<'a>, t: &Tag<'a>) -> Result<ColumnDef, Error> {
    let mut def = ColumnDef::even(t.int_or("colCount", 1).clamp(1, 255) as u8, t.int_or("sameGap", 0).max(0) as HwpUnit, false);
    let same = t.get("sameSz").is_none_or(|v| v == "1" || v == "true");
    let mut vals: Vec<u16> = Vec::new();
    for_children(p, t, |_, c| {
        match c.local() {
            "colLine" => def.line = c.get("type").is_some_and(|v| v != "NONE") && c.int_or("width", 1) != 0,
            "colSz" => {
                vals.push(c.int_or("width", 0).clamp(0, u16::MAX as i64) as u16);
                vals.push(c.int_or("gap", 0).clamp(0, u16::MAX as i64) as u16);
            }
            _ => {}
        }
        Ok(())
    })?;
    if !same {
        def.sizes = ColSizes::new(def.count as usize, &vals);
    }
    Ok(def)
}

fn read_section(path: String, text: String, stories: &mut Vec<Story>) -> Result<(Section, SectionSource), Error> {
    let mut paras = Vec::new();
    let mut extra = Vec::new();
    let mut r = SecReader {
        stories,
        metas: HashMap::new(),
        sec: None,
        head: String::new(),
        sec_pr: String::new(),
        col_pr: String::new(),
        columns: None,
        links: HashSet::new(),
    };
    let (prefix, suffix);
    {
        let mut p = Parser::new(&text);
        let root = loop {
            match p.next()? {
                Event::Start(t) => break t,
                Event::Eof => return Err(format_err(format!("{path}가 비어 있습니다"))),
                _ => {}
            }
        };
        prefix = 0..root.end;
        if root.empty {
            return Err(format_err(format!("{path}에 문단이 없습니다")));
        }
        loop {
            let before = p.pos();
            match p.next()? {
                Event::Start(t) if t.local() == "p" => {
                    let first = paras.is_empty();
                    paras.push(r.read_para(&mut p, &t, first)?);
                }
                Event::Start(t) => {
                    let end = p.skip(&t)?;
                    extra.push(t.start..end);
                }
                Event::End(_) => {
                    suffix = before..text.len();
                    break;
                }
                Event::Text(_) => {}
                Event::Eof => return Err(format_err(format!("{path}의 루트 요소가 닫히지 않았습니다"))),
            }
        }
    }
    if paras.is_empty() {
        paras.push(Paragraph::new(0, 0, 0));
    }
    let (mut page, notes, start_page, view) = r.sec.unwrap_or_else(|| (PageDef::a4(), NoteDef::default(), 0, Default::default()));
    page.columns = r.columns.unwrap_or_default();
    let sec = Section { page, notes, start_page, paras, origin: None, view };
    let src = SectionSource {
        path,
        text,
        prefix,
        suffix,
        extra,
        head: r.head,
        sec_pr: r.sec_pr,
        col_pr: r.col_pr,
        page,
        paras: r.metas,
    };
    Ok((sec, src))
}

fn margins(c: &Tag) -> Margins {
    Margins {
        left: c.int_or("left", 0) as HwpUnit,
        right: c.int_or("right", 0) as HwpUnit,
        top: c.int_or("top", 0) as HwpUnit,
        bottom: c.int_or("bottom", 0) as HwpUnit,
    }
}

fn read_pos(pl: &mut Placement, c: &Tag) {
    pl.inline = c.flag("treatAsChar");
    pl.vert_rel = codes::rel_to(&c.get("vertRelTo").unwrap_or_default());
    pl.horz_rel = codes::rel_to(&c.get("horzRelTo").unwrap_or_default());
    pl.vert_align = codes::side(&c.get("vertAlign").unwrap_or_default());
    pl.horz_align = codes::side(&c.get("horzAlign").unwrap_or_default());
    pl.vert_offset = c.int_or("vertOffset", 0) as HwpUnit;
    pl.horz_offset = c.int_or("horzOffset", 0) as HwpUnit;
    pl.flow_with_text = c.flag("flowWithText");
    pl.allow_overlap = c.flag("allowOverlap");
}

fn z_order(t: &Tag) -> i32 {
    t.int_or("zOrder", 0).clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

fn read_tab_pr<'a>(p: &mut Parser<'a>, t: &Tag<'a>) -> Result<TabDef, Error> {
    let item = |c: &Tag, scale: f32| TabStop {
        pos: (c.int_or("pos", 0) as f32 * scale).round() as HwpUnit,
        kind: match c.get("type").as_deref() {
            Some("RIGHT") => TabKind::Right,
            Some("CENTER") => TabKind::Center,
            Some("DECIMAL") => TabKind::Decimal,
            _ => TabKind::Left,
        },
        leader: codes::border_shape(&c.get("leader").unwrap_or_default()),
    };
    let (mut real, mut legacy) = (Vec::new(), Vec::new());
    for_children(p, t, |p, c| {
        match c.local() {
            "tabItem" => legacy.push(item(c, 0.5)),
            "switch" => for_children(p, c, |p, k| {
                let (is_case, is_default) = (k.local() == "case", k.local() == "default");
                if is_case || is_default {
                    for_children(p, k, |_, m| {
                        if m.local() == "tabItem" {
                            if is_case { real.push(item(m, 1.0)) } else { legacy.push(item(m, 0.5)) }
                        }
                        Ok(())
                    })?;
                }
                Ok(())
            })?,
            _ => {}
        }
        Ok(())
    })?;
    let mut stops = if real.is_empty() { legacy } else { real };
    stops.sort_by_key(|s| s.pos);
    Ok(TabDef { auto_right: t.flag("autoTabRight"), stops })
}

struct Top {
    place: Placement,
    size: (HwpUnit, HwpUnit),
    out_margin: Margins,
    shadow: Option<firefly_model::DrawShadow>,
    caption: Option<CaptionRaw>,
}

fn read_shadow(c: &Tag) -> Option<firefly_model::DrawShadow> {
    let kind = c.get("type").unwrap_or_default();
    if kind.is_empty() || kind == "NONE" {
        return None;
    }
    let color = c.get("color").and_then(|v| codes::color(&v)).unwrap_or(Color::rgb(0xB2, 0xB2, 0xB2));
    let (mut dx, mut dy) = (fl(c, "offsetX", 0.0), fl(c, "offsetY", 0.0));
    if dx == 0.0 && dy == 0.0 {
        let left = kind.contains("LEFT");
        let top = kind.contains("TOP");
        dx = if left { -283.0 } else { 283.0 };
        dy = if top { -283.0 } else { 283.0 };
    }
    Some(firefly_model::DrawShadow { color, dx, dy })
}

fn fl(t: &Tag, key: &str, default: f32) -> f32 {
    t.get(key).and_then(|v| v.trim().parse::<f32>().ok()).unwrap_or(default)
}

fn read_fill<'a>(p: &mut Parser<'a>, t: &Tag<'a>) -> Result<Fill, Error> {
    let mut fill = Fill::None;
    for_children(p, t, |p, c| {
        match c.local() {
            "winBrush" => {
                fill = codes::color(&c.get("faceColor").unwrap_or_default()).map_or(Fill::None, Fill::Solid);
            }
            "gradation" => {
                let angle = fl(c, "angle", 0.0);
                let mut colors = Vec::new();
                for_children(p, c, |_, k| {
                    if k.local() == "color" {
                        if let Some(v) = codes::color(&k.get("value").unwrap_or_default()) {
                            colors.push(v);
                        }
                    }
                    Ok(())
                })?;
                fill = match colors.as_slice() {
                    [] => Fill::None,
                    [a] => Fill::Solid(*a),
                    [a, .., b] => Fill::Gradient { from: *a, to: *b, angle },
                };
            }
            _ => {}
        }
        Ok(())
    })?;
    Ok(fill)
}

fn raw_object(
    kind: ObjectKind,
    inline_size: Option<(HwpUnit, HwpUnit)>,
    xml: &str,
    in_text: bool,
    story: Option<(Range<usize>, Vec<ParaId>)>,
) -> Arc<Object> {
    let raw = XmlRaw { xml: xml.to_string(), in_text, kind, story, table: None, picture: None, drawing: None, equation: None, ole: None, caption: None };
    Arc::new(Object { inline_size, raw: Arc::new(raw), ..Object::new(kind) })
}

fn field_params<'a>(p: &mut Parser<'a>, t: &Tag<'a>, out: &mut Vec<firefly_model::FieldParam>) -> Result<(), Error> {
    use firefly_model::{FieldParam, ParamKind};
    for_children(p, t, |p, c| {
        let kind = match c.local() {
            "parameters" => return field_params(p, c, out),
            "integerParam" => ParamKind::Integer,
            "stringParam" => ParamKind::String,
            "booleanParam" => ParamKind::Boolean,
            _ => {
                p.skip(c)?;
                return Ok(());
            }
        };
        let mut value = String::new();
        if c.empty {
            p.skip(c)?;
        } else {
            loop {
                match p.next()? {
                    Event::Text(x) => value.push_str(&x),
                    Event::Start(cc) => {
                        p.skip(&cc)?;
                    }
                    Event::End(_) => break,
                    Event::Eof => return Err(format_err("매개변수 요소가 닫히지 않았습니다")),
                }
            }
        }
        out.push(FieldParam { kind, name: c.get("name").unwrap_or_default().to_string(), value });
        Ok(())
    })
}

fn read_field<'a>(p: &mut Parser<'a>, c: &Tag<'a>, ctrl: [u8; 4]) -> Result<Field, Error> {
    let mut params = Vec::new();
    field_params(p, c, &mut params)?;
    let take = |params: &mut Vec<firefly_model::FieldParam>, name: &str| {
        params.iter().position(|x| x.name == name).map(|i| params.remove(i).value)
    };
    let command = take(&mut params, "Command").unwrap_or_default();
    let extra = take(&mut params, "Prop").and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(0) as u8;
    let flag = |k: &str| c.get(k).is_some_and(|v| v == "1" || v == "true");
    Ok(Field {
        ctrl,
        command,
        name: c.get("name").unwrap_or_default().to_string(),
        props: Field::props_from(ctrl, flag("editable"), flag("dirty")),
        extra,
        params,
    })
}

fn field_kind(c: &Tag) -> Option<[u8; 4]> {
    let by_id = c.get("fieldid").and_then(|v| v.trim().parse::<u32>().ok()).map(u32::to_be_bytes).filter(|x| firefly_model::field_type(*x).is_some());
    by_id.or_else(|| firefly_model::field_ctrl(&c.get("type").unwrap_or_default()))
}

struct SecReader<'s> {
    stories: &'s mut Vec<Story>,
    metas: HashMap<ParaId, ParaSource>,
    sec: Option<SecDef>,
    head: String,
    sec_pr: String,
    col_pr: String,
    columns: Option<ColumnDef>,
    links: HashSet<u32>,
}

impl SecReader<'_> {
    fn read_para<'a>(&mut self, p: &mut Parser<'a>, t: &Tag<'a>, first: bool) -> Result<Paragraph, Error> {
        let src = p.src();
        let mut para = Paragraph::new(0, t.int_or("paraPrIDRef", 0) as u16, t.int_or("styleIDRef", 0) as u16);
        para.page_break = t.flag("pageBreak");
        para.column_break = t.flag("columnBreak");
        let mut first_shape = None;
        let mut lineseg = None;
        let mut extra = Vec::new();
        let mut has_head = false;

        if !t.empty {
            loop {
                match p.next()? {
                    Event::Start(c) if c.local() == "run" => {
                        let shape = c.int_or("charPrIDRef", 0) as u16;
                        first_shape.get_or_insert(shape);
                        if c.empty {
                            p.skip(&c)?;
                            continue;
                        }
                        loop {
                            match p.next()? {
                                Event::Start(o) => match o.local() {
                                    "t" => read_text(p, &o, shape, &mut para)?,
                                    "secPr" if first && para.is_empty() && self.sec.is_none() => {
                                        let start = o.start;
                                        self.sec = Some(read_sec_pr(p, &o)?);
                                        self.sec_pr = src[start..p.pos()].to_string();
                                        self.head.push_str(&self.sec_pr);
                                        has_head = true;
                                    }
                                    "ctrl" => self.read_ctrl(p, &o, shape, &mut para, first)?,
                                    "tbl" => {
                                        let obj = self.read_table(p, &o)?;
                                        para.push_object(obj, shape);
                                    }
                                    "pic" => {
                                        let obj = self.read_picture(p, &o)?;
                                        para.push_object(obj, shape);
                                    }
                                    "equation" => {
                                        let obj = self.read_equation(p, &o)?;
                                        para.push_object(obj, shape);
                                    }
                                    "ole" => {
                                        let obj = self.read_ole(p, &o)?;
                                        para.push_object(obj, shape);
                                    }
                                    name if matches!(name, "rect" | "ellipse" | "arc" | "polygon" | "curve" | "line" | "connectLine" | "container") => {
                                        let obj = self.read_drawing(p, &o, name)?;
                                        para.push_object(obj, shape);
                                    }
                                    name => {
                                        let (end, inline, _) = scan_object(p, &o)?;
                                        let xml = &src[o.start..end];
                                        para.push_object(raw_object(object_kind(name), inline, xml, false, None), shape);
                                    }
                                },
                                Event::End(_) => break,
                                Event::Text(_) => {}
                                Event::Eof => return Err(format_err("run이 닫히지 않았습니다")),
                            }
                        }
                    }
                    Event::Start(c) if c.local() == "linesegarray" => {
                        let end = p.skip(&c)?;
                        lineseg = Some(c.start..end);
                    }
                    Event::Start(c) => {
                        let end = p.skip(&c)?;
                        extra.push(c.start..end);
                    }
                    Event::End(_) => break,
                    Event::Text(_) => {}
                    Event::Eof => return Err(format_err("문단이 닫히지 않았습니다")),
                }
            }
        } else {
            p.skip(t)?;
        }
        if para.is_empty() {
            let shape = first_shape.unwrap_or(0);
            para.map_shapes(0..0, |_| shape);
        }
        let meta = ParaSource {
            rev: para.rev(),
            para_shape: para.para_shape,
            style: para.style,
            page_break: para.page_break,
            column_break: para.column_break,
            raw: t.start..p.pos(),
            lineseg,
            has_head,
            id_attr: t.get("id").unwrap_or_default().into_owned(),
            extra,
        };
        self.metas.insert(para.id(), meta);
        Ok(para)
    }

    fn read_ctrl<'a>(
        &mut self,
        p: &mut Parser<'a>,
        o: &Tag<'a>,
        shape: u16,
        para: &mut Paragraph,
        first: bool,
    ) -> Result<(), Error> {
        let src = p.src();
        let start = o.start;
        let mut kind = ObjectKind::Control;
        let mut story = None;
        let mut field = None;
        let mut child = "";
        if o.empty {
            p.skip(o)?;
        } else {
            loop {
                match p.next()? {
                    Event::Start(c) => {
                        if !child.is_empty() {
                            p.skip(&c)?;
                            continue;
                        }
                        child = c.local();
                        match child {
                            "header" | "footer" | "footNote" | "endNote" => {
                                (kind, story) = self.read_story_ctrl(p, &c, start)?;
                            }
                            "autoNum" => kind = read_auto_num(p, &c)?,
                            "colPr" => kind = ObjectKind::Columns(read_col_pr(p, &c)?),
                            "fieldBegin" if field_kind(&c).is_some() => {
                                let id = c.int_or("id", 0) as u32;
                                let f = read_field(p, &c, field_kind(&c).unwrap_or(firefly_model::HYPERLINK))?;
                                self.links.insert(id);
                                kind = ObjectKind::Field { end: false, id };
                                field = Some(Box::new(f));
                            }
                            "bookmark" => {
                                kind = ObjectKind::Bookmark;
                                field = Some(Box::new(Field::bookmark(&c.get("name").unwrap_or_default())));
                                p.skip(&c)?;
                            }
                            "fieldEnd" if c.int_or("beginIDRef", -1) >= 0 && self.links.contains(&(c.int_or("beginIDRef", 0) as u32)) => {
                                kind = ObjectKind::Field { end: true, id: c.int_or("beginIDRef", 0) as u32 };
                                p.skip(&c)?;
                            }
                            _ => {
                                match child {
                                    "pageNum" => {
                                        kind = ObjectKind::PageNum(PageNumber {
                                            pos: codes::page_num_pos(&c.get("pos").unwrap_or_default()),
                                            format: codes::num_format(&c.get("formatType").unwrap_or_default()),
                                            side: one_char(&c, "sideChar"),
                                        });
                                    }
                                    "newNum" if c.get("numType").as_deref() == Some("PAGE") => {
                                        kind = ObjectKind::NewPageNum(c.int_or("num", 1).max(0) as u32);
                                    }
                                    _ => {}
                                }
                                p.skip(&c)?;
                            }
                        }
                    }
                    Event::End(_) => break,
                    Event::Text(_) => {}
                    Event::Eof => return Err(format_err("ctrl이 닫히지 않았습니다")),
                }
            }
        }
        let xml = &src[start..p.pos()];
        if child == "colPr" && first && para.is_empty() {
            if let ObjectKind::Columns(def) = kind {
                self.columns = Some(def);
            }
            self.col_pr = xml.to_string();
            self.head.push_str(xml);
        } else {
            let raw = XmlRaw { xml: xml.to_string(), in_text: false, kind, story, table: None, picture: None, drawing: None, equation: None, ole: None, caption: None };
            para.push_object(Arc::new(Object { field, raw: Arc::new(raw), ..Object::new(kind) }), shape);
        }
        Ok(())
    }

    fn read_table<'a>(&mut self, p: &mut Parser<'a>, t: &Tag<'a>) -> Result<Arc<Object>, Error> {
        let src = p.src();
        let start = t.start;
        let mut table = Table {
            rows: t.int_or("rowCnt", 1).clamp(1, 10000) as u16,
            cols: t.int_or("colCnt", 1).clamp(1, 10000) as u16,
            cells: Vec::new(),
            spacing: t.int_or("cellSpacing", 0) as HwpUnit,
            border_fill: t.int_or("borderFillIDRef", 0) as u16,
            in_margin: Margins::default(),
            out_margin: Margins::default(),
            split: codes::table_split(&t.get("pageBreak").unwrap_or_default()),
            repeat_header: t.flag("repeatHeader"),
            place: Placement {
                wrap: codes::wrap(&t.get("textWrap").unwrap_or_default()),
                flow: codes::flow(&t.get("textFlow").unwrap_or_default()),
                z_order: z_order(t),
                ..Placement::default()
            },
        };
        let mut size = None;
        let mut cells = Vec::new();
        let mut rows: Option<Range<usize>> = None;
        let mut caption = None;
        for_children(p, t, |p, c| {
            match c.local() {
                "sz" => size = Some((c.int_or("width", 0) as HwpUnit, c.int_or("height", 0) as HwpUnit)),
                "pos" => read_pos(&mut table.place, c),
                "outMargin" => table.out_margin = margins(c),
                "inMargin" => table.in_margin = margins(c),
                "caption" if caption.is_none() => caption = Some(self.read_caption(p, c, start)?),
                "tr" => {
                    let tr_start = c.start;
                    for_children(p, c, |p, tc| {
                        if tc.local() == "tc" {
                            let (cell, range, ids) = self.read_cell(p, tc, start)?;
                            table.cells.push(cell);
                            cells.push((range, ids));
                        }
                        Ok(())
                    })?;
                    let end = p.pos() - start;
                    rows = Some(rows.take().map_or(tr_start - start..end, |r| r.start..end));
                }
                _ => {}
            }
            Ok(())
        })?;
        let xml = &src[start..p.pos()];
        for c in &table.cells {
            table.rows = table.rows.max(c.row + c.row_span);
            table.cols = table.cols.max(c.col + c.col_span);
        }
        let mut pairs: Vec<_> = std::mem::take(&mut table.cells).into_iter().zip(cells).collect();
        pairs.sort_by_key(|(c, _)| (c.row, c.col));
        let (sorted, cells): (Vec<Cell>, Vec<_>) = pairs.into_iter().unzip();
        table.cells = sorted;
        let inline_size = size.filter(|_| table.place.inline).map(|(w, h)| {
            let m = table.out_margin;
            (w + m.left + m.right, h + m.top + m.bottom)
        });
        let end = xml.len().saturating_sub("</hp:tbl>".len());
        let rows = rows.unwrap_or(end..end);
        let cap = caption.as_ref().map(|c: &CaptionRaw| Box::new(c.caption));
        let raw = XmlRaw {
            xml: xml.to_string(),
            in_text: false,
            kind: ObjectKind::Table,
            story: None,
            table: Some(TableRaw { table: table.clone(), cells, rows }),
            picture: None,
            drawing: None,
            equation: None,
            ole: None,
            caption,
        };
        Ok(Arc::new(Object { inline_size, table: Some(Box::new(table)), caption: cap, raw: Arc::new(raw), ..Object::new(ObjectKind::Table) }))
    }

    fn read_picture<'a>(&mut self, p: &mut Parser<'a>, t: &Tag<'a>) -> Result<Arc<Object>, Error> {
        let src = p.src();
        let start = t.start;
        let mut pic = Picture::new(String::new(), 0, 0, (0, 0));
        pic.place.wrap = codes::wrap(&t.get("textWrap").unwrap_or_default());
        pic.place.flow = codes::flow(&t.get("textFlow").unwrap_or_default());
        pic.place.z_order = z_order(t);
        let mut clip = None;
        let mut caption = None;
        for_children(p, t, |p, c| {
            match c.local() {
                "caption" if caption.is_none() => caption = Some(self.read_caption(p, c, start)?),
                "sz" => (pic.width, pic.height) = (c.int_or("width", 0) as HwpUnit, c.int_or("height", 0) as HwpUnit),
                "pos" => read_pos(&mut pic.place, c),
                "outMargin" => pic.out_margin = margins(c),
                "imgDim" => pic.dim = (c.int_or("dimwidth", 0) as HwpUnit, c.int_or("dimheight", 0) as HwpUnit),
                "imgClip" => clip = Some(["left", "top", "right", "bottom"].map(|k| c.int_or(k, 0) as HwpUnit)),
                "img" => {
                    pic.bin = c.get("binaryItemIDRef").unwrap_or_default().into_owned();
                    pic.look.bright = c.int_or("bright", 0).clamp(-100, 100) as i8;
                    pic.look.contrast = c.int_or("contrast", 0).clamp(-100, 100) as i8;
                    pic.look.effect = match c.get("effect").as_deref() {
                        Some("GRAY_SCALE") => firefly_model::PicEffect::Gray,
                        Some("BLACK_WHITE") => firefly_model::PicEffect::BlackWhite,
                        _ => firefly_model::PicEffect::Real,
                    };
                }
                "flip" => {
                    pic.look.flip_h = c.int_or("horizontal", 0) != 0;
                    pic.look.flip_v = c.int_or("vertical", 0) != 0;
                }
                "rotationInfo" => pic.look.rotation = (c.int_or("angle", 0) % 360) as i32,
                _ => {}
            }
            Ok(())
        })?;
        pic.clip = clip.unwrap_or([0, 0, pic.dim.0, pic.dim.1]);
        let xml = &src[start..p.pos()];
        let inline_size = pic.place.inline.then(|| pic.outer());
        let cap = caption.as_ref().map(|c: &CaptionRaw| Box::new(c.caption));
        let mut raw =
            XmlRaw { xml: xml.to_string(), in_text: false, kind: ObjectKind::Picture, story: None, table: None, picture: None, drawing: None, equation: None, ole: None, caption };
        if pic.bin.is_empty() {
            return Ok(Arc::new(Object { inline_size, caption: cap, raw: Arc::new(raw), ..Object::new(ObjectKind::Picture) }));
        }
        raw.picture = Some(pic.clone());
        Ok(Arc::new(Object { inline_size, picture: Some(Box::new(pic)), caption: cap, raw: Arc::new(raw), ..Object::new(ObjectKind::Picture) }))
    }

    fn read_equation<'a>(&mut self, p: &mut Parser<'a>, t: &Tag<'a>) -> Result<Arc<Object>, Error> {
        let src = p.src();
        let start = t.start;
        let mut eq = Equation::new("", t.int_or("baseUnit", 1000).clamp(100, 100_000) as HwpUnit);
        eq.baseline = t.int_or("baseLine", 85).clamp(0, 100) as i32;
        eq.color = t.get("textColor").and_then(|v| codes::color(&v)).unwrap_or(Color::BLACK);
        eq.version = t.get("version").map(|v| v.into_owned()).unwrap_or_default();
        eq.font = t.get("font").map(|v| v.into_owned()).unwrap_or_default();
        eq.line_mode = t.get("lineMode").as_deref() == Some("LINE");
        eq.place.wrap = codes::wrap(&t.get("textWrap").unwrap_or_default());
        eq.place.flow = codes::flow(&t.get("textFlow").unwrap_or_default());
        eq.place.z_order = z_order(t);
        eq.out_margin = Margins::default();
        let mut script = String::new();
        let mut caption = None;
        for_children(p, t, |p, c| {
            match c.local() {
                "caption" if caption.is_none() => caption = Some(self.read_caption(p, c, start)?),
                "sz" => (eq.width, eq.height) = (c.int_or("width", 0) as HwpUnit, c.int_or("height", 0) as HwpUnit),
                "pos" => read_pos(&mut eq.place, c),
                "outMargin" => eq.out_margin = margins(c),
                "script" if !c.empty => loop {
                    match p.next()? {
                        Event::Text(x) => script.push_str(&x),
                        Event::Start(cc) => {
                            p.skip(&cc)?;
                        }
                        Event::End(_) => break,
                        Event::Eof => return Err(format_err("script가 닫히지 않았습니다")),
                    }
                },
                _ => {}
            }
            Ok(())
        })?;
        eq.script = script;
        let xml = &src[start..p.pos()];
        let inline_size = eq.place.inline.then(|| eq.outer());
        let raw = XmlRaw {
            xml: xml.to_string(),
            in_text: false,
            kind: ObjectKind::Equation,
            story: None,
            table: None,
            picture: None,
            drawing: None,
            equation: Some(eq.clone()),
            ole: None,
            caption: None,
        };
        let cap = caption.as_ref().map(|c: &CaptionRaw| Box::new(c.caption));
        let raw = XmlRaw { caption, ..raw };
        Ok(Arc::new(Object { inline_size, equation: Some(Box::new(eq)), caption: cap, raw: Arc::new(raw), ..Object::new(ObjectKind::Equation) }))
    }

    fn read_ole<'a>(&mut self, p: &mut Parser<'a>, t: &Tag<'a>) -> Result<Arc<Object>, Error> {
        let src = p.src();
        let start = t.start;
        let i32_of = |c: &Tag, k: &str| c.int_or(k, 0) as i32;
        let mut ole = firefly_model::Ole {
            bin: t.get("binaryItemIDRef").unwrap_or_default().into_owned(),
            width: 0,
            height: 0,
            head: firefly_model::ShapeHead::new(0, 0),
            extent: (0, 0),
            aspect: firefly_model::Ole::aspect_of(&t.get("drawAspect").unwrap_or_default()),
            kind: firefly_model::Ole::kind_of(&t.get("objectType").unwrap_or_default()),
            moniker: t.int_or("hasMoniker", 0) != 0,
            baseline: t.int_or("eqBaseLine", 0).clamp(0, 127) as u8,
            border: firefly_model::OleBorder { color: Color::BLACK, width: 0, shape: None, rest: 0 },
            inst: t.int_or("instid", 0) as u32,
            out_margin: Margins::default(),
            place: Placement::default(),
        };
        ole.head.matrices.clear();
        ole.place.wrap = codes::wrap(&t.get("textWrap").unwrap_or_default());
        ole.place.flow = codes::flow(&t.get("textFlow").unwrap_or_default());
        ole.place.z_order = z_order(t);
        let mut caption = None;
        for_children(p, t, |p, c| {
            let h = &mut ole.head;
            match c.local() {
                "caption" if caption.is_none() => caption = Some(self.read_caption(p, c, start)?),
                "offset" => h.offset = (i32_of(c, "x"), i32_of(c, "y")),
                "orgSz" => h.org = (i32_of(c, "width"), i32_of(c, "height")),
                "curSz" => h.cur = (i32_of(c, "width"), i32_of(c, "height")),
                "flip" => (h.flip_h, h.flip_v) = (c.int_or("horizontal", 0) != 0, c.int_or("vertical", 0) != 0),
                "rotationInfo" => {
                    h.angle = (c.int_or("angle", 0) % 360) as i32;
                    h.center = (i32_of(c, "centerX"), i32_of(c, "centerY"));
                }
                "renderingInfo" => for_children(p, c, |_, m| {
                    if matches!(m.local(), "transMatrix" | "scaMatrix" | "rotMatrix") {
                        let e = |k: &str, d: f64| m.get(k).and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(d);
                        h.matrices.push([e("e1", 1.0), e("e2", 0.0), e("e3", 0.0), e("e4", 0.0), e("e5", 1.0), e("e6", 0.0)]);
                    }
                    Ok(())
                })?,
                "extent" => ole.extent = (i32_of(c, "x"), i32_of(c, "y")),
                "lineShape" => {
                    let style = c.get("style").unwrap_or_default();
                    ole.border = firefly_model::OleBorder {
                        color: codes::color(&c.get("color").unwrap_or_default()).unwrap_or(Color::BLACK),
                        width: i32_of(c, "width"),
                        shape: (style != "NONE").then(|| codes::line_shape(&style)),
                        rest: 0,
                    };
                }
                "sz" => (ole.width, ole.height) = (i32_of(c, "width"), i32_of(c, "height")),
                "pos" => read_pos(&mut ole.place, c),
                "outMargin" => ole.out_margin = margins(c),
                _ => {}
            }
            Ok(())
        })?;
        if ole.head.matrices.len() % 2 == 0 {
            ole.head.matrices = firefly_model::ShapeHead::new(1, 1).matrices;
        }
        let xml = &src[start..p.pos()];
        let inline_size = ole.place.inline.then(|| ole.outer());
        let cap = caption.as_ref().map(|c: &CaptionRaw| Box::new(c.caption));
        let raw = XmlRaw {
            xml: xml.to_string(),
            in_text: false,
            kind: ObjectKind::Drawing,
            story: None,
            table: None,
            picture: None,
            drawing: None,
            equation: None,
            ole: (!ole.bin.is_empty()).then(|| ole.clone()),
            caption,
        };
        let ole = (!ole.bin.is_empty()).then(|| Box::new(ole));
        Ok(Arc::new(Object { inline_size, ole, caption: cap, raw: Arc::new(raw), ..Object::new(ObjectKind::Drawing) }))
    }
    fn read_drawing<'a>(&mut self, p: &mut Parser<'a>, t: &Tag<'a>, name: &str) -> Result<Arc<Object>, Error> {
        let src = p.src();
        let start = t.start;
        let mut top = Top { place: Placement::default(), size: (0, 0), out_margin: Margins::default(), shadow: None, caption: None };
        top.place.wrap = codes::wrap(&t.get("textWrap").unwrap_or_default());
        top.place.flow = codes::flow(&t.get("textFlow").unwrap_or_default());
        top.place.z_order = z_order(t);
        let mut shapes = Vec::new();
        let mut texts = Vec::new();
        self.read_shape(p, t, name, &mut shapes, Some(&mut top), start, &mut texts)?;
        let xml = &src[start..p.pos()];
        let inline_size = top.place.inline.then(|| {
            let m = top.out_margin;
            (top.size.0 + m.left + m.right, top.size.1 + m.top + m.bottom)
        });
        let mut raw = XmlRaw {
            xml: xml.to_string(),
            in_text: false,
            kind: ObjectKind::Drawing,
            story: None,
            table: None,
            picture: None,
            drawing: None,
            equation: None,
            ole: None,
            caption: None,
        };
        let cap = top.caption.as_ref().map(|c: &CaptionRaw| Box::new(c.caption));
        raw.caption = top.caption.take();
        let drawing = (!shapes.is_empty()).then(|| Drawing {
            place: top.place,
            width: top.size.0,
            height: top.size.1,
            out_margin: top.out_margin,
            shapes,
            shadow: top.shadow,
        });
        if let Some(d) = &drawing {
            raw.drawing = Some(DrawRaw { drawing: d.clone(), texts });
        }
        let drawing = drawing.map(Box::new);
        Ok(Arc::new(Object { inline_size, drawing, caption: cap, raw: Arc::new(raw), ..Object::new(ObjectKind::Drawing) }))
    }

    #[allow(clippy::too_many_arguments)]
    fn read_shape<'a>(
        &mut self,
        p: &mut Parser<'a>,
        t: &Tag<'a>,
        name: &str,
        out: &mut Vec<Shape>,
        mut top: Option<&mut Top>,
        base: usize,
        texts: &mut Vec<(StoryId, Option<Range<usize>>, Vec<ParaId>)>,
    ) -> Result<(), Error> {
        let mut mats: Vec<Affine> = Vec::new();
        let (mut org, mut cur) = ((0.0f32, 0.0f32), (0.0f32, 0.0f32));
        let mut stroke = None;
        let mut fill = Fill::None;
        let mut text = None;
        let mut pts: Vec<(f32, f32)> = Vec::new();
        let mut curved: Vec<bool> = Vec::new();
        let (mut center, mut ax1, mut ax2) = (None, None, None);
        let (mut start_pt, mut end_pt) = (None, None);
        let mut nested: Vec<Shape> = Vec::new();
        for_children(p, t, |p, c| {
            let xy = |c: &Tag| (fl(c, "x", 0.0), fl(c, "y", 0.0));
            match c.local() {
                "orgSz" => org = (fl(c, "width", 0.0), fl(c, "height", 0.0)),
                "curSz" => cur = (fl(c, "width", 0.0), fl(c, "height", 0.0)),
                "renderingInfo" => {
                    for_children(p, c, |_, m| {
                        if matches!(m.local(), "transMatrix" | "scaMatrix" | "rotMatrix") {
                            let e = [("e1", 1.0), ("e2", 0.0), ("e3", 0.0), ("e4", 0.0), ("e5", 1.0), ("e6", 0.0)].map(|(k, d)| fl(m, k, d));
                            mats.push(Affine::from_hwpx(e));
                        }
                        Ok(())
                    })?;
                }
                "lineShape" => {
                    let style = c.get("style").unwrap_or_default();
                    let end = |s: &str, z: &str, f: &str| {
                        codes::arrow(&c.get(s).unwrap_or_default(), &c.get(z).unwrap_or_default(), c.int_or(f, 0) != 0)
                    };
                    stroke = (style != "NONE" && c.int_or("width", 0) >= 0).then(|| Stroke {
                        color: codes::color(&c.get("color").unwrap_or_default()).unwrap_or(Color::BLACK),
                        width: fl(c, "width", 33.0),
                        shape: codes::line_shape(&style),
                        head: end("headStyle", "headSz", "headfill"),
                        tail: end("tailStyle", "tailSz", "tailfill"),
                    });
                }
                "fillBrush" => fill = read_fill(p, c)?,
                "shadow" => {
                    if let Some(tp) = top.as_deref_mut() {
                        if tp.shadow.is_none() {
                            tp.shadow = read_shadow(c);
                        }
                    }
                }
                "drawText" => {
                    let (mut paras, mut margin, mut valign, mut spot) = (Vec::new(), [0; 4], CellAlign::Top, None);
                    for_children(p, c, |p, d| {
                        match d.local() {
                            "textMargin" => margin = ["left", "right", "top", "bottom"].map(|k| d.int_or(k, 0) as HwpUnit),
                            "subList" if spot.is_none() => {
                                valign = codes::cell_align(&d.get("vertAlign").unwrap_or_default());
                                if d.empty {
                                    p.skip(d)?;
                                    return Ok(());
                                }
                                let content_start = d.end;
                                loop {
                                    let before = p.pos();
                                    match p.next()? {
                                        Event::Start(q) if q.local() == "p" => paras.push(self.read_para(p, &q, false)?),
                                        Event::Start(q) => {
                                            p.skip(&q)?;
                                        }
                                        Event::End(_) => {
                                            spot = Some(content_start - base..before - base);
                                            break;
                                        }
                                        Event::Text(_) => {}
                                        Event::Eof => return Err(format_err("글상자 subList가 닫히지 않았습니다")),
                                    }
                                }
                            }
                            _ => {}
                        }
                        Ok(())
                    })?;
                    let ids: Vec<ParaId> = paras.iter().map(Paragraph::id).collect();
                    if paras.is_empty() {
                        paras.push(Paragraph::new(0, 0, 0));
                    }
                    self.stories.push(Story { paras });
                    let story = StoryId((self.stories.len() - 1) as u32);
                    texts.push((story, spot, ids));
                    text = Some(ShapeText { story, margin, valign });
                }
                "pt0" | "pt1" | "pt2" | "pt3" | "pt" => pts.push(xy(c)),
                "center" => center = Some(xy(c)),
                "ax1" => ax1 = Some(xy(c)),
                "ax2" => ax2 = Some(xy(c)),
                "startPt" => start_pt = Some(xy(c)),
                "endPt" => end_pt = Some(xy(c)),
                "seg" => {
                    if pts.is_empty() {
                        pts.push((fl(c, "x1", 0.0), fl(c, "y1", 0.0)));
                    }
                    pts.push((fl(c, "x2", 0.0), fl(c, "y2", 0.0)));
                    curved.push(c.get("type").is_some_and(|v| v == "CURVE"));
                }
                "sz" if top.is_some() => {
                    if let Some(tp) = top.as_deref_mut() {
                        tp.size = (c.int_or("width", 0) as HwpUnit, c.int_or("height", 0) as HwpUnit);
                    }
                }
                "pos" if top.is_some() => {
                    if let Some(tp) = top.as_deref_mut() {
                        read_pos(&mut tp.place, c);
                    }
                }
                "outMargin" if top.is_some() => {
                    if let Some(tp) = top.as_deref_mut() {
                        tp.out_margin = margins(c);
                    }
                }
                "caption" if top.as_ref().is_some_and(|tp| tp.caption.is_none()) => {
                    let cap = self.read_caption(p, c, base)?;
                    if let Some(tp) = top.as_deref_mut() {
                        tp.caption = Some(cap);
                    }
                }
                n @ ("rect" | "ellipse" | "arc" | "polygon" | "curve" | "line" | "connectLine" | "container") => {
                    self.read_shape(p, c, n, &mut nested, None, base, texts)?;
                }
                _ => {}
            }
            Ok(())
        })?;

        let m = if mats.is_empty() {
            let sx = if org.0 > 0.0 { cur.0 / org.0 } else { 1.0 };
            let sy = if org.1 > 0.0 { cur.1 / org.1 } else { 1.0 };
            Affine { a: sx, d: sy, ..Affine::IDENTITY }
        } else {
            mats.iter().fold(Affine::IDENTITY, |acc, &x| acc.mul(x))
        };
        let (ow, oh) = if org.0 > 0.0 && org.1 > 0.0 { org } else { cur };
        let line_pts = |a: Option<(f32, f32)>, b: Option<(f32, f32)>| vec![m.apply(a.unwrap_or((0.0, 0.0))), m.apply(b.unwrap_or((ow, oh)))];
        let geom = match name {
            "rect" => {
                let q = if pts.len() >= 4 { [pts[0], pts[1], pts[2], pts[3]] } else { [(0.0, 0.0), (ow, 0.0), (ow, oh), (0.0, oh)] };
                Some(Geom::Rect { pts: q.map(|v| m.apply(v)), round: t.int_or("ratio", 0).clamp(0, 50) as u8 })
            }
            "polygon" if pts.len() >= 3 => Some(Geom::Polygon(pts.iter().map(|&v| m.apply(v)).collect())),
            "ellipse" | "arc" => {
                let c0 = center.unwrap_or((ow / 2.0, oh / 2.0));
                let v1 = ax1.map_or((ow / 2.0, 0.0), |a| (a.0 - c0.0, a.1 - c0.1));
                let v2 = ax2.map_or((0.0, oh / 2.0), |a| (a.0 - c0.0, a.1 - c0.1));
                let (c0, v1, v2) = (m.apply(c0), m.apply_vec(v1), m.apply_vec(v2));
                if name == "arc" {
                    let close = match t.get("type").as_deref() {
                        Some("PIE") => 1,
                        Some("CHORD") => 2,
                        _ => 0,
                    };
                    Some(Geom::Arc { center: c0, ax1: v1, ax2: v2, close })
                } else {
                    Some(Geom::Ellipse { center: c0, ax1: v1, ax2: v2 })
                }
            }
            "line" | "connectLine" => Some(Geom::Line(line_pts(start_pt, end_pt))),
            "curve" if pts.len() >= 2 => {
                let pts: Vec<(f32, f32)> = pts.iter().map(|&v| m.apply(v)).collect();
                if curved.iter().any(|&c| c) {
                    curved.resize(pts.len() - 1, false);
                    Some(Geom::Curve { pts, curved })
                } else {
                    Some(Geom::Line(pts))
                }
            }
            _ => None,
        };
        if let Some(geom) = geom {
            let closed = geom.is_closed();
            out.push(Shape { geom, fill: if closed { fill } else { Fill::None }, stroke, text });
        }
        out.append(&mut nested);
        Ok(())
    }

    fn read_caption<'a>(&mut self, p: &mut Parser<'a>, c: &Tag<'a>, base: usize) -> Result<CaptionRaw, Error> {
        let side = match c.get("side").as_deref() {
            Some("LEFT") => firefly_model::CaptionSide::Left,
            Some("RIGHT") => firefly_model::CaptionSide::Right,
            Some("TOP") => firefly_model::CaptionSide::Top,
            _ => firefly_model::CaptionSide::Bottom,
        };
        let full = c.flag("fullSz");
        let width = c.int_or("width", 8504).clamp(0, 1_000_000) as HwpUnit;
        let gap = c.int_or("gap", 850).clamp(0, 1_000_000) as HwpUnit;
        let last_width = c.int_or("lastWidth", 0).clamp(0, 10_000_000) as HwpUnit;
        let start = c.start;
        let mut paras = Vec::new();
        let mut content = None;
        for_children(p, c, |p, s| {
            if s.local() != "subList" || content.is_some() || s.empty {
                return Ok(());
            }
            let content_start = s.end;
            loop {
                let before = p.pos();
                match p.next()? {
                    Event::Start(q) if q.local() == "p" => paras.push(self.read_para(p, &q, false)?),
                    Event::Start(q) => {
                        p.skip(&q)?;
                    }
                    Event::End(_) => {
                        content = Some(content_start - base..before - base);
                        break;
                    }
                    Event::Text(_) => {}
                    Event::Eof => return Err(format_err("캡션 subList가 닫히지 않았습니다")),
                }
            }
            Ok(())
        })?;
        let ids: Vec<ParaId> = paras.iter().map(Paragraph::id).collect();
        if paras.is_empty() {
            paras.push(Paragraph::new(0, 0, 0));
        }
        self.stories.push(Story { paras });
        let story = StoryId((self.stories.len() - 1) as u32);
        let caption = firefly_model::Caption { story, side, full, width, gap, last_width };
        Ok(CaptionRaw { caption, range: start - base..p.pos() - base, content, ids })
    }

    fn read_cell<'a>(
        &mut self,
        p: &mut Parser<'a>,
        tc: &Tag<'a>,
        tbl_start: usize,
    ) -> Result<(Cell, Range<usize>, Vec<ParaId>), Error> {
        let mut cell = Cell {
            row: 0,
            col: 0,
            row_span: 1,
            col_span: 1,
            width: 0,
            height: 0,
            margin: Margins::default(),
            has_margin: tc.flag("hasMargin"),
            border_fill: tc.int_or("borderFillIDRef", 0) as u16,
            valign: CellAlign::Center,
            header: tc.flag("header"),
            story: StoryId(0),
        };
        let mut paras = Vec::new();
        let mut range = None;
        for_children(p, tc, |p, c| {
            match c.local() {
                "subList" if range.is_none() => {
                    cell.valign = codes::cell_align(&c.get("vertAlign").unwrap_or_default());
                    if c.empty {
                        range = Some(c.end - tbl_start..c.end - tbl_start);
                        p.skip(c)?;
                        return Ok(());
                    }
                    let content_start = c.end;
                    loop {
                        let before = p.pos();
                        match p.next()? {
                            Event::Start(t) if t.local() == "p" => paras.push(self.read_para(p, &t, false)?),
                            Event::Start(t) => {
                                p.skip(&t)?;
                            }
                            Event::End(_) => {
                                range = Some(content_start - tbl_start..before - tbl_start);
                                break;
                            }
                            Event::Text(_) => {}
                            Event::Eof => return Err(format_err("subList가 닫히지 않았습니다")),
                        }
                    }
                }
                "cellAddr" => {
                    cell.col = c.int_or("colAddr", 0).clamp(0, 9999) as u16;
                    cell.row = c.int_or("rowAddr", 0).clamp(0, 9999) as u16;
                }
                "cellSpan" => {
                    cell.col_span = c.int_or("colSpan", 1).clamp(1, 9999) as u16;
                    cell.row_span = c.int_or("rowSpan", 1).clamp(1, 9999) as u16;
                }
                "cellSz" => {
                    cell.width = c.int_or("width", 0) as HwpUnit;
                    cell.height = c.int_or("height", 0) as HwpUnit;
                }
                "cellMargin" => {
                    cell.margin = Margins {
                        left: c.int_or("left", 0) as HwpUnit,
                        right: c.int_or("right", 0) as HwpUnit,
                        top: c.int_or("top", 0) as HwpUnit,
                        bottom: c.int_or("bottom", 0) as HwpUnit,
                    };
                }
                _ => {}
            }
            Ok(())
        })?;
        let ids: Vec<ParaId> = paras.iter().map(Paragraph::id).collect();
        if paras.is_empty() {
            paras.push(Paragraph::new(0, 0, 0));
        }
        self.stories.push(Story { paras });
        cell.story = StoryId((self.stories.len() - 1) as u32);
        let range = range.unwrap_or(0..0);
        Ok((cell, range, ids))
    }

    #[allow(clippy::type_complexity)]
    fn read_story_ctrl<'a>(
        &mut self,
        p: &mut Parser<'a>,
        c: &Tag<'a>,
        ctrl_start: usize,
    ) -> Result<(ObjectKind, Option<(Range<usize>, Vec<ParaId>)>), Error> {
        let mut paras = Vec::new();
        let mut inner = None;
        if c.empty {
            p.skip(c)?;
        } else {
            loop {
                match p.next()? {
                    Event::Start(s) if s.local() == "subList" && !s.empty && inner.is_none() => {
                        let content_start = s.end;
                        loop {
                            let before = p.pos();
                            match p.next()? {
                                Event::Start(t) if t.local() == "p" => paras.push(self.read_para(p, &t, false)?),
                                Event::Start(t) => {
                                    p.skip(&t)?;
                                }
                                Event::End(_) => {
                                    inner = Some(content_start - ctrl_start..before - ctrl_start);
                                    break;
                                }
                                Event::Text(_) => {}
                                Event::Eof => return Err(format_err("subList가 닫히지 않았습니다")),
                            }
                        }
                    }
                    Event::Start(s) => {
                        p.skip(&s)?;
                    }
                    Event::End(_) => break,
                    Event::Text(_) => {}
                    Event::Eof => return Err(format_err("머리말·각주 요소가 닫히지 않았습니다")),
                }
            }
        }
        let ids: Vec<ParaId> = paras.iter().map(Paragraph::id).collect();
        if paras.is_empty() {
            paras.push(Paragraph::new(0, 0, 0));
        }
        self.stories.push(Story { paras });
        let story = StoryId((self.stories.len() - 1) as u32);
        let pages = codes::page_side(&c.get("applyPageType").unwrap_or_default());
        let kind = match c.local() {
            "header" => ObjectKind::HeaderFooter { footer: false, pages, story },
            "footer" => ObjectKind::HeaderFooter { footer: true, pages, story },
            "footNote" => ObjectKind::Note { endnote: false, story },
            _ => ObjectKind::Note { endnote: true, story },
        };
        Ok((kind, inner.map(|r| (r, ids))))
    }
}

fn read_auto_num<'a>(p: &mut Parser<'a>, c: &Tag<'a>) -> Result<ObjectKind, Error> {
    let kind = codes::num_kind(&c.get("numType").unwrap_or_default());
    let num = c.int_or("num", 1).max(0) as u32;
    let mut style = NumStyle::default();
    for_children(p, c, |_, f| {
        if f.local() == "autoNumFormat" {
            style = num_style(f);
        }
        Ok(())
    })?;
    Ok(ObjectKind::AutoNum { kind, style, num })
}

fn read_text<'a>(p: &mut Parser<'a>, t: &Tag<'a>, shape: u16, para: &mut Paragraph) -> Result<(), Error> {
    if t.empty {
        p.skip(t)?;
        return Ok(());
    }
    let src = p.src();
    loop {
        match p.next()? {
            Event::Text(s) => {
                let clean: String = s
                    .chars()
                    .filter(|&c| c != OBJECT_CHAR && c != '\r')
                    .map(|c| if c == '\n' { ' ' } else { c })
                    .collect();
                para.push_str(&clean, shape);
            }
            Event::Start(c) => {
                let ch = match c.local() {
                    "tab" => Some("\t"),
                    "lineBreak" => Some("\n"),
                    "nbSpace" => Some("\u{A0}"),
                    "fwSpace" => Some("\u{2007}"),
                    "hyphen" => Some("\u{AD}"),
                    _ => None,
                };
                let end = p.skip(&c)?;
                match ch {
                    Some(s) => para.push_str(s, shape),
                    None => {
                        para.push_object(raw_object(ObjectKind::Marker, None, &src[c.start..end], true, None), shape)
                    }
                }
            }
            Event::End(_) => return Ok(()),
            Event::Eof => return Err(format_err("hp:t가 닫히지 않았습니다")),
        }
    }
}
