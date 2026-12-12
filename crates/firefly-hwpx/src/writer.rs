use std::borrow::Cow;
use std::fmt::Write as _;
use std::ops::Range;

use firefly_model::{
    BinItem, BorderFill, CharShape, ColumnDef, Document, Drawing, Fill, Geom, HeadGap, HwpUnit, Lang, Margins, NumStyle,
    OBJECT_CHAR, Object, ObjectKind, PageDef, ParaHead, ParaShape, Paragraph, Picture, Placement, Script, Section, Shape,
    StoryId, StyleKind, TabDef, TabKind, Table,
};

use crate::codes::{self, LANG_ATTRS, LANGS};
use crate::xml::{Event, Parser, Tag, escape_attr, escape_text, local};
use crate::{DrawRaw, Error, HeaderSource, HwpxSource, ListSpot, ParaSource, SectionSource, XmlRaw, zip};

const XML_DECL: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes" ?>"#;

const NAMESPACES: &str = concat!(
    r#"xmlns:ha="http://www.hancom.co.kr/hwpml/2011/app" "#,
    r#"xmlns:hp="http://www.hancom.co.kr/hwpml/2011/paragraph" "#,
    r#"xmlns:hp10="http://www.hancom.co.kr/hwpml/2016/paragraph" "#,
    r#"xmlns:hs="http://www.hancom.co.kr/hwpml/2011/section" "#,
    r#"xmlns:hc="http://www.hancom.co.kr/hwpml/2011/core" "#,
    r#"xmlns:hh="http://www.hancom.co.kr/hwpml/2011/head" "#,
    r#"xmlns:hhs="http://www.hancom.co.kr/hwpml/2011/history" "#,
    r#"xmlns:hm="http://www.hancom.co.kr/hwpml/2011/master-page" "#,
    r#"xmlns:hpf="http://www.hancom.co.kr/schema/2011/hpf" "#,
    r#"xmlns:dc="http://purl.org/dc/elements/1.1/" "#,
    r#"xmlns:opf="http://www.idpf.org/2007/opf/" "#,
    r#"xmlns:ooxmlchart="http://www.hancom.co.kr/hwpml/2016/ooxmlchart" "#,
    r#"xmlns:hwpunitchar="http://www.hancom.co.kr/hwpml/2016/HwpUnitChar" "#,
    r#"xmlns:epub="http://www.idpf.org/2007/ops" "#,
    r#"xmlns:config="urn:oasis:names:tc:opendocument:xmlns:config:1.0""#,
);

pub fn write(doc: &Document) -> Result<Vec<u8>, Error> {
    let src = doc.source.as_ref().and_then(|s| s.0.downcast_ref::<HwpxSource>());
    let header = match src.and_then(|s| splice_header(&s.header, doc)) {
        Some(h) => set_sec_cnt(h, doc.sections.len()),
        None => generate_header(doc),
    };
    let sections: Vec<(String, String)> = doc
        .sections
        .iter()
        .enumerate()
        .map(|(i, sec)| {
            let ss = src.and_then(|s| s.sections.get(sec.origin?));
            let path = ss.map_or_else(|| format!("Contents/section{i}.xml"), |s| s.path.clone());
            (path, SecWriter::new(doc, sec, ss).write())
        })
        .collect();
    let preview = preview_text(doc);

    let mut files: Vec<(Cow<str>, Cow<[u8]>, bool)> = Vec::new();
    let bin_file = |b: &BinItem| {
        let packed = matches!(b.media_type.as_str(), "image/png" | "image/jpg" | "image/jpeg" | "image/gif");
        (Cow::Owned(b.path.clone()), Cow::Owned(b.data.to_vec()), !packed)
    };
    let origins: Vec<Option<usize>> = doc.sections.iter().map(|s| s.origin).collect();
    let same_package = src.is_some_and(|s| {
        origins.iter().all(|o| o.is_some_and(|o| o < s.sections.len()))
            && origins.windows(2).all(|w| w[0] < w[1])
    });
    match src {
        Some(s) if same_package => {
            let new_bins: Vec<&BinItem> =
                doc.bin_data.iter().filter(|b| !s.entries.iter().any(|e| e.name == b.path)).collect();
            let dropped: Vec<&str> = s
                .sections
                .iter()
                .enumerate()
                .filter(|(i, _)| !origins.contains(&Some(*i)))
                .map(|(_, ss)| ss.path.as_str())
                .collect();
            for e in &s.entries {
                if dropped.contains(&e.name.as_str()) {
                    continue;
                }
                let (data, compress): (Cow<[u8]>, bool) = if e.name.ends_with(".hpf") && !dropped.is_empty() {
                    let hpf = drop_manifest_sections(&String::from_utf8_lossy(&e.data), &dropped);
                    let hpf = if new_bins.is_empty() { hpf } else { add_manifest_items(&hpf, &new_bins) };
                    (Cow::Owned(hpf.into_bytes()), true)
                } else if e.name == s.header.path {
                    (Cow::Borrowed(header.as_bytes()), true)
                } else if let Some((_, x)) = sections.iter().find(|(p, _)| *p == e.name) {
                    (Cow::Borrowed(x.as_bytes()), true)
                } else if e.name == "Preview/PrvText.txt" {
                    (Cow::Borrowed(preview.as_bytes()), true)
                } else if e.name.ends_with(".hpf") && !new_bins.is_empty() {
                    let hpf = String::from_utf8_lossy(&e.data);
                    (Cow::Owned(add_manifest_items(&hpf, &new_bins).into_bytes()), true)
                } else {
                    (Cow::Borrowed(&e.data[..]), !e.stored)
                };
                files.push((Cow::Borrowed(e.name.as_str()), data, compress));
            }
            files.extend(new_bins.into_iter().map(bin_file));
        }
        _ => {
            files.push(("mimetype".into(), Cow::Borrowed(&b"application/hwp+zip"[..]), false));
            files.push(("version.xml".into(), Cow::Owned(version_xml().into_bytes()), true));
            files.push(("Contents/header.xml".into(), Cow::Borrowed(header.as_bytes()), true));
            for (p, x) in &sections {
                files.push((Cow::Borrowed(p), Cow::Borrowed(x.as_bytes()), true));
            }
            files.push(("Preview/PrvText.txt".into(), Cow::Borrowed(preview.as_bytes()), true));
            files.push(("settings.xml".into(), Cow::Owned(settings_xml().into_bytes()), true));
            files.push(("META-INF/container.rdf".into(), Cow::Owned(container_rdf(&sections).into_bytes()), true));
            let bins: Vec<&BinItem> = doc.bin_data.iter().collect();
            let hpf = add_manifest_items(&content_hpf(&sections), &bins);
            files.push(("Contents/content.hpf".into(), Cow::Owned(hpf.into_bytes()), true));
            files.push(("META-INF/container.xml".into(), Cow::Owned(container_xml().into_bytes()), true));
            files.push(("META-INF/manifest.xml".into(), Cow::Owned(manifest_xml().into_bytes()), true));
            files.extend(bins.into_iter().map(bin_file));
        }
    }
    let refs: Vec<(&str, &[u8], bool)> = files.iter().map(|(n, d, c)| (n.as_ref(), d.as_ref(), *c)).collect();
    Ok(zip::write(&refs))
}

fn splice_header(h: &HeaderSource, doc: &Document) -> Option<String> {
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    let mut add = |spot: &ListSpot, total: usize, items: String| {
        if total > spot.orig {
            edits.push((spot.insert_at..spot.insert_at, items));
            if let Some(c) = &spot.count {
                edits.push((c.clone(), total.to_string()));
            }
        }
    };
    for (l, list) in doc.fonts.iter().enumerate() {
        match &h.fontfaces[l] {
            Some(spot) if list.len() >= spot.orig => {
                let mut xml = String::new();
                for (k, f) in list.iter().enumerate().skip(spot.orig) {
                    font_xml(&mut xml, k, &f.name);
                }
                add(spot, list.len(), xml);
            }
            None if list.is_empty() => {}
            _ => return None,
        }
    }
    match &h.border_props {
        Some(spot) if doc.border_fills.len() > spot.orig => {
            let mut xml = String::new();
            for (k, bf) in doc.border_fills.iter().enumerate().skip(spot.orig) {
                border_fill_xml(&mut xml, k + 1, bf);
            }
            add(spot, doc.border_fills.len(), xml);
        }
        None if doc.border_fills.len() > h.border_fills => return None,
        _ => {}
    }
    match &h.tab_props {
        Some(spot) if doc.tab_defs.len() > spot.orig => {
            let mut xml = String::new();
            for k in spot.orig..doc.tab_defs.len() {
                tab_pr_xml(&mut xml, k, doc.tab_defs.get(k));
            }
            add(spot, doc.tab_defs.len(), xml);
        }
        None if doc.tab_defs.len() > h.tab_count => return None,
        _ => {}
    }
    match &h.num_props {
        Some(spot) if doc.numberings.len() > spot.orig => {
            let mut xml = String::new();
            for (k, n) in doc.numberings.iter().enumerate().skip(spot.orig) {
                numbering_xml(&mut xml, k, n);
            }
            add(spot, doc.numberings.len(), xml);
        }
        None if doc.numberings.len() > h.num_count => return None,
        _ => {}
    }
    let spot = h.char_props.as_ref()?;
    if doc.char_shapes.len() < spot.orig {
        return None;
    }
    let mut xml = String::new();
    for (k, cs) in doc.char_shapes.iter().enumerate().skip(spot.orig) {
        char_pr_xml(&mut xml, k, cs, h.border_fills);
    }
    add(spot, doc.char_shapes.len(), xml);

    let spot = h.para_props.as_ref()?;
    if doc.para_shapes.len() < spot.orig {
        return None;
    }
    let mut xml = String::new();
    for (k, ps) in doc.para_shapes.iter().enumerate().skip(spot.orig) {
        para_pr_xml(&mut xml, k, ps, h.border_fills);
    }
    add(spot, doc.para_shapes.len(), xml);

    edits.sort_by_key(|e| e.0.start);
    let mut out = String::with_capacity(h.text.len() + edits.iter().map(|e| e.1.len()).sum::<usize>());
    let mut at = 0;
    for (r, s) in edits {
        out.push_str(&h.text[at..r.start]);
        out.push_str(&s);
        at = r.end;
    }
    out.push_str(&h.text[at..]);
    Some(out)
}

fn border_ref(v: u16, border_fills: usize) -> u16 {
    if v != 0 {
        v
    } else if border_fills >= 2 {
        2
    } else {
        1
    }
}

