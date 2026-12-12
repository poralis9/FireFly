use std::collections::HashMap;
use std::ops::Range;

use firefly_model::{
    Align, Document, HeadGap, HeadLabel, LINE_BREAK, Lang, LatinBreak, LineShape, LineSpacing, NonLatinBreak,
    OBJECT_CHAR, ParaShape, Paragraph, Script, TabKind, TabStop,
};
use rustybuzz::ttf_parser::Tag;

use crate::font::{FontSystem, Resolved};

pub const DEFAULT_TAB: f32 = 4000.0;
pub const BASELINE_RATIO: f32 = 0.85;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    Text,
    Tab,
    LineBreak,
    Object,
    Label,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ObjLabel {
    pub index: usize,
    pub text: String,
    pub superscript: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ObjSize {
    pub index: usize,
    pub width: i32,
    pub height: i32,
}

#[derive(Clone, Copy, Debug)]
pub struct ObjBox {
    pub index: usize,
    pub width: f32,
    pub height: f32,
    pub glued: bool,
    pub ascent: Option<f32>,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub range: Range<usize>,
    pub kind: ItemKind,
    pub shape: u16,
    pub font: Resolved,
    pub size: f32,
    pub scale_x: f32,
    pub spacing: f32,
    pub rise: f32,
    pub object: Option<ObjBox>,
    pub label: Option<String>,
}

#[derive(Clone, Copy, Debug)]
pub struct Glyph {
    pub id: u16,
    pub x: f32,
    pub y: f32,
}

pub mod flags {
    pub const SPACE: u8 = 1;
    pub const BREAK_AFTER: u8 = 2;
    pub const FORCED: u8 = 4;
    pub const TAB: u8 = 8;
    pub const WORD_AFTER: u8 = 16;
    pub const POINT: u8 = 32;
}

#[derive(Clone, Debug)]
pub struct Cluster {
    pub start: usize,
    pub end: usize,
    pub item: usize,
    pub glyphs: Range<usize>,
    pub width: f32,
    pub flags: u8,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub clusters: Range<usize>,
    pub start: usize,
    pub end: usize,
    pub y: f32,
    pub height: f32,
    pub baseline: f32,
    pub advance: f32,
    pub xs: Vec<f32>,
    pub forced: bool,
    pub leaders: Vec<TabLeader>,
    pub gap: Option<(usize, f32)>,
}

impl Line {
    pub fn cluster_right(&self, j: usize) -> f32 {
        match self.gap {
            Some((g, end)) if j + 1 == g => end,
            _ => self.xs[j + 1],
        }
    }

    pub fn spans(&self, x0: f32, x1: f32) -> Vec<(f32, f32)> {
        match self.gap {
            Some((g, end)) if x0 < end && x1 > self.xs[g] => vec![(x0, end), (self.xs[g], x1)],
            _ => vec![(x0, x1)],
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TabLeader {
    pub item: usize,
    pub x0: f32,
    pub x1: f32,
    pub shape: LineShape,
}

#[derive(Clone, Debug)]
pub struct ParaLayout {
    pub items: Vec<Item>,
    pub glyphs: Vec<Glyph>,
    pub clusters: Vec<Cluster>,
    pub lines: Vec<Line>,
    pub space_before: f32,
    pub space_after: f32,
    pub height: f32,
    pub text_len: usize,
    pub head: Option<HeadRun>,
}

#[derive(Clone, Debug)]
pub struct HeadRun {
    pub text: String,
    pub items: Vec<Item>,
    pub glyphs: Vec<Glyph>,
    pub clusters: Vec<Cluster>,
    pub xs: Vec<f32>,
}

impl ParaLayout {
    pub fn new(para: &Paragraph, doc: &Document, fonts: &mut FontSystem, width: f32) -> Self {
        Self::with_labels(para, doc, fonts, width, &[])
    }

    pub fn with_labels(
        para: &Paragraph,
        doc: &Document,
        fonts: &mut FontSystem,
        width: f32,
        labels: &[ObjLabel],
    ) -> Self {
        Self::with_objects(para, doc, fonts, width, labels, &[], None)
    }

    pub fn with_objects(
        para: &Paragraph,
        doc: &Document,
        fonts: &mut FontSystem,
        width: f32,
        labels: &[ObjLabel],
        sizes: &[ObjSize],
        head: Option<&HeadLabel>,
    ) -> Self {
        Self::with_wraps(para, doc, fonts, width, labels, sizes, head, &[])
    }

    pub fn with_wraps(
        para: &Paragraph,
        doc: &Document,
        fonts: &mut FontSystem,
        width: f32,
        labels: &[ObjLabel],
        sizes: &[ObjSize],
        head: Option<&HeadLabel>,
        wraps: &[WrapBox],
    ) -> Self {
        let ps = doc.para_shape(para.para_shape);
        let text = para.text();
        let items = build_items(para, doc, fonts, labels, sizes);
        let (glyphs, mut clusters) = shape_items(text, &items, doc, fonts);
        mark_breaks(text, &items, &mut clusters, ps);
        let tabs = Tabs::of(doc, ps);
        let (ind, head) = match head.and_then(|h| build_head(para, doc, fonts, ps, h)) {
            Some((ind, run)) => (ind, Some(run)),
            None => (Indents::plain(ps), None),
        };
        let fits = fit_lines(para, doc, &clusters, &items, ps, &tabs, &ind, width, wraps);
        let lines = finish_lines(para, doc, ps, &tabs, &ind, &items, &clusters, fits, width);
        let height = lines.last().map_or(0.0, |l| l.y + l.advance);
        ParaLayout {
            items,
            glyphs,
            clusters,
            lines,
            space_before: ps.space_before as f32,
            space_after: ps.space_after as f32,
            height,
            text_len: text.len(),
            head,
        }
    }

    pub fn total_height(&self) -> f32 {
        self.space_before + self.height + self.space_after
    }

    pub fn line_of(&self, offset: usize, upstream: bool) -> usize {
        let last = self.lines.len() - 1;
        for (i, l) in self.lines.iter().enumerate() {
            if i == last || offset < l.end || (offset == l.end && upstream && !l.forced) {
                return i;
            }
        }
        last
    }

    pub fn x_of(&self, line: usize, offset: usize) -> f32 {
        let l = &self.lines[line];
        for (j, ci) in l.clusters.clone().enumerate() {
            let c = &self.clusters[ci];
            if offset <= c.start {
                return l.xs[j];
            }
            if offset < c.end {
                let t = (offset - c.start) as f32 / (c.end - c.start) as f32;
                return l.xs[j] + (l.cluster_right(j) - l.xs[j]) * t;
            }
        }
        *l.xs.last().unwrap()
    }

    pub fn offset_at_x(&self, line: usize, x: f32) -> (usize, bool) {
        let l = &self.lines[line];
        for (j, ci) in l.clusters.clone().enumerate() {
            let c = &self.clusters[ci];
            if c.flags & flags::FORCED != 0 || x < (l.xs[j] + l.cluster_right(j)) * 0.5 {
                return (c.start, false);
            }
        }
        (l.end, line + 1 < self.lines.len())
    }

    pub fn line_end(&self, line: usize) -> (usize, bool) {
        let l = &self.lines[line];
        if l.forced {
            (l.end - LINE_BREAK.len_utf8(), false)
        } else {
            (l.end, line + 1 < self.lines.len())
        }
    }
}

fn build_items(
    para: &Paragraph,
    doc: &Document,
    fonts: &mut FontSystem,
    labels: &[ObjLabel],
    sizes: &[ObjSize],
) -> Vec<Item> {
    let text = para.text();
    let runs = para.runs();
    let mut items: Vec<Item> = Vec::new();
    let mut memo: HashMap<(u16, Lang), Resolved> = HashMap::new();
    let mut prev_lang = text.chars().find_map(Lang::classify).unwrap_or(Lang::Hangul);
    let mut run_i = 0;
    let mut obj_i = 0;
    for (off, c) in text.char_indices() {
        while run_i + 1 < runs.len() && runs[run_i + 1].start <= off {
            run_i += 1;
        }
        let shape_id = runs[run_i].shape;
        let cs = doc.char_shape(shape_id);
        let label = if c == OBJECT_CHAR { labels.iter().find(|l| l.index == obj_i) } else { None };
        let lang = match label {
            Some(l) => l.text.chars().find_map(Lang::classify).unwrap_or(prev_lang),
            None => Lang::classify(c).unwrap_or(prev_lang),
        };
        prev_lang = lang;
        let li = lang.idx();
        let kind = match c {
            '\t' => ItemKind::Tab,
            LINE_BREAK => ItemKind::LineBreak,
            OBJECT_CHAR if label.is_some() => ItemKind::Label,
            OBJECT_CHAR => ItemKind::Object,
            _ => ItemKind::Text,
        };
        let mut font = *memo
            .entry((shape_id, lang))
            .or_insert_with(|| fonts.resolve(doc.font_name(lang, cs.fonts[li]), cs.bold, cs.italic));
        if kind == ItemKind::Text && !c.is_whitespace() && !fonts.has_glyph(font.id, c) {
            if let Some(f) = fonts.fallback_for(c, cs.bold, cs.italic) {
                font = f;
            }
        }
        let mut size = cs.height as f32 * cs.rel_size[li] as f32 / 100.0;
        let mut rise = cs.offset[li] as f32 * size / 100.0;
        let script = if label.is_some_and(|l| l.superscript) { Script::Super } else { cs.script };
        match script {
            Script::Super => {
                rise += size * 0.35;
                size *= 0.7;
            }
            Script::Sub => {
                rise -= size * 0.15;
                size *= 0.7;
            }
            Script::Normal => {}
        }
        let scale_x = cs.ratio[li] as f32 / 100.0;
        let spacing = cs.spacing[li] as f32 * size / 100.0;
        let end = off + c.len_utf8();
        let object = (c == OBJECT_CHAR).then(|| {
            let index = obj_i;
            obj_i += 1;
            let size = if label.is_some() {
                None
            } else {
                let measured = sizes.iter().find(|s| s.index == index).map(|s| (s.width, s.height));
                measured.or_else(|| para.objects().get(index).and_then(|o| o.inline_size))
            };
            let (w, h) = size.unwrap_or((0, 0));
            let obj = para.objects().get(index);
            let glued = obj.is_some_and(|o| o.kind == firefly_model::ObjectKind::Table);
            let ascent = if label.is_some() { None } else { obj.and_then(|o| o.inline_ascent()).map(|a| a as f32) };
            ObjBox { index, width: w as f32, height: h as f32, glued, ascent }
        });
        let label = label.map(|l| l.text.clone());
        if let Some(last) = items.last_mut() {
            if kind == ItemKind::Text
                && last.kind == ItemKind::Text
                && last.range.end == off
                && last.shape == shape_id
                && last.font == font
                && last.size == size
                && last.scale_x == scale_x
                && last.spacing == spacing
                && last.rise == rise
            {
                last.range.end = end;
                continue;
            }
        }
        items.push(Item { range: off..end, kind, shape: shape_id, font, size, scale_x, spacing, rise, object, label });
    }
    items
}

fn shape_run(face: &crate::font::Face, s: &str, it: &Item, kern: bool, out: &mut Vec<Glyph>) -> f32 {
    let no_kern = [rustybuzz::Feature::new(Tag::from_bytes(b"kern"), 0, ..)];
    let mut buf = rustybuzz::UnicodeBuffer::new();
    buf.push_str(s);
    buf.set_direction(rustybuzz::Direction::LeftToRight);
    buf.guess_segment_properties();
    let feats: &[rustybuzz::Feature] = if kern { &[] } else { &no_kern };
    let shaped = rustybuzz::shape(&face.rb, feats, buf);
    let scale = it.size / face.upem;
    let sx = scale * it.scale_x;
    let mut x = 0.0;
    for (info, pos) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
        out.push(Glyph { id: info.glyph_id as u16, x: x + pos.x_offset as f32 * sx, y: pos.y_offset as f32 * scale });
        x += pos.x_advance as f32 * sx + it.spacing;
    }
    x
}

fn shape_items(text: &str, items: &[Item], doc: &Document, fonts: &FontSystem) -> (Vec<Glyph>, Vec<Cluster>) {
    let mut glyphs = Vec::with_capacity(text.len() / 2);
    let mut clusters = Vec::with_capacity(text.len() / 2);
    let no_kern = [rustybuzz::Feature::new(Tag::from_bytes(b"kern"), 0, ..)];
    for (ii, it) in items.iter().enumerate() {
        if let Some(label) = &it.label {
            let face = fonts.face(it.font.id);
            let g0 = glyphs.len();
            let width = shape_run(face, label, it, doc.char_shape(it.shape).use_kerning, &mut glyphs);
            clusters.push(Cluster { start: it.range.start, end: it.range.end, item: ii, glyphs: g0..glyphs.len(), width, flags: 0 });
            continue;
        }
        if it.kind != ItemKind::Text {
            let f = match it.kind {
                ItemKind::Tab => flags::TAB,
                ItemKind::LineBreak => flags::FORCED,
                _ => 0,
            };
            let g = glyphs.len();
            let width = it.object.map_or(0.0, |o| o.width);
            clusters.push(Cluster { start: it.range.start, end: it.range.end, item: ii, glyphs: g..g, width, flags: f });
            continue;
        }
        let face = fonts.face(it.font.id);
        let mut buf = rustybuzz::UnicodeBuffer::new();
        buf.push_str(&text[it.range.clone()]);
        buf.set_direction(rustybuzz::Direction::LeftToRight);
        buf.guess_segment_properties();
        let feats: &[rustybuzz::Feature] = if doc.char_shape(it.shape).use_kerning { &[] } else { &no_kern };
        let out = rustybuzz::shape(&face.rb, feats, buf);
        let font_space = doc.char_shape(it.shape).use_font_space;
        let scale = it.size / face.upem;
        let sx = scale * it.scale_x;
        let infos = out.glyph_infos();
        let pos = out.glyph_positions();
        let mut i = 0;
        while i < infos.len() {
            let cl = infos[i].cluster;
            let g0 = glyphs.len();
            let mut x = 0.0;
            let mut j = i;
            while j < infos.len() && infos[j].cluster == cl {
                glyphs.push(Glyph {
                    id: infos[j].glyph_id as u16,
                    x: x + pos[j].x_offset as f32 * sx,
                    y: pos[j].y_offset as f32 * scale,
                });
                x += pos[j].x_advance as f32 * sx;
                j += 1;
            }
            let start = it.range.start + cl as usize;
            let end = if j < infos.len() { it.range.start + infos[j].cluster as usize } else { it.range.end }.max(start);
            if !font_space && matches!(&text[start..end], " " | "\u{a0}") {
                x = it.size * 0.5 * it.scale_x;
            }
            clusters.push(Cluster { start, end, item: ii, glyphs: g0..glyphs.len(), width: x + it.spacing, flags: 0 });
            i = j;
        }
    }
    (glyphs, clusters)
}

fn is_space(c: char) -> bool {
    c == ' ' || c == '\u{3000}'
}

fn is_no_start(c: char) -> bool {
    matches!(
        c,
        ')' | ']' | '}' | ',' | '.' | '!' | '?' | ':' | ';' | '%' | '\u{00B0}' | '\u{00B7}' | '\u{2019}' | '\u{201D}'
            | '\u{2026}' | '\u{2103}' | '\u{3001}' | '\u{3002}' | '\u{3009}' | '\u{300B}' | '\u{300D}' | '\u{300F}'
            | '\u{3011}' | '\u{FF01}' | '\u{FF09}' | '\u{FF0C}' | '\u{FF0E}' | '\u{FF1A}' | '\u{FF1B}' | '\u{FF1F}'
    )
}

fn is_no_end(c: char) -> bool {
    matches!(
        c,
        '(' | '[' | '{' | '\u{2018}' | '\u{201C}' | '\u{3008}' | '\u{300A}' | '\u{300C}' | '\u{300E}' | '\u{3010}'
            | '\u{FF08}'
    )
}

fn can_break(a: char, b: char, ps: &ParaShape, by_char: bool) -> bool {
    if a == '\t' || a == LINE_BREAK {
        return true;
    }
    if is_space(b) || b == LINE_BREAK {
        return false;
    }
    if is_space(a) {
        return true;
    }
    if is_no_start(b) || is_no_end(a) {
        return false;
    }
    let la = Lang::classify(a);
    let lb = Lang::classify(b);
    let ideo = |l: Option<Lang>| matches!(l, Some(Lang::Hanja | Lang::Japanese));
    if ideo(la) || ideo(lb) {
        return true;
    }
    let korean = |l: Option<Lang>| l == Some(Lang::Hangul);
    if by_char && (korean(la) || korean(lb)) {
        return true;
    }
    if ps.latin_break == LatinBreak::BreakWord {
        return true;
    }
    a == '-' && b.is_alphanumeric()
}

fn mark_breaks(text: &str, items: &[Item], clusters: &mut [Cluster], ps: &ParaShape) {
    let n = clusters.len();
    let is_label = |c: &Cluster| items[c.item].kind == ItemKind::Label;
    let object = |c: &Cluster| (c.width > 0.0 && items[c.item].kind == ItemKind::Object).then(|| items[c.item].object).flatten();
    let boxed = |c: &Cluster| object(c).is_some_and(|o| o.glued);
    let loose = |c: &Cluster| object(c).is_some_and(|o| !o.glued);
    let by_char = ps.non_latin_break == NonLatinBreak::Char;
    for i in 0..n {
        let s = &text[clusters[i].start..clusters[i].end];
        let first = s.chars().next().unwrap_or(' ');
        let last = if is_label(&clusters[i]) { ')' } else { s.chars().next_back().unwrap_or(' ') };
        let mut f = clusters[i].flags;
        if is_space(first) {
            f |= flags::SPACE;
        }
        if first == '.' {
            f |= flags::POINT;
        }
        let can = |by_char: bool| match clusters.get(i + 1) {
            Some(next) if is_label(next) => false,
            Some(next) if boxed(next) => is_space(last) || last == '\t' || last == LINE_BREAK,
            Some(next) if loose(next) || loose(&clusters[i]) => true,
            Some(next) => can_break(last, text[next.start..].chars().next().unwrap_or(' '), ps, by_char),
            None => true,
        };
        if can(by_char) {
            f |= flags::BREAK_AFTER;
        }
        if if by_char { can(false) } else { f & flags::BREAK_AFTER != 0 } {
            f |= flags::WORD_AFTER;
        }
        clusters[i].flags = f;
    }
    for i in 1..n {
        if !boxed(&clusters[i]) || clusters[i - 1].flags & flags::BREAK_AFTER != 0 {
            continue;
        }
        for c in clusters[..i - 1].iter_mut().rev() {
            if c.flags & (flags::SPACE | flags::TAB | flags::FORCED) != 0 {
                break;
            }
            c.flags &= !(flags::BREAK_AFTER | flags::WORD_AFTER);
        }
    }
}

fn line_left(ps: &ParaShape, first: bool) -> f32 {
    let ml = ps.margin_left as f32;
    let ind = ps.indent as f32;
    if first { ml + ind.max(0.0) } else { ml + (-ind).max(0.0) }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WrapBox {
    pub y0: f32,
    pub y1: f32,
    pub left: f32,
    pub right: f32,
    pub hole: Option<(f32, f32)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Avoid {
    left: f32,
    right: f32,
    hole: Option<(f32, f32)>,
}

fn avoid_at(wraps: &[WrapBox], y0: f32, y1: f32) -> Avoid {
    let mut a = Avoid::default();
    for w in wraps.iter().filter(|w| w.y0 < y1.max(y0 + 0.5) && w.y1 > y0) {
        a.left = a.left.max(w.left);
        a.right = a.right.max(w.right);
        if let Some((h0, h1)) = w.hole {
            a.hole = Some(a.hole.map_or((h0, h1), |(x0, x1)| (x0.min(h0), x1.max(h1))));
        }
    }
    a
}

const MIN_SEGMENT: f32 = 1000.0;

fn segments(a: Avoid, ind: &Indents, first: bool, width: f32, mr: f32) -> ((f32, f32), Option<(f32, f32)>) {
    let Some((x0, x1)) = a.hole else { return ((a.left, a.right), None) };
    let room_a = x0 - (ind.left(first) + a.left);
    let room_b = width - a.right - mr - x1;
    let seg_a = (a.left, width - x0 - mr);
    let seg_b = |first: bool| (x1 - ind.left(first), a.right);
    match (room_a >= MIN_SEGMENT, room_b >= MIN_SEGMENT) {
        (true, true) => (seg_a, Some(seg_b(false))),
        (true, false) => (seg_a, None),
        (false, true) => (seg_b(first), None),
        (false, false) if room_a >= room_b => (seg_a, None),
        (false, false) => (seg_b(first), None),
    }
}
#[derive(Clone, Copy, Debug)]
struct Indents {
    first: f32,
    rest: f32,
}

impl Indents {
    fn plain(ps: &ParaShape) -> Indents {
        Indents { first: line_left(ps, true), rest: line_left(ps, false) }
    }

    fn left(&self, first: bool) -> f32 {
        if first { self.first } else { self.rest }
    }
}

fn build_head(
    para: &Paragraph,
    doc: &Document,
    fonts: &mut FontSystem,
    ps: &ParaShape,
    label: &HeadLabel,
) -> Option<(Indents, HeadRun)> {
    if label.text.is_empty() {
        return None;
    }
    let h = &label.head;
    let shape = h.char_shape.filter(|&s| (s as usize) < doc.char_shapes.len()).unwrap_or_else(|| para.shape_at(0));
    let tmp = Paragraph::from_text(&label.text, shape, 0, 0);
    let items = build_items(&tmp, doc, fonts, &[], &[]);
    let (glyphs, clusters) = shape_items(tmp.text(), &items, doc, fonts);
    let measured: f32 = clusters.iter().map(|c| c.width).sum();
    let size = items.iter().map(|i| i.size).fold(0.0, f32::max);
    let gap = match h.gap {
        HeadGap::Percent(p) => size * p as f32 / 100.0,
        HeadGap::Unit(u) => u as f32,
    };
    let region = if h.inst_width { measured + h.width_adjust as f32 } else { h.width_adjust as f32 }.max(measured);
    let start = line_left(ps, true);
    let x0 = start
        + match h.align {
            Align::Center => (region - measured) / 2.0,
            Align::Right => region - measured,
            _ => 0.0,
        };
    let mut xs = Vec::with_capacity(clusters.len() + 1);
    let mut x = x0;
    for c in &clusters {
        xs.push(x);
        x += c.width;
    }
    xs.push(x);
    let text_start = start + region + gap;
    let rest = if h.auto_indent { text_start } else { line_left(ps, false) };
    Some((Indents { first: text_start, rest }, HeadRun { text: label.text.clone(), items, glyphs, clusters, xs }))
}

struct Tabs {
    stops: Vec<TabStop>,
    auto_right: bool,
}

impl Tabs {
    fn of(doc: &Document, ps: &ParaShape) -> Tabs {
        match doc.tab_def(ps.tab_def) {
            Some(d) => Tabs { stops: d.stops.clone(), auto_right: d.auto_right },
            None => Tabs { stops: Vec::new(), auto_right: false },
        }
    }
}

fn tab_width(clusters: &[Cluster], i: usize, tabs: &Tabs, x: f32, col_right: f32) -> (f32, Option<LineShape>) {
    let rel = x;
    let stop = tabs.stops.iter().find(|s| s.pos as f32 > rel + 0.5).map(|s| (s.pos as f32, s.kind, s.leader));
    let stop = stop.or_else(|| tabs.auto_right.then_some((col_right, TabKind::Right, None)));
    let Some((target, kind, leader)) = stop.filter(|(t, ..)| *t > rel + 0.5) else { return (tab_advance(x), None) };
    let upto = |stop: u8| -> f32 { clusters[i + 1..].iter().take_while(|c| c.flags & (flags::TAB | flags::FORCED | stop) == 0).map(|c| c.width).sum() };
    let w = match kind {
        TabKind::Right => target - rel - upto(0),
        TabKind::Center => target - rel - upto(0) / 2.0,
        TabKind::Decimal => target - rel - upto(flags::POINT),
        TabKind::Left => target - rel,
    };
    (w.max(1.0), leader)
}

fn tab_advance(x: f32) -> f32 {
    let rel = x;
    let next = ((rel / DEFAULT_TAB).floor() + 1.0) * DEFAULT_TAB;
    (next - rel).max(1.0)
}

const MIN_LINE_WIDTH: f32 = 100.0;

struct Fit {
    end: usize,
    forced: bool,
    word: Option<WordCut>,
    avail: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct WordCut {
    pub end: usize,
    pub content: f32,
    pub spaces: usize,
    pub next: f32,
}

fn fit_line(
    clusters: &[Cluster],
    ps: &ParaShape,
    tabs: &Tabs,
    ind: &Indents,
    width: f32,
    start: usize,
    first: bool,
    extra: (f32, f32),
) -> Fit {
    let n = clusters.len();
    let left = ind.left(first) + extra.0;
    let width = width - extra.1;
    let avail = (width - left - ps.margin_right as f32).max(MIN_LINE_WIDTH);
    let mut x = 0.0f32;
    let mut last_break = None;
    let mut last_word: Option<(usize, f32, usize)> = None;
    let (mut content_x, mut spaces, mut content_spaces) = (0.0f32, 0usize, 0usize);
    let mut fit = Fit { end: n, forced: false, word: None, avail };
    for (i, c) in clusters.iter().enumerate().skip(start) {
        let w = if c.flags & flags::TAB != 0 { tab_width(clusters, i, tabs, left + x, width).0 } else { c.width };
        if c.flags & (flags::SPACE | flags::FORCED) == 0 && i > start && x + w > avail + 0.5 {
            fit.end = last_break.map_or(i, |b: usize| b + 1);
            fit.word = last_word.map(|(b, content, spaces)| {
                let mut next = 0.0;
                for c in &clusters[b + 1..] {
                    if c.flags & (flags::SPACE | flags::FORCED | flags::TAB) != 0 {
                        break;
                    }
                    next += c.width;
                    if c.flags & flags::WORD_AFTER != 0 {
                        break;
                    }
                }
                WordCut { end: b + 1, content, spaces, next }
            });
            break;
        }
        x += w;
        if c.flags & flags::SPACE != 0 {
            spaces += 1;
        } else if c.flags & flags::FORCED == 0 {
            content_x = x;
            content_spaces = spaces;
        }
        if c.flags & flags::FORCED != 0 {
            fit.end = i + 1;
            fit.forced = true;
            break;
        }
        if c.flags & flags::BREAK_AFTER != 0 {
            last_break = Some(i);
        }
        if c.flags & flags::WORD_AFTER != 0 {
            last_word = Some((i, content_x, content_spaces));
        }
    }
    fit
}

fn choose_end(ps: &ParaShape, clusters: &[Cluster], items: &[Item], fit: &Fit, start: usize) -> usize {
    let Some(cut) = fit.word else { return fit.end };
    if ps.non_latin_break != NonLatinBreak::Char || cut.end >= fit.end || cut.end <= start {
        return fit.end;
    }
    let size = clusters[start..fit.end].iter().map(|c| items[c.item].size).fold(0.0, f32::max);
    if prefer_word(&cut, fit.avail, size) { cut.end } else { fit.end }
}

const MAX_WORD_SLACK: f32 = 1.6;

fn prefer_word(cut: &WordCut, avail: f32, size: f32) -> bool {
    if cut.next > avail {
        return false;
    }
    avail - cut.content < MAX_WORD_SLACK * size
}

#[derive(Clone, Debug)]
struct LineFit {
    range: Range<usize>,
    forced: bool,
    extra: (f32, f32),
    second: Option<(usize, (f32, f32))>,
}

#[allow(clippy::too_many_arguments)]
fn fit_lines(
    para: &Paragraph,
    doc: &Document,
    clusters: &[Cluster],
    items: &[Item],
    ps: &ParaShape,
    tabs: &Tabs,
    ind: &Indents,
    width: f32,
    wraps: &[WrapBox],
) -> Vec<LineFit> {
    let n = clusters.len();
    let mr = ps.margin_right as f32;
    let fit_row = |start: usize, first: bool, av: Avoid| -> LineFit {
        let (ea, eb) = segments(av, ind, first, width, mr);
        let fit = fit_line(clusters, ps, tabs, ind, width, start, first, ea);
        let end = choose_end(ps, clusters, items, &fit, start);
        match eb {
            Some(eb) if !fit.forced && end < n => {
                let fb = fit_line(clusters, ps, tabs, ind, width, end, false, eb);
                let end_b = choose_end(ps, clusters, items, &fb, end);
                LineFit { range: start..end_b, forced: fb.forced, extra: ea, second: Some((end, eb)) }
            }
            _ => LineFit { range: start..end, forced: fit.forced, extra: ea, second: None },
        }
    };
    let mut out: Vec<LineFit> = Vec::new();
    let mut start = 0;
    let mut y = 0.0f32;
    while start < n {
        let first = out.is_empty();
        let mut av = Avoid::default();
        if !wraps.is_empty() {
            av = avoid_at(wraps, y, y + items[clusters[start].item].size);
        }
        let mut lf = fit_row(start, first, av);
        if !wraps.is_empty() {
            let (h, _, _) = line_metrics(para, doc, ps, items, &clusters[lf.range.clone()]);
            let again = avoid_at(wraps, y, y + h);
            if again != av {
                lf = fit_row(start, first, again);
            }
            y += line_metrics(para, doc, ps, items, &clusters[lf.range.clone()]).1;
        }
        start = lf.range.end;
        out.push(lf);
    }
    if out.last().is_none_or(|l| l.forced) {
        let av = if wraps.is_empty() { Avoid::default() } else { avoid_at(wraps, y, y + 1.0) };
        let (ea, _) = segments(av, ind, out.is_empty(), width, mr);
        out.push(LineFit { range: n..n, forced: false, extra: ea, second: None });
    }
    out
}
#[derive(Clone, Copy, Debug)]
pub struct LineProbe {
    pub char_end: usize,
    pub word: Option<(usize, f32, usize, f32)>,
    pub avail: f32,
    pub size: f32,
}

impl ParaLayout {
    pub fn probe_lines(para: &Paragraph, doc: &Document, fonts: &mut FontSystem, width: f32, starts: &[usize]) -> Vec<LineProbe> {
        let ps = doc.para_shape(para.para_shape);
        let text = para.text();
        let items = build_items(para, doc, fonts, &[], &[]);
        let (_, mut clusters) = shape_items(text, &items, doc, fonts);
        mark_breaks(text, &items, &mut clusters, ps);
        let tabs = Tabs::of(doc, ps);
        let at = |off: usize| clusters.iter().position(|c| c.start >= off).unwrap_or(clusters.len());
        let byte = |ci: usize| clusters.get(ci).map_or(text.len(), |c| c.start);
        starts
            .iter()
            .enumerate()
            .map(|(k, &s)| {
                let start = at(s);
                let fit = fit_line(&clusters, ps, &tabs, &Indents::plain(ps), width, start, k == 0, (0.0, 0.0));
                let size = clusters[start..fit.end.max(start)].iter().map(|c| items[c.item].size).fold(0.0, f32::max);
                let word =
                    fit.word.filter(|w| w.end < fit.end && w.end > start).map(|w| (byte(w.end), w.content, w.spaces, w.next));
                LineProbe { char_end: byte(fit.end), word, avail: fit.avail, size }
            })
            .collect()
    }
}

fn empty_line_height(para: &Paragraph, doc: &Document, offset: usize) -> f32 {
    let cs = doc.char_shape(para.shape_before(offset));
    cs.height as f32 * cs.rel_size[Lang::Hangul.idx()] as f32 / 100.0
}

fn line_metrics(para: &Paragraph, doc: &Document, ps: &ParaShape, items: &[Item], cls: &[Cluster]) -> (f32, f32, f32) {
    let start = cls.first().map_or(para.len(), |c| c.start);
    let mut h = 0.0f32;
    let mut text_h = 0.0f32;
    let mut base = 0.0f32;
    for c in cls {
        let it = &items[c.item];
        text_h = text_h.max(it.size);
        let (ih, ia) = match it.object {
            Some(o) if o.height > 0.0 => (o.height, o.ascent.unwrap_or(o.height * BASELINE_RATIO)),
            _ => (it.size, it.size * BASELINE_RATIO),
        };
        h = h.max(ih);
        base = base.max(ia);
    }
    if h <= 0.0 {
        h = empty_line_height(para, doc, start);
        text_h = h;
        base = h * BASELINE_RATIO;
    }
    let advance = match ps.line_spacing {
        LineSpacing::Percent(p) => h + (text_h * (p - 100) as f32 / 400.0).round() * 4.0,
        LineSpacing::Fixed(v) => v as f32,
        LineSpacing::BetweenLines(v) => h + v as f32,
        LineSpacing::AtLeast(v) => (v as f32).max(h),
    };
    (h, advance, base.min(h))
}

fn finish_lines(
    para: &Paragraph,
    doc: &Document,
    ps: &ParaShape,
    tabs: &Tabs,
    ind: &Indents,
    items: &[Item],
    clusters: &[Cluster],
    fits: Vec<LineFit>,
    width: f32,
) -> Vec<Line> {
    let count = fits.len();
    let mut lines = Vec::with_capacity(count);
    let mut y = 0.0;
    for (k, lf) in fits.into_iter().enumerate() {
        let last = k + 1 == count || lf.forced;
        let cr = lf.range.clone();
        let a_end = lf.second.map_or(cr.end, |(b, _)| b);
        let (mut xs, mut leaders) =
            place_segment(clusters, ps, tabs, cr.start..a_end, ind.left(k == 0) + lf.extra.0, width - lf.extra.1, last && lf.second.is_none());
        let mut gap = None;
        if let Some((b, eb)) = lf.second {
            let edge = width - lf.extra.1 - ps.margin_right as f32;
            let end_a = xs.pop().unwrap_or(0.0).min(edge).max(xs.last().copied().unwrap_or(0.0));
            let (xb, lb) = place_segment(clusters, ps, tabs, b..cr.end, ind.left(false) + eb.0, width - eb.1, last);
            gap = Some((b - cr.start, end_a));
            xs.extend(xb);
            leaders.extend(lb);
        }
        let cls = &clusters[cr.clone()];
        let start = cls.first().map_or(para.len(), |c| c.start);
        let end = cls.last().map_or(start, |c| c.end);
        let (h, advance, baseline) = line_metrics(para, doc, ps, items, cls);
        lines.push(Line { clusters: cr, start, end, y, height: h, baseline, advance, xs, forced: lf.forced, leaders, gap });
        y += advance;
    }
    lines
}

fn place_segment(
    clusters: &[Cluster],
    ps: &ParaShape,
    tabs: &Tabs,
    cr: Range<usize>,
    left: f32,
    width: f32,
    last: bool,
) -> (Vec<f32>, Vec<TabLeader>) {
    let avail = (width - left - ps.margin_right as f32).max(MIN_LINE_WIDTH);
    let cls = &clusters[cr.clone()];
    let mut ws = Vec::with_capacity(cls.len());
    let mut leader_shapes: Vec<Option<LineShape>> = Vec::with_capacity(cls.len());
    let mut x = 0.0;
    let mut has_tab = false;
    for c in cls {
        let w = if c.flags & flags::TAB != 0 {
            has_tab = true;
            let (w, leader) = tab_width(clusters, cr.start + ws.len(), tabs, left + x, width);
            leader_shapes.push(leader);
            w
        } else {
            leader_shapes.push(None);
            c.width
        };
        ws.push(w);
        x += w;
    }
    let mut content = cls.len();
    while content > 0 && cls[content - 1].flags & (flags::SPACE | flags::FORCED) != 0 {
        content -= 1;
    }
    let natural: f32 = ws[..content].iter().sum();
    let slack = (avail - natural).max(0.0);
    let spaces = cls[..content].iter().filter(|c| c.flags & flags::SPACE != 0).count();
    let gaps = content.saturating_sub(1);
    let spread = |by_space: bool| -> (f32, f32) {
        if by_space && spaces > 0 {
            (slack / spaces as f32, 0.0)
        } else if gaps > 0 {
            (0.0, slack / gaps as f32)
        } else {
            (0.0, 0.0)
        }
    };
    let mut x0 = left;
    let (per_space, per_gap) = match ps.align {
        Align::Justify if !last && !has_tab => spread(true),
        Align::Distribute if !has_tab => spread(false),
        Align::DistributeSpace if !has_tab => spread(true),
        Align::Center => {
            x0 += slack / 2.0;
            (0.0, 0.0)
        }
        Align::Right => {
            x0 += slack;
            (0.0, 0.0)
        }
        _ => (0.0, 0.0),
    };
    let mut xs = Vec::with_capacity(cls.len() + 1);
    let mut x = x0;
    for (j, c) in cls.iter().enumerate() {
        xs.push(x);
        x += ws[j];
        if j + 1 < content {
            if c.flags & flags::SPACE != 0 {
                x += per_space;
            }
            x += per_gap;
        }
    }
    xs.push(x);
    let leaders = leader_shapes
        .iter()
        .enumerate()
        .filter_map(|(j, l)| l.map(|shape| TabLeader { item: cls[j].item, x0: xs[j], x1: xs[j + 1], shape }))
        .collect();
    (xs, leaders)
}
#[cfg(test)]
mod tests {
    use super::*;

    fn layout(text: &str, edit: impl FnOnce(&mut ParaShape), width: f32) -> ParaLayout {
        let mut doc = Document::new();
        edit(&mut doc.para_shapes[0]);
        let para = Paragraph::from_text(text, 0, 0, 0);
        let mut fonts = FontSystem::new();
        ParaLayout::new(&para, &doc, &mut fonts, width)
    }

    fn line_texts<'a>(text: &'a str, l: &ParaLayout) -> Vec<&'a str> {
        l.lines.iter().map(|ln| &text[ln.start..ln.end]).collect()
    }

    fn numbered(text: &str, head: firefly_model::ParaHead, label: &str, width: f32) -> ParaLayout {
        let doc = Document::new();
        let para = Paragraph::from_text(text, 0, 0, 0);
        let mut fonts = FontSystem::new();
        let label = HeadLabel { text: label.to_string(), head };
        ParaLayout::with_objects(&para, &doc, &mut fonts, width, &[], &[], Some(&label))
    }

    fn outline_head() -> firefly_model::ParaHead {
        firefly_model::ParaHead::new(firefly_model::NumFormat::Digit, "^1.")
    }

    #[test]
    fn tab_stops_are_measured_from_the_column_edge() {
        let mut doc = Document::new();
        doc.tab_defs.push(firefly_model::TabDef {
            auto_right: false,
            stops: vec![firefly_model::TabStop { pos: 11338, kind: TabKind::Left, leader: None }],
        });
        let tab_def = (doc.tab_defs.len() - 1) as u16;
        let mut fonts = FontSystem::new();
        for margin in [0, 5669] {
            let mut ps = doc.para_shapes[0].clone();
            ps.tab_def = tab_def;
            ps.margin_left = margin;
            doc.para_shapes.push(ps);
            let mut p = Paragraph::new(0, (doc.para_shapes.len() - 1) as u16, 0);
            p.push_str("Base\tX40", 0);
            let l = ParaLayout::new(&p, &doc, &mut fonts, 40000.0);
            let x = l.x_of(0, "Base\t".len());
            assert!((x - 11338.0).abs() < 1.0, "여백 {margin}: {x}");
        }
    }
    #[test]
    fn decimal_tab_aligns_the_decimal_point() {
        let mut doc = Document::new();
        doc.tab_defs.push(firefly_model::TabDef {
            auto_right: false,
            stops: vec![firefly_model::TabStop { pos: 20000, kind: TabKind::Decimal, leader: None }],
        });
        let mut ps = doc.para_shapes[0].clone();
        ps.tab_def = (doc.tab_defs.len() - 1) as u16;
        doc.para_shapes.push(ps);
        let shape = (doc.para_shapes.len() - 1) as u16;
        let mut fonts = FontSystem::new();
        let point_x = |text: &str, fonts: &mut FontSystem| {
            let mut p = Paragraph::new(0, shape, 0);
            p.push_str(text, 0);
            let l = ParaLayout::new(&p, &doc, fonts, 40000.0);
            let off = text.find('.').unwrap_or(text.len());
            l.x_of(0, off)
        };
        let a = point_x("Price\t1.5", &mut fonts);
        let b = point_x("Price\t123.45", &mut fonts);
        let c = point_x("Price\t77", &mut fonts);
        assert!((a - 20000.0).abs() < 1.0 && (b - 20000.0).abs() < 1.0, "{a} {b}");
        assert!((c - 20000.0).abs() < 1.0, "소수점 없는 수는 탭 자리에서 끝남: {c}");
    }
    #[test]
    fn number_pushes_the_first_line_and_wrapped_lines_hang_under_the_text() {
        let text = "가나다라마바사아자차카타파하가나다라마바사아자차카타파하";
        let plain = layout(text, |_| {}, 9000.0);
        let l = numbered(text, outline_head(), "1.", 9000.0);
        let head = l.head.as_ref().expect("번호");
        let (num_w, size) = (head.xs[head.xs.len() - 1] - head.xs[0], head.items[0].size);
        assert!(num_w > 0.0 && head.xs[0] == 0.0);
        let shift = l.lines[0].xs[0] - plain.lines[0].xs[0];
        assert!((shift - (num_w + size * 0.5)).abs() < 0.5, "{shift} {num_w} {size}");
        assert!(l.lines.len() > plain.lines.len() - 1);
        assert!(l.lines.len() >= 2);
        assert!((l.lines[1].xs[0] - l.lines[0].xs[0]).abs() < 0.5);
        assert!(l.lines[0].end < plain.lines[0].end);
    }

    #[test]
    fn without_auto_indent_wrapped_lines_start_at_the_margin() {
        let text = "가나다라마바사아자차카타파하가나다라마바사아자차카타파하";
        let mut head = outline_head();
        head.auto_indent = false;
        let l = numbered(text, head, "1.", 9000.0);
        assert!(l.lines[0].xs[0] > 0.0);
        assert_eq!(l.lines[1].xs[0], 0.0);
    }

    #[test]
    fn number_alignment_and_fixed_width_region() {
        let text = "글";
        let mut head = outline_head();
        head.inst_width = false;
        head.width_adjust = 3000;
        head.gap = firefly_model::HeadGap::Unit(200);
        head.align = Align::Right;
        let l = numbered(text, head, "1.", 20000.0);
        let run = l.head.as_ref().unwrap();
        let num_w = run.xs[run.xs.len() - 1] - run.xs[0];
        assert!((run.xs[0] - (3000.0 - num_w)).abs() < 0.5);
        assert!((l.lines[0].xs[0] - 3200.0).abs() < 0.5);
    }

    #[test]
    fn caret_in_an_empty_numbered_paragraph_sits_after_the_number() {
        let l = numbered("", outline_head(), "1.", 20000.0);
        assert_eq!(l.lines.len(), 1);
        assert!(l.x_of(0, 0) > 0.0);
    }

    #[test]
    fn empty_label_draws_nothing() {
        let l = numbered("글", outline_head(), "", 20000.0);
        assert!(l.head.is_none());
        assert_eq!(l.lines[0].xs[0], 0.0);
    }

    #[test]
    fn empty_paragraph_has_one_line() {
        let l = layout("", |_| {}, 40000.0);
        assert_eq!(l.lines.len(), 1);
        assert_eq!(l.lines[0].height, 1000.0);
        assert_eq!(l.height, 1600.0);
    }

    #[test]
    fn wraps_by_word_in_keep_word_mode() {
        let text = "가나다 라마바 사아자 차카타 파하";
        let l = layout(text, |ps| ps.non_latin_break = NonLatinBreak::Word, 4500.0);
        assert!(l.lines.len() > 1);
        for t in line_texts(text, &l) {
            assert!(t.ends_with(' ') || text.ends_with(t), "{t:?}");
        }
    }

    fn glyph_widths() -> (f32, f32) {
        let l = layout("가 가", |_| {}, 100000.0);
        (l.clusters[0].width, l.clusters[1].width)
    }

    #[test]
    fn char_mode_pushes_the_word_when_spaces_can_absorb_the_gap() {
        let (w, sp) = glyph_widths();
        let size = Document::new().char_shapes[0].height as f32;
        let width = 4.0 * w + 3.0 * sp + 1.55 * size;
        assert!(width >= 5.0 * w + 4.0 * sp, "글자 규칙이면 '마'가 들어가는 폭");
        let text = "가 나 다 라 마바사아자";
        let l = layout(text, |_| {}, width);
        assert_eq!(line_texts(text, &l)[0], "가 나 다 라 ", "{:?}", line_texts(text, &l));
    }

    #[test]
    fn char_mode_breaks_inside_a_word_when_the_gap_is_large() {
        let (w, sp) = glyph_widths();
        let text = "가나 다라마바사 아자";
        let l = layout(text, |_| {}, 6.5 * w + sp);
        assert_eq!(line_texts(text, &l)[0], "가나 다라마바", "{:?}", line_texts(text, &l));
        let l = layout(text, |ps| ps.non_latin_break = NonLatinBreak::Word, 6.5 * w + sp);
        assert_eq!(line_texts(text, &l)[0], "가나 ", "{:?}", line_texts(text, &l));
    }

    #[test]
    fn char_mode_fills_the_line_when_the_next_word_is_longer_than_a_line() {
        let (w, sp) = glyph_widths();
        let text = "가 나다라마바사아자차카타파하";
        let l = layout(text, |_| {}, 6.0 * w + sp);
        assert_eq!(line_texts(text, &l)[0], "가 나다라마바", "{:?}", line_texts(text, &l));
    }

    #[test]
    fn breaks_by_char_in_break_word_mode() {
        let text = "가나다라마바사아자차카타파하";
        let l = layout(text, |ps| ps.non_latin_break = NonLatinBreak::Char, 4500.0);
        assert!(l.lines.len() > 1);
        assert_eq!(l.lines.iter().map(|ln| ln.end - ln.start).sum::<usize>(), text.len());
    }

    #[test]
    fn justify_fills_width() {
        let text = "가나다 라마바 사아자 차카타 파하 가나다 라마바";
        let width = 9000.0;
        let l = layout(text, |_| {}, width);
        let first = &l.lines[0];
        let content_end = first
            .clusters
            .clone()
            .enumerate()
            .filter(|&(_, ci)| l.clusters[ci].flags & flags::SPACE == 0)
            .map(|(j, _)| first.xs[j + 1])
            .fold(0.0, f32::max);
        assert!((content_end - width).abs() < 1.0, "{content_end}");
    }

    #[test]
    fn forced_line_break_and_caret_lines() {
        let text = "첫 줄\n둘째 줄";
        let l = layout(text, |_| {}, 40000.0);
        assert_eq!(l.lines.len(), 2);
        assert!(l.lines[0].forced);
        let nl = text.find('\n').unwrap();
        assert_eq!(l.line_of(nl, false), 0);
        assert_eq!(l.line_of(nl + 1, false), 1);
        assert_eq!(l.line_end(0), (nl, false));
    }

    #[test]
    fn word_stays_glued_to_a_wide_inline_object() {
        use firefly_model::{Object, ObjectKind};
        use std::sync::Arc;
        let mut fonts = FontSystem::new();
        for mode in [NonLatinBreak::Word, NonLatinBreak::Char] {
            let mut doc = Document::new();
            doc.para_shapes[0].non_latin_break = mode;
            let mut para = Paragraph::from_text("가나다 라마바", 0, 0, 0);
            let width = 40000.0;
            let table = Object { inline_size: Some((width as i32, 3000)), ..Object::new(ObjectKind::Table) };
            para.push_object(Arc::new(table), 0);
            let l = ParaLayout::new(&para, &doc, &mut fonts, width);
            let text = para.text();
            let obj = &text[text.len() - OBJECT_CHAR.len_utf8()..];
            assert_eq!(line_texts(text, &l), ["가나다 ", "라마바", obj], "{mode:?}");
        }
    }

    #[test]
    fn picture_moves_to_next_line_alone() {
        use firefly_model::{Object, ObjectKind};
        use std::sync::Arc;
        let mut fonts = FontSystem::new();
        let doc = Document::new();
        let mut para = Paragraph::from_text("가나다 라마바", 0, 0, 0);
        let width = 40000.0;
        let pic = Object { inline_size: Some((36000, 3000)), ..Object::new(ObjectKind::Picture) };
        para.push_object(Arc::new(pic), 0);
        let l = ParaLayout::new(&para, &doc, &mut fonts, width);
        let text = para.text();
        let obj = &text[text.len() - OBJECT_CHAR.len_utf8()..];
        assert_eq!(line_texts(text, &l), ["가나다 라마바", obj]);
    }

    fn tab_doc(stops: Vec<TabStop>, auto_right: bool) -> Document {
        let mut doc = Document::new();
        doc.tab_defs.push(firefly_model::TabDef { auto_right, stops });
        doc
    }

    #[test]
    fn tab_stops_place_text_and_the_right_tab_ends_at_its_position() {
        let mut fonts = FontSystem::new();
        let doc = tab_doc(vec![TabStop { pos: 10000, kind: TabKind::Left, leader: None }], false);
        let para = Paragraph::from_text("가\t나", 0, 0, 0);
        let l = ParaLayout::new(&para, &doc, &mut fonts, 30000.0);
        let line = &l.lines[0];
        assert!((line.xs[2] - 10000.0).abs() < 1.0, "{:?}", line.xs);
        assert!(line.leaders.is_empty());
        let doc = tab_doc(vec![TabStop { pos: 20000, kind: TabKind::Right, leader: Some(LineShape::Dot) }], false);
        let para = Paragraph::from_text("목차\t123", 0, 0, 0);
        let l = ParaLayout::new(&para, &doc, &mut fonts, 30000.0);
        let line = &l.lines[0];
        assert!((*line.xs.last().unwrap() - 20000.0).abs() < 1.0, "{:?}", line.xs);
        assert_eq!(line.leaders.len(), 1);
        let ld = line.leaders[0];
        assert!(ld.x0 > 1000.0 && (ld.x1 - line.xs[3]).abs() < 1.0 && ld.shape == LineShape::Dot, "{ld:?}");
        let para = Paragraph::from_text(&format!("{}\t카", "가".repeat(25)), 0, 0, 0);
        let l = ParaLayout::new(&para, &doc, &mut fonts, 60000.0);
        assert!(l.lines[0].leaders.is_empty());
        let doc = tab_doc(Vec::new(), true);
        let para = Paragraph::from_text("끝\t9", 0, 0, 0);
        let l = ParaLayout::new(&para, &doc, &mut fonts, 30000.0);
        assert!((*l.lines[0].xs.last().unwrap() - 30000.0).abs() < 1.0, "{:?}", l.lines[0].xs);
    }

    #[test]
    fn hit_test_round_trip() {
        let text = "abc 가나다";
        let l = layout(text, |_| {}, 40000.0);
        for (off, _) in text.char_indices() {
            let x = l.x_of(0, off);
            assert_eq!(l.offset_at_x(0, x + 1.0).0, off);
        }
    }
}