fn font_xml(out: &mut String, id: usize, name: &str) {
    let _ = write!(out, r#"<hh:font id="{id}" face=""#);
    escape_attr(out, name);
    out.push_str(r#"" type="TTF" isEmbedded="0"/>"#);
}

fn lang_attrs<T: std::fmt::Display>(out: &mut String, tag: &str, vals: &[T; Lang::COUNT]) {
    let _ = write!(out, "<hh:{tag}");
    for (k, v) in LANG_ATTRS.iter().zip(vals) {
        let _ = write!(out, r#" {k}="{v}""#);
    }
    out.push_str("/>");
}

fn char_pr_xml(out: &mut String, id: usize, cs: &CharShape, border_fills: usize) {
    let shade = cs.shade_color.map_or_else(|| "none".to_string(), codes::color_name);
    let _ = write!(
        out,
        r#"<hh:charPr id="{id}" height="{}" textColor="{}" shadeColor="{shade}" useFontSpace="{}" useKerning="{}" symMark="{}" borderFillIDRef="{}">"#,
        cs.height,
        codes::color_name(cs.text_color),
        u8::from(cs.use_font_space),
        u8::from(cs.use_kerning),
        codes::name_at(&codes::EMPHASIS, cs.emphasis),
        border_ref(cs.border_fill, border_fills),
    );
    lang_attrs(out, "fontRef", &cs.fonts);
    lang_attrs(out, "ratio", &cs.ratio);
    lang_attrs(out, "spacing", &cs.spacing);
    lang_attrs(out, "relSz", &cs.rel_size);
    lang_attrs(out, "offset", &cs.offset);
    if cs.italic {
        out.push_str("<hh:italic/>");
    }
    if cs.bold {
        out.push_str("<hh:bold/>");
    }
    let (upos, ushape, ucolor) = match cs.underline {
        Some(u) => (Some(u.pos), u.shape, u.color),
        None => (None, firefly_model::LineShape::Solid, firefly_model::Color::BLACK),
    };
    let _ = write!(
        out,
        r#"<hh:underline type="{}" shape="{}" color="{}"/>"#,
        codes::underline_pos_name(upos),
        codes::line_shape_name(ushape),
        codes::color_name(ucolor)
    );
    let (sshape, scolor) = match cs.strikeout {
        Some(s) => (codes::line_shape_name(s.shape), s.color),
        None => ("NONE", firefly_model::Color::BLACK),
    };
    let _ = write!(out, r#"<hh:strikeout shape="{sshape}" color="{}"/>"#, codes::color_name(scolor));
    let _ = write!(out, r#"<hh:outline type="{}"/>"#, codes::name_at(&codes::OUTLINES, cs.outline));
    let _ = write!(
        out,
        r#"<hh:shadow type="{}" color="{}" offsetX="{}" offsetY="{}"/>"#,
        codes::shadow_kind_name(cs.shadow.kind),
        codes::color_name(cs.shadow.color),
        cs.shadow.x,
        cs.shadow.y
    );
    if cs.emboss {
        out.push_str("<hh:emboss/>");
    }
    if cs.engrave {
        out.push_str("<hh:engrave/>");
    }
    match cs.script {
        Script::Super => out.push_str("<hh:supscript/>"),
        Script::Sub => out.push_str("<hh:subscript/>"),
        Script::Normal => {}
    }
    out.push_str("</hh:charPr>");
}

fn margin_xml(out: &mut String, ps: &ParaShape, scale: i32) {
    out.push_str("<hh:margin>");
    for (tag, v) in [
        ("intent", ps.indent),
        ("left", ps.margin_left),
        ("right", ps.margin_right),
        ("prev", ps.space_before),
        ("next", ps.space_after),
    ] {
        let _ = write!(out, r#"<hc:{tag} value="{}" unit="HWPUNIT"/>"#, v * scale);
    }
    out.push_str("</hh:margin>");
    let (kind, v) = codes::line_spacing_parts(ps.line_spacing);
    let v = if kind == "PERCENT" { v } else { v * scale };
    let _ = write!(out, r#"<hh:lineSpacing type="{kind}" value="{v}" unit="HWPUNIT"/>"#);
}

const SWITCH_CASE: &str = r#"<hp:switch><hp:case hp:required-namespace="http://www.hancom.co.kr/hwpml/2016/HwpUnitChar">"#;

fn tab_pr_xml(out: &mut String, id: usize, def: Option<&TabDef>) {
    let auto_right = def.is_some_and(|d| d.auto_right) as u8;
    let _ = write!(out, r#"<hh:tabPr id="{id}" autoTabLeft="0" autoTabRight="{auto_right}""#);
    let Some(def) = def.filter(|d| !d.stops.is_empty()) else {
        out.push_str("/>");
        return;
    };
    out.push('>');
    for (open, scale, close) in [(SWITCH_CASE, 1, "</hp:case><hp:default>"), ("", 2, "</hp:default></hp:switch>")] {
        out.push_str(open);
        for s in &def.stops {
            let kind = match s.kind {
                TabKind::Left => "LEFT",
                TabKind::Right => "RIGHT",
                TabKind::Center => "CENTER",
                TabKind::Decimal => "DECIMAL",
            };
            let leader = s.leader.map_or("NONE", codes::line_shape_name);
            let _ = write!(out, r#"<hh:tabItem pos="{}" type="{kind}" leader="{leader}"/>"#, s.pos * scale);
        }
        out.push_str(close);
    }
    out.push_str("</hh:tabPr>");
}

fn para_pr_xml(out: &mut String, id: usize, ps: &ParaShape, border_fills: usize) {
    let _ = write!(
        out,
        r#"<hh:paraPr id="{id}" tabPrIDRef="{}" condense="{}" fontLineHeight="{}" snapToGrid="{}" suppressLineNumbers="{}" checked="{}">"#,
        ps.tab_def,
        ps.condense,
        u8::from(ps.font_line_height),
        u8::from(ps.snap_to_grid),
        u8::from(ps.suppress_line_numbers),
        u8::from(ps.checked),
    );
    let _ = write!(
        out,
        r#"<hh:align horizontal="{}" vertical="{}"/>"#,
        codes::align_name(ps.align),
        codes::valign_name(ps.valign)
    );
    let _ = write!(
        out,
        r#"<hh:heading type="{}" idRef="{}" level="{}"/>"#,
        codes::heading_kind_name(ps.heading.kind),
        ps.heading.id,
        ps.heading.level
    );
    let _ = write!(
        out,
        r#"<hh:breakSetting breakLatinWord="{}" breakNonLatinWord="{}" widowOrphan="{}" keepWithNext="{}" keepLines="{}" pageBreakBefore="{}" lineWrap="{}"/>"#,
        codes::latin_break_name(ps.latin_break),
        codes::non_latin_break_name(ps.non_latin_break),
        u8::from(ps.widow_orphan),
        u8::from(ps.keep_with_next),
        u8::from(ps.keep_lines),
        u8::from(ps.page_break_before),
        codes::name_at(&codes::LINE_WRAPS, ps.line_wrap),
    );
    let _ = write!(
        out,
        r#"<hh:autoSpacing eAsianEng="{}" eAsianNum="{}"/>"#,
        u8::from(ps.auto_space_eng),
        u8::from(ps.auto_space_num)
    );
    out.push_str(SWITCH_CASE);
    margin_xml(out, ps, 1);
    out.push_str("</hp:case><hp:default>");
    margin_xml(out, ps, 2);
    out.push_str("</hp:default></hp:switch>");
    let [l, r, t, b] = ps.border_offset;
    let _ = write!(
        out,
        r#"<hh:border borderFillIDRef="{}" offsetLeft="{l}" offsetRight="{r}" offsetTop="{t}" offsetBottom="{b}" connect="{}" ignoreMargin="{}"/>"#,
        border_ref(ps.border_fill, border_fills),
        u8::from(ps.border_connect),
        u8::from(ps.border_ignore_margin),
    );
    out.push_str("</hh:paraPr>");
}

const LINE_WIDTHS_MM: [f32; 16] = [0.1, 0.12, 0.15, 0.2, 0.25, 0.3, 0.4, 0.5, 0.6, 0.7, 1.0, 1.5, 2.0, 3.0, 4.0, 5.0];

fn width_mm(w: i32) -> String {
    let v = w as f32 * 25.4 / 7200.0;
    let best = LINE_WIDTHS_MM.iter().copied().min_by(|a, b| (a - v).abs().total_cmp(&(b - v).abs())).unwrap_or(0.12);
    format!("{best} mm")
}

fn border_fill_xml(out: &mut String, id: usize, bf: &BorderFill) {
    let _ = write!(
        out,
        r#"<hh:borderFill id="{id}" threeD="0" shadow="0" centerLine="NONE" breakCellSeparateLine="0"><hh:slash type="NONE" Crooked="0" isCounter="0"/><hh:backSlash type="NONE" Crooked="0" isCounter="0"/>"#
    );
    for (tag, b) in [("leftBorder", bf.left), ("rightBorder", bf.right), ("topBorder", bf.top), ("bottomBorder", bf.bottom)] {
        let kind = b.shape.map_or("NONE", codes::line_shape_name);
        let _ = write!(out, r#"<hh:{tag} type="{kind}" width="{}" color="{}"/>"#, width_mm(b.width), codes::color_name(b.color));
    }
    out.push_str(r##"<hh:diagonal type="SOLID" width="0.1 mm" color="#000000"/>"##);
    if let Some(c) = bf.fill {
        let _ = write!(
            out,
            r##"<hc:fillBrush><hc:winBrush faceColor="{}" hatchColor="#999999" alpha="0"/></hc:fillBrush>"##,
            codes::color_name(c)
        );
    }
    out.push_str("</hh:borderFill>");
}

fn para_head_xml(out: &mut String, level: usize, h: &ParaHead, with_text: bool) {
    let (kind, offset) = match h.gap {
        HeadGap::Percent(v) => ("PERCENT", v),
        HeadGap::Unit(v) => ("HWPUNIT", v),
    };
    let _ = write!(out, r#"<hh:paraHead start="{}""#, h.start);
    if level > 0 {
        let _ = write!(out, r#" level="{level}""#);
    }
    let _ = write!(
        out,
        r#" align="{}" useInstWidth="{}" autoIndent="{}" widthAdjust="{}" textOffsetType="{kind}" textOffset="{offset}" numFormat="{}" charPrIDRef="{}" checkable="{}""#,
        codes::align_name(h.align),
        u8::from(h.inst_width),
        u8::from(h.auto_indent),
        h.width_adjust,
        codes::num_format_name(h.format),
        h.char_shape.map_or(4294967295, u32::from),
        u8::from(h.checkable),
    );
    if with_text && !h.text.is_empty() {
        out.push('>');
        escape_text(out, &h.text);
        out.push_str("</hh:paraHead>");
    } else {
        out.push_str("/>");
    }
}

fn numbering_xml(out: &mut String, k: usize, n: &firefly_model::Numbering) {
    let _ = write!(out, r#"<hh:numbering id="{}" start="{}">"#, k + 1, n.start);
    for (l, h) in n.levels.iter().enumerate() {
        para_head_xml(out, l + 1, h, true);
    }
    out.push_str("</hh:numbering>");
}

fn numberings_xml(out: &mut String, doc: &Document) {
    if !doc.numberings.is_empty() {
        let _ = write!(out, r#"<hh:numberings itemCnt="{}">"#, doc.numberings.len());
        for (k, n) in doc.numberings.iter().enumerate() {
            numbering_xml(out, k, n);
        }
        out.push_str("</hh:numberings>");
    }
    if !doc.bullets.is_empty() {
        let _ = write!(out, r#"<hh:bullets itemCnt="{}">"#, doc.bullets.len());
        for (k, b) in doc.bullets.iter().enumerate() {
            let _ = write!(out, r#"<hh:bullet id="{}" char=""#, k + 1);
            escape_attr(out, &b.head.text);
            out.push_str(r#"" checkedChar=""#);
            escape_attr(out, &b.checked.map(String::from).unwrap_or_default());
            out.push_str(r#"" useImage="0">"#);
            para_head_xml(out, 0, &b.head, false);
            out.push_str("</hh:bullet>");
        }
        out.push_str("</hh:bullets>");
    }
}

fn generate_header(doc: &Document) -> String {
    let mut out = String::new();
    out.push_str(XML_DECL);
    let _ = write!(out, r#"<hh:head {NAMESPACES} version="1.4" secCnt="{}">"#, doc.sections.len());
    out.push_str(r#"<hh:beginNum page="1" footnote="1" endnote="1" pic="1" tbl="1" equation="1"/><hh:refList>"#);
    out.push_str(r#"<hh:fontfaces itemCnt="7">"#);
    for (l, list) in doc.fonts.iter().enumerate() {
        let n = list.len().max(1);
        let _ = write!(out, r#"<hh:fontface lang="{}" fontCnt="{n}">"#, LANGS[l]);
        if list.is_empty() {
            font_xml(&mut out, 0, "함초롬바탕");
        }
        for (k, f) in list.iter().enumerate() {
            font_xml(&mut out, k, &f.name);
        }
        out.push_str("</hh:fontface>");
    }
    out.push_str("</hh:fontfaces>");
    let fills = doc.border_fills.len().max(2);
    let _ = write!(out, r#"<hh:borderFills itemCnt="{fills}">"#);
    for k in 0..fills {
        border_fill_xml(&mut out, k + 1, doc.border_fills.get(k).unwrap_or(&BorderFill::EMPTY));
    }
    out.push_str("</hh:borderFills>");
    let _ = write!(out, r#"<hh:charProperties itemCnt="{}">"#, doc.char_shapes.len());
    for (k, cs) in doc.char_shapes.iter().enumerate() {
        char_pr_xml(&mut out, k, cs, 2);
    }
    out.push_str("</hh:charProperties>");
    let tabs = (doc.para_shapes.iter().map(|p| p.tab_def as usize).max().unwrap_or(0) + 1).max(doc.tab_defs.len());
    let _ = write!(out, r#"<hh:tabProperties itemCnt="{tabs}">"#);
    for k in 0..tabs {
        tab_pr_xml(&mut out, k, doc.tab_defs.get(k));
    }
    out.push_str("</hh:tabProperties>");
    numberings_xml(&mut out, doc);
    let _ = write!(out, r#"<hh:paraProperties itemCnt="{}">"#, doc.para_shapes.len());
    for (k, ps) in doc.para_shapes.iter().enumerate() {
        para_pr_xml(&mut out, k, ps, 2);
    }
    out.push_str("</hh:paraProperties>");
    let _ = write!(out, r#"<hh:styles itemCnt="{}">"#, doc.styles.len());
    for (k, st) in doc.styles.iter().enumerate() {
        let kind = if st.kind == StyleKind::Char { "CHAR" } else { "PARA" };
        let _ = write!(out, r#"<hh:style id="{k}" type="{kind}" name=""#);
        escape_attr(&mut out, &st.name);
        out.push_str(r#"" engName=""#);
        escape_attr(&mut out, &st.eng_name);
        let _ = write!(
            out,
            r#"" paraPrIDRef="{}" charPrIDRef="{}" nextStyleIDRef="{}" langID="1042" lockForm="0"/>"#,
            st.para_shape, st.char_shape, st.next_style
        );
    }
    out.push_str("</hh:styles></hh:refList>");
    out.push_str(r#"<hh:compatibleDocument targetProgram="HWP201X"><hh:layoutCompatibility/></hh:compatibleDocument>"#);
    out.push_str(r#"<hh:docOption><hh:linkinfo path="" pageInherit="0" footnoteInherit="0"/></hh:docOption>"#);
    out.push_str(r#"<hh:trackchageConfig flags="56"/></hh:head>"#);
    out
}

fn auto_num_format_xml(out: &mut String, st: &NumStyle) {
    let ch = |c: Option<char>| c.map(String::from).unwrap_or_default();
    let _ = write!(out, r#"<hp:autoNumFormat type="{}" userChar=""#, codes::num_format_name(st.format));
    escape_attr(out, &ch(st.user));
    out.push_str(r#"" prefixChar=""#);
    escape_attr(out, &ch(st.prefix));
    out.push_str(r#"" suffixChar=""#);
    escape_attr(out, &ch(st.suffix));
    let _ = write!(out, r#"" supscript="{}"/>"#, u8::from(st.superscript));
}

fn generated_head(sec: &Section, outline: u16) -> String {
    let page = &sec.page;
    let m = &page.margin;
    let mut out = String::new();
    let _ = write!(
        out,
        r#"<hp:secPr id="" textDirection="HORIZONTAL" spaceColumns="1134" tabStop="8000" tabStopVal="4000" tabStopUnit="HWPUNIT" outlineShapeIDRef="{}" memoShapeIDRef="0" textVerticalWidthHead="0" masterPageCnt="0">"#,
        outline
    );
    out.push_str(r#"<hp:grid lineGrid="0" charGrid="0" wonggojiFormat="0"/>"#);
    let _ = write!(out, r#"<hp:startNum pageStartsOn="BOTH" page="{}" pic="0" tbl="0" equation="0"/>"#, sec.start_page);
    let v = &sec.view;
    let _ = write!(
        out,
        r#"<hp:visibility hideFirstHeader="{}" hideFirstFooter="{}" hideFirstMasterPage="{}" border="SHOW_ALL" fill="SHOW_ALL" hideFirstPageNum="{}" hideFirstEmptyLine="{}" showLineNumber="0"/>"#,
        u8::from(v.hide_first_header),
        u8::from(v.hide_first_footer),
        u8::from(v.hide_first_master),
        u8::from(v.hide_first_page_num),
        u8::from(v.hide_empty_line)
    );
    out.push_str(r#"<hp:lineNumberShape restartType="0" countBy="0" distance="0" startNumber="0"/>"#);
    let _ = write!(
        out,
        r#"<hp:pagePr landscape="{}" width="{}" height="{}" gutterType="LEFT_ONLY"><hp:margin header="{}" footer="{}" gutter="{}" left="{}" right="{}" top="{}" bottom="{}"/></hp:pagePr>"#,
        if page.landscape { "NARROWLY" } else { "WIDELY" },
        page.width,
        page.height,
        m.header,
        m.footer,
        m.gutter,
        m.left,
        m.right,
        m.top,
        m.bottom
    );
    let n = &sec.notes;
    out.push_str("<hp:footNotePr>");
    auto_num_format_xml(&mut out, &n.style);
    let _ = write!(
        out,
        r##"<hp:noteLine length="{}" type="{}" width="{:.2} mm" color="#000000"/>"##,
        if n.line_length == 0 { -1 } else { n.line_length },
        if n.line_length == 0 { "NONE" } else { "SOLID" },
        n.line_width as f32 * 25.4 / 7200.0
    );
    let _ = write!(
        out,
        r#"<hp:noteSpacing betweenNotes="{}" belowLine="{}" aboveLine="{}"/>"#,
        n.between, n.below_line, n.above_line
    );
    let numbering = match n.numbering {
        firefly_model::NoteNumbering::Continuous => "CONTINUOUS",
        firefly_model::NoteNumbering::PerSection => "ON_SECTION",
        firefly_model::NoteNumbering::PerPage => "ON_PAGE",
    };
    let _ = write!(out, r#"<hp:numbering type="{numbering}" newNum="{}"/>"#, n.start.max(1));
    out.push_str(r#"<hp:placement place="EACH_COLUMN" beneathText="0"/></hp:footNotePr>"#);
    out.push_str(concat!(
        r#"<hp:endNotePr><hp:autoNumFormat type="DIGIT" userChar="" prefixChar="" suffixChar=")" supscript="0"/>"#,
        r##"<hp:noteLine length="14692344" type="SOLID" width="0.12 mm" color="#000000"/>"##,
        r#"<hp:noteSpacing betweenNotes="0" belowLine="567" aboveLine="850"/>"#,
        r#"<hp:numbering type="CONTINUOUS" newNum="1"/><hp:placement place="END_OF_DOCUMENT" beneathText="0"/></hp:endNotePr>"#,
    ));
    for kind in ["BOTH", "EVEN", "ODD"] {
        let _ = write!(
            out,
            r#"<hp:pageBorderFill type="{kind}" borderFillIDRef="1" textBorder="PAPER" headerInside="0" footerInside="0" fillArea="PAPER"><hp:offset left="1417" right="1417" top="1417" bottom="1417"/></hp:pageBorderFill>"#
        );
    }
    out.push_str("</hp:secPr>");
    out.push_str(&col_ctrl_xml(&sec.page.columns));
    out
}

fn col_ctrl_xml(c: &ColumnDef) -> String {
    let ratios = c.size_ratios();
    let mut out = format!(
        r#"<hp:ctrl><hp:colPr id="" type="NEWSPAPER" layout="LEFT" colCount="{}" sameSz="{}" sameGap="{}""#,
        c.count.max(1),
        if ratios.is_some() { 0 } else { 1 },
        c.gap.max(0)
    );
    let line = c.line && c.count > 1;
    if !line && ratios.is_none() {
        out.push_str("/></hp:ctrl>");
        return out;
    }
    out.push('>');
    if line {
        out.push_str(r##"<hp:colLine type="SOLID" width="0.12 mm" color="#000000"/>"##);
    }
    if let Some(r) = ratios {
        for k in 0..c.count as usize {
            let gap = r.get(2 * k + 1).copied().unwrap_or(0);
            out.push_str(&format!(r#"<hp:colSz width="{}" gap="{}"/>"#, r[2 * k], gap));
        }
    }
    out.push_str("</hp:colPr></hp:ctrl>");
    out
}

fn head_edits<'a>(s: &'a SectionSource, sec: &Section) -> Vec<(&'a str, String)> {
    let mut out = Vec::new();
    if s.page == sec.page {
        return out;
    }
    let mut new_sec_pr = (!s.sec_pr.is_empty()).then(|| patch_sec_pr(&s.sec_pr, &sec.page));
    if s.page.columns != sec.page.columns {
        let ctrl = col_ctrl_xml(&sec.page.columns);
        if !s.col_pr.is_empty() {
            out.push((s.col_pr.as_str(), ctrl));
        } else if let (Some(n), true) = (new_sec_pr.as_mut(), sec.page.columns.count > 1) {
            n.push_str(&ctrl);
        }
    }
    if let Some(n) = new_sec_pr {
        out.insert(0, (s.sec_pr.as_str(), n));
    }
    out
}

fn set_attr(edits: &mut Vec<(Range<usize>, String)>, text: &str, t: &Tag, key: &str, value: &str) {
    let tag = &text[t.start..t.end];
    let pat = format!(" {key}=");
    if let Some(at) = tag.find(&pat).map(|i| i + pat.len()) {
        if let Some(q) = tag[at..].chars().next().filter(|&q| q == '"' || q == '\'') {
            if let Some(close) = tag[at + 1..].find(q) {
                let s = t.start + at + 1;
                edits.push((s..s + close, value.to_string()));
                return;
            }
        }
    }
    let close = if tag.ends_with("/>") { t.end - 2 } else { t.end - 1 };
    edits.push((close..close, format!(r#" {key}="{value}""#)));
}

fn patch_sec_pr(orig: &str, page: &PageDef) -> String {
    let m = &page.margin;
    let mut edits = Vec::new();
    let mut in_page = false;
    let mut p = Parser::new(orig);
    loop {
        match p.next() {
            Ok(Event::Start(t)) => match t.local() {
                "pagePr" => {
                    set_attr(&mut edits, orig, &t, "landscape", if page.landscape { "NARROWLY" } else { "WIDELY" });
                    set_attr(&mut edits, orig, &t, "width", &page.width.to_string());
                    set_attr(&mut edits, orig, &t, "height", &page.height.to_string());
                    in_page = !t.empty;
                }
                "margin" if in_page => {
                    for (k, v) in [
                        ("header", m.header),
                        ("footer", m.footer),
                        ("gutter", m.gutter),
                        ("left", m.left),
                        ("right", m.right),
                        ("top", m.top),
                        ("bottom", m.bottom),
                    ] {
                        set_attr(&mut edits, orig, &t, k, &v.to_string());
                    }
                }
                _ => {}
            },
            Ok(Event::End(name)) if local(name) == "pagePr" => in_page = false,
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    apply_edits(orig, edits)
}

fn margins_xml(out: &mut String, tag: &str, m: &Margins) {
    let _ = write!(out, r#"<hp:{tag} left="{}" right="{}" top="{}" bottom="{}"/>"#, m.left, m.right, m.top, m.bottom);
}

fn patch_table_head(head: &str, t: &Table) -> String {
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let mut p = Parser::new(head);
    let mut first = true;
    loop {
        match p.next() {
            Ok(Event::Start(tag)) => {
                if first {
                    first = false;
                    set_attr(&mut edits, head, &tag, "rowCnt", &t.rows.to_string());
                    set_attr(&mut edits, head, &tag, "colCnt", &t.cols.to_string());
                    set_attr(&mut edits, head, &tag, "repeatHeader", if t.repeat_header { "1" } else { "0" });
                    set_attr(&mut edits, head, &tag, "pageBreak", codes::table_split_name(t.split));
                    continue;
                }
                match tag.local() {
                    "sz" => {
                        set_attr(&mut edits, head, &tag, "width", &t.width().to_string());
                        let h = *t.row_bounds().last().unwrap_or(&0);
                        set_attr(&mut edits, head, &tag, "height", &h.to_string());
                    }
                    "cellzoneList" => match p.skip(&tag) {
                        Ok(end) => edits.push((tag.start..end, String::new())),
                        Err(_) => break,
                    },
                    _ => {}
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    apply_edits(head, edits)
}

fn apply_edits(text: &str, mut edits: Vec<(Range<usize>, String)>) -> String {
    edits.sort_by_key(|e| e.0.start);
    let mut out = String::with_capacity(text.len() + 64);
    let mut at = 0;
    for (r, s) in edits {
        out.push_str(&text[at..r.start]);
        out.push_str(&s);
        at = r.end;
    }
    out.push_str(&text[at..]);
    out
}

fn pos_flags(pl: &Placement) -> String {
    format!(r#" affectLSpacing="0" flowWithText="{}" allowOverlap="{}" holdAnchorAndSO="0""#, u8::from(pl.flow_with_text), u8::from(pl.allow_overlap))
}

fn pos_attrs(pl: &Placement) -> [(&'static str, String); 7] {
    [
        ("treatAsChar", u8::from(pl.inline).to_string()),
        ("vertRelTo", codes::rel_to_name(pl.vert_rel).to_string()),
        ("horzRelTo", codes::rel_to_name(pl.horz_rel).to_string()),
        ("vertAlign", codes::side_name(pl.vert_align, true).to_string()),
        ("horzAlign", codes::side_name(pl.horz_align, false).to_string()),
        ("vertOffset", pl.vert_offset.to_string()),
        ("horzOffset", pl.horz_offset.to_string()),
    ]
}

fn attr(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    escape_attr(&mut out, s);
    out
}

fn ratio(v: f64) -> String {
    let s = format!("{v:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_string() }
}

fn patch_picture(orig: &str, pic: &Picture) -> String {
    let mut edits = Vec::new();
    let (w, h) = (pic.width, pic.height);
    let mut org = (w, h);
    let mut p = Parser::new(orig);
    let mut first = true;
    loop {
        match p.next() {
            Ok(Event::Start(t)) => {
                if first {
                    first = false;
                    set_attr(&mut edits, orig, &t, "textWrap", codes::wrap_name(pic.place.wrap));
                    continue;
                }
                let mut set = |k: &str, v: String| set_attr(&mut edits, orig, &t, k, &v);
                match t.local() {
                    "orgSz" => org = (t.int_or("width", w as i64) as HwpUnit, t.int_or("height", h as i64) as HwpUnit),
                    "curSz" | "sz" => {
                        set("width", w.to_string());
                        set("height", h.to_string());
                    }
                    "rotationInfo" => {
                        set("centerX", (w / 2).to_string());
                        set("centerY", (h / 2).to_string());
                        set("angle", pic.look.rotation.rem_euclid(360).to_string());
                    }
                    "flip" => {
                        set("horizontal", u8::from(pic.look.flip_h).to_string());
                        set("vertical", u8::from(pic.look.flip_v).to_string());
                    }
                    "img" => {
                        set("bright", pic.look.bright.to_string());
                        set("contrast", pic.look.contrast.to_string());
                        set("effect", effect_name(pic.look.effect).to_string());
                    }
                    "scaMatrix" => {
                        set("e1", ratio(w as f64 / org.0.max(1) as f64));
                        set("e5", ratio(h as f64 / org.1.max(1) as f64));
                    }
                    "rotMatrix" => {
                        for (k, v) in ["e1", "e2", "e3", "e4", "e5", "e6"].into_iter().zip(rot_matrix(pic.look.rotation, w, h)) {
                            set(k, ratio(v));
                        }
                    }
                    "imgClip" => {
                        for (k, v) in ["left", "top", "right", "bottom"].into_iter().zip(pic.clip) {
                            set(k, v.to_string());
                        }
                    }
                    "pos" => {
                        for (k, v) in pos_attrs(&pic.place) {
                            set(k, v);
                        }
                    }
                    "outMargin" => {
                        let m = pic.out_margin;
                        for (k, v) in [("left", m.left), ("right", m.right), ("top", m.top), ("bottom", m.bottom)] {
                            set(k, v.to_string());
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    apply_edits(orig, edits)
}

fn equation_xml(out: &mut String, e: &firefly_model::Equation, id: u32) {
    let c = e.color.0;
    let _ = write!(
        out,
        r##"<hp:equation id="{id}" zOrder="{}" numberingType="EQUATION" textWrap="{}" textFlow="{}" lock="0" dropcapstyle="None" version=""##,
        e.place.z_order,
        codes::wrap_name(e.place.wrap),
        codes::flow_name(e.place.flow)
    );
    escape_attr(out, &e.version);
    let _ = write!(
        out,
        r##"" baseLine="{}" textColor="#{:02X}{:02X}{:02X}" baseUnit="{}" lineMode="{}" font=""##,
        e.baseline,
        (c >> 16) & 0xFF,
        (c >> 8) & 0xFF,
        c & 0xFF,
        e.font_size,
        if e.line_mode { "LINE" } else { "CHAR" }
    );
    escape_attr(out, &e.font);
    let _ = write!(
        out,
        r#""><hp:sz width="{}" widthRelTo="ABSOLUTE" height="{}" heightRelTo="ABSOLUTE" protect="0"/>"#,
        e.width, e.height
    );
    out.push_str("<hp:pos");
    for (k, v) in pos_attrs(&e.place) {
        if k == "treatAsChar" {
            let _ = write!(out, r#" {k}="{v}"{}"#, pos_flags(&e.place));
        } else {
            let _ = write!(out, r#" {k}="{v}""#);
        }
    }
    let m = e.out_margin;
    let _ = write!(
        out,
        r#"/><hp:outMargin left="{}" right="{}" top="{}" bottom="{}"/><hp:shapeComment>수식입니다.</hp:shapeComment><hp:script>"#,
        m.left, m.right, m.top, m.bottom
    );
    escape_text(out, &e.script);
    out.push_str("</hp:script></hp:equation>");
}

fn picture_xml(out: &mut String, pic: &Picture, id: u32) {
    let (w, h) = (pic.width, pic.height);
    let rm = rot_matrix(pic.look.rotation, w, h);
    let (dw, dh) = pic.dim;
    let [cl, ct, cr, cb] = pic.clip;
    let _ = write!(
        out,
        r#"<hp:pic id="{id}" zOrder="{}" numberingType="PICTURE" textWrap="{}" textFlow="{}" lock="0" dropcapstyle="None" href="" groupLevel="0" instid="{}" reverse="0"><hp:offset x="0" y="0"/><hp:orgSz width="{w}" height="{h}"/><hp:curSz width="0" height="0"/><hp:flip horizontal="{}" vertical="{}"/><hp:rotationInfo angle="{}" centerX="{}" centerY="{}" rotateimage="1"/><hp:renderingInfo><hc:transMatrix e1="1" e2="0" e3="0" e4="0" e5="1" e6="0"/><hc:scaMatrix e1="1" e2="0" e3="0" e4="0" e5="1" e6="0"/><hc:rotMatrix e1="{}" e2="{}" e3="{}" e4="{}" e5="{}" e6="{}"/></hp:renderingInfo><hp:imgRect><hc:pt0 x="0" y="0"/><hc:pt1 x="{w}" y="0"/><hc:pt2 x="{w}" y="{h}"/><hc:pt3 x="0" y="{h}"/></hp:imgRect><hp:imgClip left="{cl}" right="{cr}" top="{ct}" bottom="{cb}"/><hp:inMargin left="0" right="0" top="0" bottom="0"/><hp:imgDim dimwidth="{dw}" dimheight="{dh}"/><hc:img binaryItemIDRef="{}" bright="{}" contrast="{}" effect="{}" alpha="0"/><hp:effects/><hp:sz width="{w}" widthRelTo="ABSOLUTE" height="{h}" heightRelTo="ABSOLUTE" protect="0"/><hp:pos"#,
        pic.place.z_order,
        codes::wrap_name(pic.place.wrap),
        codes::flow_name(pic.place.flow),
        id ^ 0x5A5A,
        u8::from(pic.look.flip_h),
        u8::from(pic.look.flip_v),
        pic.look.rotation.rem_euclid(360),
        w / 2,
        h / 2,
        ratio(rm[0]),
        ratio(rm[1]),
        ratio(rm[2]),
        ratio(rm[3]),
        ratio(rm[4]),
        ratio(rm[5]),
        attr(&pic.bin),
        pic.look.bright,
        pic.look.contrast,
        effect_name(pic.look.effect),
    );
    for (k, v) in pos_attrs(&pic.place) {
        if k == "treatAsChar" {
            let _ = write!(out, r#" {k}="{v}"{}"#, pos_flags(&pic.place));
        } else {
            let _ = write!(out, r#" {k}="{v}""#);
        }
    }
    out.push_str("/>");
    margins_xml(out, "outMargin", &pic.out_margin);
    out.push_str("</hp:pic>");
}

fn ole_xml(out: &mut String, x: &firefly_model::Ole, id: u32) {
    let h = &x.head;
    let _ = write!(
        out,
        r#"<hp:ole id="{id}" zOrder="{}" numberingType="PICTURE" textWrap="{}" textFlow="{}" lock="0" dropcapstyle="None" href="" groupLevel="0" instid="{}" objectType="{}" binaryItemIDRef="{}" hasMoniker="{}" drawAspect="{}" eqBaseLine="{}">"#,
        x.place.z_order,
        codes::wrap_name(x.place.wrap),
        codes::flow_name(x.place.flow),
        x.inst,
        x.kind_name(),
        attr(&x.bin),
        u8::from(x.moniker),
        x.aspect_name(),
        x.baseline
    );
    let _ = write!(
        out,
        r#"<hp:offset x="{}" y="{}"/><hp:orgSz width="{}" height="{}"/><hp:curSz width="{}" height="{}"/><hp:flip horizontal="{}" vertical="{}"/><hp:rotationInfo angle="{}" centerX="{}" centerY="{}" rotateimage="0"/><hp:renderingInfo>"#,
        h.offset.0 as u32,
        h.offset.1 as u32,
        h.org.0,
        h.org.1,
        h.cur.0,
        h.cur.1,
        u8::from(h.flip_h),
        u8::from(h.flip_v),
        h.angle.rem_euclid(360),
        h.center.0,
        h.center.1
    );
    let id_ms = firefly_model::ShapeHead::new(1, 1).matrices;
    let ms = if h.matrices.len() % 2 == 1 { &h.matrices } else { &id_ms };
    for (i, m) in ms.iter().enumerate() {
        let tag = if i == 0 { "transMatrix" } else if i % 2 == 1 { "scaMatrix" } else { "rotMatrix" };
        let _ = write!(out, "<hc:{tag}");
        for (k, v) in m.iter().enumerate() {
            let _ = write!(out, r#" e{}="{}""#, k + 1, ratio(*v));
        }
        out.push_str("/>");
    }
    let b = x.border;
    let style = b.shape.map_or("NONE", codes::line_shape_name);
    let _ = write!(
        out,
        r#"</hp:renderingInfo><hc:extent x="{}" y="{}"/><hp:lineShape color="{}" width="{}" style="{style}" endCap="ROUND" headStyle="NORMAL" tailStyle="NORMAL" headfill="0" tailfill="0" headSz="SMALL_SMALL" tailSz="SMALL_SMALL" outlineStyle="OUTER" alpha="0"/><hp:sz width="{}" widthRelTo="ABSOLUTE" height="{}" heightRelTo="ABSOLUTE" protect="0"/><hp:pos"#,
        x.extent.0,
        x.extent.1,
        codes::color_name(b.color),
        b.width,
        x.width,
        x.height
    );
    for (k, v) in pos_attrs(&x.place) {
        if k == "treatAsChar" {
            let _ = write!(out, r#" {k}="{v}"{}"#, pos_flags(&x.place));
        } else {
            let _ = write!(out, r#" {k}="{v}""#);
        }
    }
    out.push_str("/>");
    margins_xml(out, "outMargin", &x.out_margin);
    out.push_str("</hp:ole>");
}

const IDENTITY_PAIR: &str = r#"<hc:scaMatrix e1="1" e2="0" e3="0" e4="0" e5="1" e6="0"/><hc:rotMatrix e1="1" e2="0" e3="0" e4="0" e5="1" e6="0"/>"#;

#[allow(clippy::too_many_arguments)]
fn shape_head(out: &mut String, tag: &str, attrs: &str, top: Option<&Drawing>, level: usize, id: u32, offset: (i32, i32), size: (i32, i32)) {
    let (numbering, wrap, flow, z) = match top {
        Some(d) => ("PICTURE", codes::wrap_name(d.place.wrap), codes::flow_name(d.place.flow), d.place.z_order),
        None => ("NONE", "TOP_AND_BOTTOM", "BOTH_SIDES", 0),
    };
    let ((ox, oy), (w, h)) = (offset, (size.0.max(1), size.1.max(1)));
    let _ = write!(
        out,
        r#"<hp:{tag} id="{id}" zOrder="{z}" numberingType="{numbering}" textWrap="{wrap}" textFlow="{flow}" lock="0" dropcapstyle="None" href="" groupLevel="{level}" instid="{}"{attrs}><hp:offset x="{}" y="{}"/><hp:orgSz width="{w}" height="{h}"/><hp:curSz width="{w}" height="{h}"/><hp:flip horizontal="0" vertical="0"/><hp:rotationInfo angle="0" centerX="{}" centerY="{}" rotateimage="1"/><hp:renderingInfo><hc:transMatrix e1="1" e2="0" e3="{ox}" e4="0" e5="1" e6="{oy}"/>"#,
        id ^ 0x5A5A,
        ox as u32,
        oy as u32,
        w / 2,
        h / 2,
    );
    for _ in 0..=level {
        out.push_str(IDENTITY_PAIR);
    }
    out.push_str("</hp:renderingInfo>");
}

fn shape_tail(out: &mut String, d: &Drawing) {
    let _ = write!(out, r#"<hp:sz width="{}" widthRelTo="ABSOLUTE" height="{}" heightRelTo="ABSOLUTE" protect="0"/><hp:pos"#, d.width.max(1), d.height.max(1));
    for (k, v) in pos_attrs(&d.place) {
        if k == "treatAsChar" {
            let _ = write!(out, r#" {k}="{v}"{}"#, pos_flags(&d.place));
        } else {
            let _ = write!(out, r#" {k}="{v}""#);
        }
    }
    out.push_str("/>");
    margins_xml(out, "outMargin", &d.out_margin);
}

fn shape_style(out: &mut String, s: &Shape, shadow: Option<firefly_model::DrawShadow>) {
    match s.stroke {
        Some(st) => {
            let ((hs, hz), (ts, tz)) = (codes::arrow_names(st.head), codes::arrow_names(st.tail));
            let _ = write!(
                out,
                r#"<hp:lineShape color="{}" width="{}" style="{}" endCap="FLAT" headStyle="{hs}" tailStyle="{ts}" headfill="{}" tailfill="{}" headSz="{hz}" tailSz="{tz}" outlineStyle="NORMAL" alpha="0"/>"#,
                codes::color_name(st.color),
                st.width.round().max(0.0) as i32,
                codes::line_shape_name(st.shape),
                u8::from(st.head.fill),
                u8::from(st.tail.fill),
            );
        }
        None => out.push_str(r#"<hp:lineShape color="none" width="0" style="NONE" endCap="FLAT" headStyle="NORMAL" tailStyle="NORMAL" headfill="0" tailfill="0" headSz="SMALL_SMALL" tailSz="SMALL_SMALL" outlineStyle="NORMAL" alpha="0"/>"#),
    }
    match &s.fill {
        Fill::None => {}
        Fill::Solid(c) => {
            let _ = write!(out, r##"<hc:fillBrush><hc:winBrush faceColor="{}" hatchColor="#000000" alpha="0"/></hc:fillBrush>"##, codes::color_name(*c));
        }
        Fill::Gradient { from, to, angle } => {
            let _ = write!(
                out,
                r#"<hc:fillBrush><hc:gradation type="LINEAR" angle="{}" centerX="0" centerY="0" step="255" colorNum="2" stepCenter="50" alpha="0"><hc:color value="{}"/><hc:color value="{}"/></hc:gradation></hc:fillBrush>"#,
                angle.round() as i32,
                codes::color_name(*from),
                codes::color_name(*to),
            );
        }
    }
    match shadow {
        None => out.push_str(r##"<hp:shadow type="NONE" color="#B2B2B2" offsetX="0" offsetY="0" alpha="0"/>"##),
        Some(sh) => {
            let kind = ["PARELLEL_LEFTTOP", "PARELLEL_RIGHTTOP", "PARELLEL_LEFTBOTTOM", "PARELLEL_RIGHTBOTTOM"]
                [usize::from(sh.dx >= 0.0) + 2 * usize::from(sh.dy >= 0.0)];
            let _ = write!(
                out,
                r#"<hp:shadow type="{kind}" color="{}" offsetX="{}" offsetY="{}" alpha="0"/>"#,
                codes::color_name(sh.color),
                sh.dx.round() as i32,
                sh.dy.round() as i32
            );
        }
    }
}

fn shape_tag(g: &Geom) -> (&'static str, String) {
    match g {
        Geom::Rect { round, .. } => ("rect", format!(r#" ratio="{round}""#)),
        Geom::Polygon(_) => ("polygon", String::new()),
        Geom::Ellipse { .. } => ("ellipse", r#" intervalDirty="0" hasArcPr="0" arcType="NORMAL""#.to_string()),
        Geom::Arc { close, .. } => ("arc", format!(r#" type="{}""#, ["NORMAL", "PIE", "CHORD"][(*close as usize).min(2)])),
        Geom::Line(p) if p.len() == 2 => ("line", r#" isReverseHV="0""#.to_string()),
        Geom::Line(_) | Geom::Curve { .. } => ("curve", String::new()),
    }
}

fn shape_points(out: &mut String, g: &Geom, o: (f32, f32)) {
    let r = |v: (f32, f32)| ((v.0 - o.0).round() as i32, (v.1 - o.1).round() as i32);
    let pt = |out: &mut String, tag: &str, v: (f32, f32)| {
        let (x, y) = r(v);
        let _ = write!(out, r#"<hc:{tag} x="{x}" y="{y}"/>"#);
    };
    match g {
        Geom::Rect { pts, .. } => {
            for (k, &v) in pts.iter().enumerate() {
                pt(out, &format!("pt{k}"), v);
            }
        }
        Geom::Polygon(p) => {
            for &v in p {
                pt(out, "pt", v);
            }
        }
        Geom::Ellipse { center, ax1, ax2 } | Geom::Arc { center, ax1, ax2, .. } => {
            let a1 = (center.0 + ax1.0, center.1 + ax1.1);
            pt(out, "center", *center);
            pt(out, "ax1", a1);
            pt(out, "ax2", (center.0 + ax2.0, center.1 + ax2.1));
            if matches!(g, Geom::Ellipse { .. }) {
                for tag in ["start1", "end1", "start2", "end2"] {
                    pt(out, tag, a1);
                }
            }
        }
        Geom::Line(p) if p.len() == 2 => {
            pt(out, "startPt", p[0]);
            pt(out, "endPt", p[1]);
        }
        Geom::Line(p) => {
            for w in p.windows(2) {
                let ((x1, y1), (x2, y2)) = (r(w[0]), r(w[1]));
                let _ = write!(out, r#"<hp:seg type="LINE" x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}"/>"#);
            }
        }
        Geom::Curve { pts, curved } => {
            for (i, w) in pts.windows(2).enumerate() {
                let ((x1, y1), (x2, y2)) = (r(w[0]), r(w[1]));
                let kind = if curved.get(i).copied().unwrap_or(false) { "CURVE" } else { "LINE" };
                let _ = write!(out, r#"<hp:seg type="{kind}" x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}"/>"#);
            }
        }
    }
}

struct SecWriter<'a> {
    doc: &'a Document,
    sec: &'a Section,
    ss: Option<&'a SectionSource>,
    sec_pr: Vec<(&'a str, String)>,
}

impl<'a> SecWriter<'a> {
    fn new(doc: &'a Document, sec: &'a Section, ss: Option<&'a SectionSource>) -> Self {
        let sec_pr = ss.map(|s| head_edits(s, sec)).unwrap_or_default();
        SecWriter { doc, sec, ss, sec_pr }
    }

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
        let Some(x) = o.raw.downcast_ref::<XmlRaw>() else { return false };
        if x.kind != o.kind {
            return false;
        }
        let caption_same = match (o.caption.as_deref(), &x.caption) {
            (None, None) => true,
            (Some(c), Some(cr)) => *c == cr.caption && self.story_unchanged(c.story, &cr.ids),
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
        if let Some(d) = &o.drawing {
            return x.drawing.as_ref().is_some_and(|dr| {
                **d == dr.drawing && dr.texts.iter().all(|(id, _, ids)| self.story_unchanged(*id, ids))
            });
        }
        if let Some(e) = &o.equation {
            return x.equation.as_ref() == Some(&**e);
        }
        if let Some(ole) = &o.ole {
            return x.ole.as_ref() == Some(&**ole);
        }
        let Some(id) = o.kind.story() else { return true };
        self.story_unchanged(id, x.story.as_ref().map_or(&[], |s| &s.1))
    }

    fn story_unchanged(&self, id: StoryId, ids: &[firefly_model::ParaId]) -> bool {
        let paras = &self.doc.story(id).paras;
        if ids.is_empty() {
            return paras.len() == 1 && paras[0].is_empty();
        }
        paras.len() == ids.len() && paras.iter().zip(ids).all(|(p, id)| p.id() == *id && self.para_unchanged(p))
    }

    fn write(&self) -> String {
        let ss = self.ss;
        let mut out = String::with_capacity(ss.map_or(4096, |s| s.text.len() + 1024));
        let head: String = match ss {
            Some(s) => {
                out.push_str(&s.text[s.prefix.clone()]);
                self.sec_pr.iter().fold(s.head.clone(), |h, (orig, new)| h.replacen(orig, new, 1))
            }
            None => {
                out.push_str(XML_DECL);
                let _ = write!(out, "<hs:sec {NAMESPACES}>");
                generated_head(self.sec, self.doc.outline)
            }
        };
        let mut clean = self.sec_pr.is_empty();
        self.write_paras(&mut out, &self.sec.paras, Some(&head), &mut clean);
        match ss {
            Some(s) => {
                for r in &s.extra {
                    out.push_str(&s.text[r.clone()]);
                }
                out.push_str(&s.text[s.suffix.clone()]);
            }
            None => out.push_str("</hs:sec>"),
        }
        out
    }

    fn write_paras(&self, out: &mut String, paras: &[Paragraph], head: Option<&str>, clean: &mut bool) {
        let body = head.is_some();
        let head = head.unwrap_or("");
        for (i, para) in paras.iter().enumerate() {
            let lead = if i == 0 { head } else { "" };
            let raw = self.meta(para).filter(|m| {
                let head_ok = if body && i == 0 { m.has_head || head.is_empty() } else { !m.has_head };
                head_ok && self.para_unchanged(para)
            });
            match (raw, self.ss) {
                (Some(m), Some(s)) => {
                    let mut piece = match (&m.lineseg, *clean) {
                        (Some(ls), false) => {
                            let mut x = s.text[m.raw.start..ls.start].to_string();
                            x.push_str(&s.text[ls.end..m.raw.end]);
                            x
                        }
                        _ => s.text[m.raw.clone()].to_string(),
                    };
                    if m.has_head {
                        for (orig, new) in &self.sec_pr {
                            piece = piece.replacen(orig, new, 1);
                        }
                    }
                    out.push_str(&piece);
                }
                _ => {
                    *clean = false;
                    self.write_para(out, para, lead);
                }
            }
        }
    }

    fn write_para(&self, out: &mut String, para: &Paragraph, head: &str) {
        let meta = self.meta(para);
        let id = meta.map_or("0", |m| if m.id_attr.is_empty() { "0" } else { m.id_attr.as_str() });
        out.push_str(r#"<hp:p id=""#);
        escape_attr(out, id);
        let _ = write!(
            out,
            r#"" paraPrIDRef="{}" styleIDRef="{}" pageBreak="{}" columnBreak="{}" merged="0">"#,
            para.para_shape,
            para.style,
            u8::from(para.page_break),
            u8::from(para.column_break)
        );
        let text = para.text();
        for (i, (start, end, shape)) in para.segments_iter().enumerate() {
            let lead = if i == 0 { head } else { "" };
            if start == end && lead.is_empty() {
                let _ = write!(out, r#"<hp:run charPrIDRef="{shape}"/>"#);
                continue;
            }
            let _ = write!(out, r#"<hp:run charPrIDRef="{shape}">"#);
            out.push_str(lead);
            let mut t_open = false;
            let open = |out: &mut String, t_open: &mut bool| {
                if !*t_open {
                    out.push_str("<hp:t>");
                    *t_open = true;
                }
            };
            let mut obj = para.object_index(start);
            for c in text[start..end].chars() {
                match c {
                    OBJECT_CHAR => {
                        let o = &para.objects()[obj];
                        obj += 1;
                        if !crate::writable_at(para, obj - 1) {
                            continue;
                        }
                        let in_text = o.raw.downcast_ref::<XmlRaw>().is_some_and(|x| x.in_text);
                        if in_text {
                            open(out, &mut t_open);
                        } else if t_open {
                            out.push_str("</hp:t>");
                            t_open = false;
                        }
                        if let (ObjectKind::Field { end: true, id }, false) = (o.kind, o.raw.is::<XmlRaw>()) {
                            let start = para.objects().iter().find_map(|s| match s.kind {
                                ObjectKind::Field { end: false, id: i } if i == id => s.field.as_deref(),
                                _ => None,
                            });
                            let ctrl = u32::from_be_bytes(start.map_or(firefly_model::HYPERLINK, |f| f.ctrl));
                            let _ = write!(out, r#"<hp:ctrl><hp:fieldEnd beginIDRef="{id}" fieldid="{ctrl}"/></hp:ctrl>"#);
                            continue;
                        }
                        self.write_object(out, o);
                    }
                    '\t' | '\n' | '\u{A0}' | '\u{2007}' | '\u{AD}' => {
                        open(out, &mut t_open);
                        out.push_str(match c {
                            '\t' => "<hp:tab/>",
                            '\n' => "<hp:lineBreak/>",
                            '\u{A0}' => "<hp:nbSpace/>",
                            '\u{2007}' => "<hp:fwSpace/>",
                            _ => "<hp:hyphen/>",
                        });
                    }
                    _ => {
                        open(out, &mut t_open);
                        let mut buf = [0u8; 4];
                        escape_text(out, c.encode_utf8(&mut buf));
                    }
                }
            }
            if t_open {
                out.push_str("</hp:t>");
            }
            out.push_str("</hp:run>");
        }
        if let (Some(m), Some(s)) = (meta, self.ss) {
            for r in &m.extra {
                out.push_str(&s.text[r.clone()]);
            }
        }
        out.push_str("</hp:p>");
    }

    fn write_story(&self, out: &mut String, id: StoryId, clean: bool) {
        let mut clean = clean;
        self.write_paras(out, &self.doc.story(id).paras, None, &mut clean);
    }

    fn write_table(&self, out: &mut String, t: &Table, x: Option<&XmlRaw>) {
        let raw = x.and_then(|x| x.table.as_ref().map(|tr| (x, tr)));
        match raw {
            Some((x, tr)) if tr.table == *t && tr.cells.iter().all(|(r, _)| r.end > 0) => {
                let mut order: Vec<usize> = (0..t.cells.len()).collect();
                order.sort_by_key(|&i| tr.cells[i].0.start);
                let mut at = 0;
                for i in order {
                    let (r, ids) = &tr.cells[i];
                    out.push_str(&x.xml[at..r.start]);
                    if self.story_unchanged(t.cells[i].story, ids) {
                        out.push_str(&x.xml[r.clone()]);
                    } else {
                        self.write_story(out, t.cells[i].story, true);
                    }
                    at = r.end;
                }
                out.push_str(&x.xml[at..]);
            }
            Some((x, tr)) => {
                out.push_str(&patch_table_head(&x.xml[..tr.rows.start], t));
                self.write_rows(out, t);
                out.push_str(&x.xml[tr.rows.end..]);
            }
            None => {
                let pl = &t.place;
                let id = 0x4759_1000u32 ^ t.cells.first().map_or(0, |c| c.story.0).wrapping_mul(2_654_435_761);
                let (w, h) = (t.width(), *t.row_bounds().last().unwrap_or(&0));
                let _ = write!(
                    out,
                    r#"<hp:tbl id="{id}" zOrder="{}" numberingType="TABLE" textWrap="{}" textFlow="{}" lock="0" dropcapstyle="None" pageBreak="{}" repeatHeader="{}" rowCnt="{}" colCnt="{}" cellSpacing="{}" borderFillIDRef="{}" noAdjust="0">"#,
                    pl.z_order,
                    codes::wrap_name(pl.wrap),
                    codes::flow_name(pl.flow),
                    codes::table_split_name(t.split),
                    u8::from(t.repeat_header),
                    t.rows,
                    t.cols,
                    t.spacing,
                    border_ref(t.border_fill, self.doc.border_fills.len()),
                );
                let _ = write!(
                    out,
                    r#"<hp:sz width="{w}" widthRelTo="ABSOLUTE" height="{h}" heightRelTo="ABSOLUTE" protect="0"/><hp:pos treatAsChar="{}"{} vertRelTo="{}" horzRelTo="{}" vertAlign="{}" horzAlign="{}" vertOffset="{}" horzOffset="{}"/>"#,
                    u8::from(pl.inline),
                    pos_flags(pl),
                    codes::rel_to_name(pl.vert_rel),
                    codes::rel_to_name(pl.horz_rel),
                    codes::side_name(pl.vert_align, true),
                    codes::side_name(pl.horz_align, false),
                    pl.vert_offset,
                    pl.horz_offset,
                );
                margins_xml(out, "outMargin", &t.out_margin);
                margins_xml(out, "inMargin", &t.in_margin);
                self.write_rows(out, t);
                out.push_str("</hp:tbl>");
            }
        }
    }

    fn patch_drawing(&self, x: &XmlRaw, dr: &DrawRaw, d: &Drawing) -> String {
        let orig = &x.xml;
        let mut edits = Vec::new();
        let mut p = Parser::new(orig);
        let mut depth = 0usize;
        loop {
            match p.next() {
                Ok(Event::Start(t)) => {
                    if depth == 0 {
                        set_attr(&mut edits, orig, &t, "textWrap", codes::wrap_name(d.place.wrap));
                        set_attr(&mut edits, orig, &t, "zOrder", &d.place.z_order.to_string());
                    } else if depth == 1 {
                        match t.local() {
                            "pos" => {
                                for (k, v) in pos_attrs(&d.place) {
                                    set_attr(&mut edits, orig, &t, k, &v);
                                }
                            }
                            "outMargin" => {
                                let m = d.out_margin;
                                for (k, v) in [("left", m.left), ("right", m.right), ("top", m.top), ("bottom", m.bottom)] {
                                    set_attr(&mut edits, orig, &t, k, &v.to_string());
                                }
                            }
                            _ => {}
                        }
                    }
                    depth += 1;
                }
                Ok(Event::End(_)) => depth = depth.saturating_sub(1),
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
        }
        for (id, r, ids) in &dr.texts {
            if let Some(r) = r.as_ref().filter(|_| !self.story_unchanged(*id, ids)) {
                let mut s = String::new();
                self.write_story(&mut s, *id, true);
                edits.push((r.clone(), s));
            }
        }
        apply_edits(orig, edits)
    }

    fn drawing_xml(&self, out: &mut String, d: &Drawing) {
        let seed = 0x4759_3000u32 ^ (out.len() as u32).wrapping_mul(2_654_435_761);
        let size = (d.width, d.height);
        if let [s] = d.shapes.as_slice() {
            self.shape_xml(out, s, Some(d), d.shadow, 0, seed, (0.0, 0.0), size);
            return;
        }
        shape_head(out, "container", "", Some(d), 0, seed, (0, 0), size);
        for (k, s) in d.shapes.iter().enumerate() {
            let (bx, by, bw, bh) = s.geom.bounds();
            let o = (bx.round(), by.round());
            let sz = ((bw.round() as i32).max(1), (bh.round() as i32).max(1));
            self.shape_xml(out, s, None, d.shadow, 1, seed.wrapping_add(k as u32 + 1), o, sz);
        }
        shape_tail(out, d);
        out.push_str("</hp:container>");
    }

    #[allow(clippy::too_many_arguments)]
    fn shape_xml(
        &self,
        out: &mut String,
        s: &Shape,
        top: Option<&Drawing>,
        shadow: Option<firefly_model::DrawShadow>,
        level: usize,
        id: u32,
        o: (f32, f32),
        size: (i32, i32),
    ) {
        let (tag, attrs) = shape_tag(&s.geom);
        shape_head(out, tag, &attrs, top, level, id, (o.0 as i32, o.1 as i32), size);
        shape_style(out, s, shadow);
        if let Some(t) = s.text.filter(|t| (t.story.0 as usize) < self.doc.stories.len()) {
            let [ml, mr, mt, mb] = t.margin;
            let _ = write!(
                out,
                r#"<hp:drawText lastWidth="{}" name="" editable="0"><hp:subList id="" textDirection="HORIZONTAL" lineWrap="BREAK" vertAlign="{}" linkListIDRef="0" linkListNextIDRef="0" textWidth="0" textHeight="0" hasTextRef="0" hasNumRef="0">"#,
                (size.0 - ml - mr).max(0),
                codes::cell_align_name(t.valign),
            );
            self.write_story(out, t.story, true);
            let _ = write!(out, r#"</hp:subList><hp:textMargin left="{ml}" right="{mr}" top="{mt}" bottom="{mb}"/></hp:drawText>"#);
        }
        shape_points(out, &s.geom, o);
        if let Some(d) = top {
            shape_tail(out, d);
        }
        let _ = write!(out, "</hp:{tag}>");
    }

    fn write_rows(&self, out: &mut String, t: &Table) {
        for r in 0..t.rows {
            out.push_str("<hp:tr>");
            for c in t.cells.iter().filter(|c| c.row == r) {
                let _ = write!(
                    out,
                    r#"<hp:tc name="" header="{}" hasMargin="{}" protect="0" editable="0" dirty="0" borderFillIDRef="{}"><hp:subList id="" textDirection="HORIZONTAL" lineWrap="BREAK" vertAlign="{}" linkListIDRef="0" linkListNextIDRef="0" textWidth="0" textHeight="0" hasTextRef="0" hasNumRef="0">"#,
                    u8::from(c.header),
                    u8::from(c.has_margin),
                    border_ref(c.border_fill, self.doc.border_fills.len()),
                    codes::cell_align_name(c.valign),
                );
                self.write_story(out, c.story, false);
                let _ = write!(
                    out,
                    r#"</hp:subList><hp:cellAddr colAddr="{}" rowAddr="{}"/><hp:cellSpan colSpan="{}" rowSpan="{}"/><hp:cellSz width="{}" height="{}"/>"#,
                    c.col, c.row, c.col_span, c.row_span, c.width, c.height
                );
                margins_xml(out, "cellMargin", &c.margin);
                out.push_str("</hp:tc>");
            }
            out.push_str("</hp:tr>");
        }
    }

    fn write_object(&self, out: &mut String, o: &Object) {
        let raw = o.raw.downcast_ref::<XmlRaw>();
        if let Some(x) = raw {
            if self.object_unchanged(o) {
                out.push_str(&x.xml);
                return;
            }
        }
        if o.caption.is_some() || raw.is_some_and(|x| x.caption.is_some()) {
            let mut s = String::new();
            self.write_object_body(&mut s, o, raw);
            out.push_str(&self.fix_caption(&s, o, raw));
            return;
        }
        self.write_object_body(out, o, raw);
    }

    fn fix_caption(&self, s: &str, o: &Object, raw: Option<&XmlRaw>) -> String {
        let mut p = Parser::new(s);
        let mut stack: Vec<&str> = Vec::new();
        let (mut cap, mut after_margin, mut before_inner, mut close_at) = (None, None, None, None);
        loop {
            let before = p.pos();
            match p.next() {
                Ok(Event::Start(t)) => {
                    if stack.len() == 1 {
                        match t.local() {
                            "caption" if cap.is_none() => {
                                if p.skip(&t).is_err() {
                                    break;
                                }
                                cap = Some(t.start..p.pos());
                                continue;
                            }
                            "inMargin" | "tr" | "shapeComment" | "cellzoneList" if before_inner.is_none() => before_inner = Some(t.start),
                            _ => {}
                        }
                    }
                    stack.push(t.local());
                }
                Ok(Event::End(_)) => {
                    let name = stack.pop();
                    if stack.len() == 1 && name == Some("outMargin") {
                        after_margin = Some(p.pos());
                    }
                    if stack.is_empty() {
                        close_at = Some(before);
                        break;
                    }
                }
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
        }
        let new = match o.caption.as_deref() {
            Some(c) => self.caption_xml(c, raw.and_then(|x| x.caption.as_ref().map(|cr| (cr, x.xml.as_str())))),
            None => String::new(),
        };
        match cap {
            Some(r) => format!("{}{new}{}", &s[..r.start], &s[r.end..]),
            None => match after_margin.or(before_inner).or(close_at) {
                Some(at) => format!("{}{new}{}", &s[..at], &s[at..]),
                None => s.to_string(),
            },
        }
    }

    fn caption_xml(&self, c: &firefly_model::Caption, orig: Option<(&crate::CaptionRaw, &str)>) -> String {
        let mut out = String::new();
        if let Some((cr, xml)) = orig.filter(|(cr, _)| cr.caption == *c) {
            if self.story_unchanged(c.story, &cr.ids) {
                return xml[cr.range.clone()].to_string();
            }
            if let Some(r) = &cr.content {
                out.push_str(&xml[cr.range.start..r.start]);
                self.write_story(&mut out, c.story, true);
                out.push_str(&xml[r.end..cr.range.end]);
                return out;
            }
        }
        let side = match c.side {
            firefly_model::CaptionSide::Left => "LEFT",
            firefly_model::CaptionSide::Right => "RIGHT",
            firefly_model::CaptionSide::Top => "TOP",
            firefly_model::CaptionSide::Bottom => "BOTTOM",
        };
        let _ = write!(
            out,
            r#"<hp:caption side="{side}" fullSz="{}" width="{}" gap="{}" lastWidth="{}"><hp:subList id="" textDirection="HORIZONTAL" lineWrap="BREAK" vertAlign="TOP" linkListIDRef="0" linkListNextIDRef="0" textWidth="0" textHeight="0" hasTextRef="0" hasNumRef="0">"#,
            u8::from(c.full),
            c.width,
            c.gap,
            c.last_width
        );
        self.write_story(&mut out, c.story, true);
        out.push_str("</hp:subList></hp:caption>");
        out
    }

    fn write_object_body(&self, out: &mut String, o: &Object, raw: Option<&XmlRaw>) {
        if let Some(x) = raw {
            if self.object_unchanged(o) {
                out.push_str(&x.xml);
                return;
            }
        }
        if let Some(t) = &o.table {
            self.write_table(out, t, raw);
            return;
        }
        if let Some(pic) = &o.picture {
            match raw.filter(|x| x.picture.is_some()) {
                Some(x) => out.push_str(&patch_picture(&x.xml, pic)),
                None => picture_xml(out, pic, 0x4759_2000 ^ (out.len() as u32).wrapping_mul(2_654_435_761)),
            }
            return;
        }
        if let Some(e) = &o.equation {
            if let Some(x) = raw.filter(|x| x.kind == o.kind && x.equation.as_ref() == Some(&**e)) {
                out.push_str(&x.xml);
                return;
            }
            let id = 0x4745_5100 ^ (out.len() as u32).wrapping_mul(2_654_435_761);
            equation_xml(out, e, id);
            return;
        }
        if let Some(ole) = &o.ole {
            if let Some(x) = raw.filter(|x| x.kind == o.kind && x.ole.as_ref() == Some(&**ole)) {
                out.push_str(&x.xml);
                return;
            }
            ole_xml(out, ole, 0x474F_4C00 ^ (out.len() as u32).wrapping_mul(2_654_435_761));
            return;
        }
        if let Some(d) = &o.drawing {
            match raw.and_then(|x| x.drawing.as_ref().map(|dr| (x, dr))) {
                Some((x, dr))
                    if d.shapes == dr.drawing.shapes
                        && (d.width, d.height) == (dr.drawing.width, dr.drawing.height)
                        && dr.texts.iter().all(|(id, r, ids)| r.is_some() || self.story_unchanged(*id, ids)) =>
                {
                    out.push_str(&self.patch_drawing(x, dr, d));
                }
                _ => self.drawing_xml(out, d),
            }
            return;
        }
        if let Some(x) = raw {
            if let (Some(id), Some((r, _)), true) = (o.kind.story(), &x.story, x.kind == o.kind) {
                out.push_str(&x.xml[..r.start]);
                self.write_story(out, id, true);
                out.push_str(&x.xml[r.end..]);
                return;
            }
        }
        let (bw, m) = (self.sec.page.body().2, self.sec.page.margin);
        match o.kind {
            ObjectKind::HeaderFooter { footer, pages, story } => {
                let (tag, valign, h) = if footer { ("footer", "BOTTOM", m.footer) } else { ("header", "TOP", m.header) };
                let _ = write!(
                    out,
                    r#"<hp:ctrl><hp:{tag} id="" applyPageType="{}"><hp:subList id="" textDirection="HORIZONTAL" lineWrap="BREAK" vertAlign="{valign}" linkListIDRef="0" linkListNextIDRef="0" textWidth="{bw}" textHeight="{h}" hasTextRef="0" hasNumRef="0">"#,
                    codes::page_side_name(pages)
                );
                self.write_story(out, story, true);
                let _ = write!(out, "</hp:subList></hp:{tag}></hp:ctrl>");
            }
            ObjectKind::Note { endnote, story } => {
                let tag = if endnote { "endNote" } else { "footNote" };
                let n = self.doc.sections.iter().flat_map(|s| &s.paras).flat_map(|p| p.objects()).filter(|x| {
                    matches!(x.kind, ObjectKind::Note { endnote: e, .. } if e == endnote)
                });
                let number = n.take_while(|x| !std::ptr::eq(x.as_ref(), o)).count() + 1;
                let suffix = self.sec.notes.style.suffix.map_or(0, u32::from);
                let inst = 0x4759_0000u32 ^ story.0.wrapping_mul(2_654_435_761);
                let _ = write!(
                    out,
                    r#"<hp:ctrl><hp:{tag} number="{number}" suffixChar="{suffix}" instId="{inst}"><hp:subList id="" textDirection="HORIZONTAL" lineWrap="BREAK" vertAlign="TOP" linkListIDRef="0" linkListNextIDRef="0" textWidth="0" textHeight="0" hasTextRef="0" hasNumRef="0">"#
                );
                self.write_story(out, story, true);
                let _ = write!(out, "</hp:subList></hp:{tag}></hp:ctrl>");
            }
            ObjectKind::PageNum(pn) => {
                let _ = write!(
                    out,
                    r#"<hp:ctrl><hp:pageNum pos="{}" formatType="{}" sideChar=""#,
                    codes::page_num_pos_name(pn.pos),
                    codes::num_format_name(pn.format)
                );
                escape_attr(out, &pn.side.map(String::from).unwrap_or_default());
                out.push_str(r#""/></hp:ctrl>"#);
            }
            ObjectKind::NewPageNum(n) => {
                let _ = write!(out, r#"<hp:ctrl><hp:newNum num="{n}" numType="PAGE"/></hp:ctrl>"#);
            }
            ObjectKind::Columns(def) => out.push_str(&col_ctrl_xml(&def)),
            ObjectKind::AutoNum { kind, style, num } => {
                let _ = write!(out, r#"<hp:ctrl><hp:autoNum num="{num}" numType="{}">"#, codes::num_kind_name(kind));
                auto_num_format_xml(out, &style);
                out.push_str("</hp:autoNum></hp:ctrl>");
            }
            ObjectKind::Field { end, id } => match raw {
                Some(x) => out.push_str(&x.xml),
                None if !end => field_xml(out, id, o.field.as_deref()),
                None => {}
            },
            ObjectKind::Bookmark => match (raw, o.field.as_deref()) {
                (Some(x), _) => out.push_str(&x.xml),
                (None, Some(f)) => {
                    out.push_str(r#"<hp:ctrl><hp:bookmark name=""#);
                    escape_attr(out, &f.name);
                    out.push_str(r#""/></hp:ctrl>"#);
                }
                (None, None) => {}
            },
            _ => {
                if let Some(x) = raw {
                    out.push_str(&x.xml);
                }
            }
        }
    }
}

pub(crate) fn date_format(command: &str) -> Option<String> {
    let body = command.strip_prefix(':')?;
    let body = body.split(';').next().unwrap_or(body);
    let mut out = String::new();
    for c in body.chars() {
        match c {
            '1' => out.push_str("YYYY"),
            '2' => out.push('M'),
            '3' => out.push('D'),
            c if c.is_ascii_digit() => return None,
            c => out.push(c),
        }
    }
    Some(out)
}

pub(crate) fn formula_parts(command: &str) -> Option<(&str, &str, &str)> {
    let (formula, rest) = command.split_once("??")?;
    let (format, last) = rest.split_once(";;").unwrap_or((rest, ""));
    Some((formula, format, last))
}
fn field_xml(out: &mut String, id: u32, field: Option<&firefly_model::Field>) {
    use firefly_model::{FieldParam, ParamKind};
    let Some(f) = field else { return };
    let Some(kind) = firefly_model::field_type(f.ctrl) else { return };
    let mut params = f.params.clone();
    if params.is_empty() {
        let s = |name: &str, value: String| FieldParam { kind: ParamKind::String, name: name.into(), value };
        match &f.ctrl {
            b"%hlk" => {
                let category = if f.kind() == firefly_model::LINK_MAIL { "HWPHYPERLINK_TYPE_EMAIL" } else { "HWPHYPERLINK_TYPE_URL" };
                params.push(s("Path", f.target()));
                params.push(s("Category", category.into()));
                params.push(s("TargetType", "HWPHYPERLINK_TARGET_BOOKMARK".into()));
                params.push(s("DocOpenType", "HWPHYPERLINK_JUMP_CURRENTTAB".into()));
            }
            b"%clk" => {
                for (name, ty, value) in f.command_set() {
                    let kind = if ty.contains("str") { ParamKind::String } else { ParamKind::Integer };
                    params.push(FieldParam { kind, name, value });
                }
            }
            b"%pat" => params.push(s("Format", f.command.clone())),
            b"%usr" => params.push(s("Category", f.command.clone())),
            b"%fmu" => {
                if let Some((formula, format, last)) = formula_parts(&f.command) {
                    params.push(s("Formula", formula.into()));
                    params.push(s("ResultFormat", format.into()));
                    params.push(s("LastResult", last.into()));
                }
            }
            b"%dte" | b"%ddt" => {
                if let Some(format) = date_format(&f.command) {
                    params.push(s("DateNation", "KOR".into()));
                    params.push(s("DateFormat", format));
                }
            }
            _ => {}
        }
    }
    let ctrl = u32::from_be_bytes(f.ctrl);
    let _ = write!(out, r#"<hp:ctrl><hp:fieldBegin id="{id}" type="{kind}" name=""#);
    escape_attr(out, &f.name);
    let _ = write!(
        out,
        r#"" editable="{}" dirty="{}" zorder="-1" fieldid="{ctrl}"><hp:parameters cnt="{}" name=""><hp:integerParam name="Prop">{}</hp:integerParam>"#,
        u8::from(f.editable()),
        u8::from(f.dirty()),
        params.len() + 2,
        f.extra
    );
    let param = |out: &mut String, kind: ParamKind, name: &str, value: &str| {
        let tag = match kind {
            ParamKind::Integer => "integerParam",
            ParamKind::String => "stringParam",
            ParamKind::Boolean => "booleanParam",
        };
        let _ = write!(out, r#"<hp:{tag} name=""#);
        escape_attr(out, name);
        out.push('"');
        if value.starts_with(char::is_whitespace) || value.ends_with(char::is_whitespace) {
            out.push_str(r#" xml:space="preserve""#);
        }
        out.push('>');
        escape_text(out, value);
        let _ = write!(out, "</hp:{tag}>");
    };
    param(out, ParamKind::String, "Command", &f.command);
    for p in &params {
        param(out, p.kind, &p.name, &p.value);
    }
    out.push_str("</hp:parameters></hp:fieldBegin></hp:ctrl>");
}

fn preview_text(doc: &Document) -> String {
    let mut out = String::new();
    'outer: for sec in &doc.sections {
        for p in &sec.paras {
            out.extend(
                p.text().chars().filter(|&c| c != OBJECT_CHAR).map(|c| if c == '\n' || c == '\t' { ' ' } else { c }),
            );
            out.push_str("\r\n");
            if out.len() > 3000 {
                break 'outer;
            }
        }
    }
    out
}

fn version_xml() -> String {
    format!(
        r#"{XML_DECL}<hv:HCFVersion xmlns:hv="http://www.hancom.co.kr/hwpml/2011/version" tagetApplication="WORDPROCESSOR" major="5" minor="1" micro="0" buildNumber="1" os="1" xmlVersion="1.4" application="Firefly" appVersion="{}"/>"#,
        env!("CARGO_PKG_VERSION")
    )
}

fn settings_xml() -> String {
    format!(
        r#"{XML_DECL}<ha:HWPApplicationSetting xmlns:ha="http://www.hancom.co.kr/hwpml/2011/app" xmlns:config="urn:oasis:names:tc:opendocument:xmlns:config:1.0"><ha:CaretPosition listIDRef="0" paraIDRef="0" pos="0"/></ha:HWPApplicationSetting>"#
    )
}

fn container_xml() -> String {
    format!(
        r#"{XML_DECL}<ocf:container xmlns:ocf="urn:oasis:names:tc:opendocument:xmlns:container" xmlns:hpf="http://www.hancom.co.kr/schema/2011/hpf"><ocf:rootfiles><ocf:rootfile full-path="Contents/content.hpf" media-type="application/hwpml-package+xml"/><ocf:rootfile full-path="Preview/PrvText.txt" media-type="text/plain"/><ocf:rootfile full-path="META-INF/container.rdf" media-type="application/rdf+xml"/></ocf:rootfiles></ocf:container>"#
    )
}

fn manifest_xml() -> String {
    format!(r#"{XML_DECL}<odf:manifest xmlns:odf="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"/>"#)
}

fn container_rdf(sections: &[(String, String)]) -> String {
    let mut out = format!(r#"{XML_DECL}<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">"#);
    let part = |out: &mut String, path: &str, kind: &str| {
        let _ = write!(
            out,
            r#"<rdf:Description rdf:about=""><ns0:hasPart xmlns:ns0="http://www.hancom.co.kr/hwpml/2016/meta/pkg#" rdf:resource="{path}"/></rdf:Description><rdf:Description rdf:about="{path}"><rdf:type rdf:resource="http://www.hancom.co.kr/hwpml/2016/meta/pkg#{kind}"/></rdf:Description>"#
        );
    };
    part(&mut out, "Contents/header.xml", "HeaderFile");
    for (p, _) in sections {
        part(&mut out, p, "SectionFile");
    }
    out.push_str(r#"<rdf:Description rdf:about=""><rdf:type rdf:resource="http://www.hancom.co.kr/hwpml/2016/meta/pkg#Document"/></rdf:Description></rdf:RDF>"#);
    out
}

fn add_manifest_items(hpf: &str, bins: &[&BinItem]) -> String {
    let Some(at) = hpf.find("</opf:manifest>") else { return hpf.to_string() };
    let mut items = String::new();
    for b in bins {
        let _ = write!(
            items,
            r#"<opf:item id="{}" href="{}" media-type="{}" isEmbeded="{}"/>"#,
            attr(&b.id),
            attr(&b.path),
            attr(&b.media_type),
            u8::from(b.media_type != "application/ole")
        );
    }
    format!("{}{items}{}", &hpf[..at], &hpf[at..])
}

fn content_hpf(sections: &[(String, String)]) -> String {
    let [y, mo, d, h, mi, s] = zip::utc_now();
    let now = format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z");
    let mut out = format!(r#"{XML_DECL}<opf:package {NAMESPACES} version="" unique-identifier="" id="">"#);
    let _ = write!(
        out,
        r#"<opf:metadata><opf:title/><opf:language>ko</opf:language><opf:meta name="creator" content="text"/><opf:meta name="subject" content="text"/><opf:meta name="description" content="text"/><opf:meta name="lastsaveby" content="text"/><opf:meta name="CreatedDate" content="text">{now}</opf:meta><opf:meta name="ModifiedDate" content="text">{now}</opf:meta><opf:meta name="keyword" content="text"/></opf:metadata>"#
    );
    out.push_str(r#"<opf:manifest><opf:item id="header" href="Contents/header.xml" media-type="application/xml"/>"#);
    for (i, (p, _)) in sections.iter().enumerate() {
        let _ = write!(out, r#"<opf:item id="section{i}" href="{p}" media-type="application/xml"/>"#);
    }
    out.push_str(r#"<opf:item id="settings" href="settings.xml" media-type="application/xml"/></opf:manifest>"#);
    out.push_str(r#"<opf:spine><opf:itemref idref="header" linear="yes"/>"#);
    for i in 0..sections.len() {
        let _ = write!(out, r#"<opf:itemref idref="section{i}" linear="yes"/>"#);
    }
    out.push_str("</opf:spine></opf:package>");
    out
}

fn set_sec_cnt(header: String, n: usize) -> String {
    let Some(head) = header.find("<hh:head") else { return header };
    let end = header[head..].find('>').map_or(header.len(), |e| head + e);
    let Some(at) = header[head..end].find("secCnt=\"").map(|k| head + k + 8) else { return header };
    let Some(close) = header[at..].find('"').map(|k| at + k) else { return header };
    if header[at..close] == n.to_string() {
        return header;
    }
    format!("{}{}{}", &header[..at], n, &header[close..])
}

fn drop_manifest_sections(hpf: &str, paths: &[&str]) -> String {
    let mut out = hpf.to_string();
    fn remove_element(s: &mut String, inside: usize) -> bool {
        let Some(start) = s[..inside].rfind('<') else { return false };
        let Some(end) = s[inside..].find('>').map(|k| inside + k + 1) else { return false };
        s.replace_range(start..end, "");
        true
    }
    for path in paths {
        let Some(at) = out.find(&format!("href=\"{path}\"")) else { continue };
        let start = out[..at].rfind('<').unwrap_or(0);
        let end = out[at..].find('>').map_or(out.len(), |k| at + k);
        let id = out[start..end].find(" id=\"").map(|k| start + k + 5).and_then(|v| {
            let close = out[v..].find('"')?;
            Some(out[v..v + close].to_string())
        });
        remove_element(&mut out, at);
        if let Some(id) = id {
            if let Some(r) = out.find(&format!("idref=\"{id}\"")) {
                remove_element(&mut out, r);
            }
        }
    }
    out
}

fn effect_name(e: firefly_model::PicEffect) -> &'static str {
    match e {
        firefly_model::PicEffect::Real => "REAL_PIC",
        firefly_model::PicEffect::Gray => "GRAY_SCALE",
        firefly_model::PicEffect::BlackWhite => "BLACK_WHITE",
    }
}

fn rot_matrix(deg: i32, w: i32, h: i32) -> [f64; 6] {
    if deg.rem_euclid(360) == 0 {
        return [1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    }
    let r = (deg as f64).to_radians();
    let (s, c) = r.sin_cos();
    let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
    [c, -s, cx - cx * c + cy * s, s, c, cy - cx * s - cy * c]
}
