use std::any::Any;
use std::fmt;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{
    BinItem, BorderFill, Bullet, CharShape, Drawing, Equation, FontFace, Heading, HeadingKind, HwpUnit, Field, Lang, NoteDef, NumKind,
    NumStyle, Numbering, PageNumber, PageSide, ParaShape, Picture, Placement, Style, StyleKind, Table, TabDef, mm,
};

pub const OBJECT_CHAR: char = '\u{FFFC}';
pub const LINE_BREAK: char = '\n';

static NEXT_STAMP: AtomicU64 = AtomicU64::new(1);

fn stamp() -> u64 {
    NEXT_STAMP.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ParaId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    pub start: usize,
    pub shape: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StoryId(pub u32);

#[derive(Clone, Debug)]
pub struct Story {
    pub paras: Vec<Paragraph>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectKind {
    Table,
    Picture,
    Drawing,
    Equation,
    Control,
    Marker,
    HeaderFooter { footer: bool, pages: PageSide, story: StoryId },
    Note { endnote: bool, story: StoryId },
    PageNum(PageNumber),
    NewPageNum(u32),
    Columns(ColumnDef),
    AutoNum { kind: NumKind, style: NumStyle, num: u32 },
    Field { end: bool, id: u32 },
    Bookmark,
}

impl ObjectKind {
    pub fn story(self) -> Option<StoryId> {
        match self {
            ObjectKind::HeaderFooter { story, .. } | ObjectKind::Note { story, .. } => Some(story),
            _ => None,
        }
    }
}

pub struct Object {
    pub kind: ObjectKind,
    pub inline_size: Option<(HwpUnit, HwpUnit)>,
    pub table: Option<Box<Table>>,
    pub picture: Option<Box<Picture>>,
    pub drawing: Option<Box<Drawing>>,
    pub field: Option<Box<Field>>,
    pub equation: Option<Box<Equation>>,
    pub ole: Option<Box<crate::Ole>>,
    pub caption: Option<Box<crate::Caption>>,
    pub raw: Arc<dyn Any + Send + Sync>,
}

impl Object {
    pub fn new(kind: ObjectKind) -> Self {
        Object {
            kind,
            inline_size: None,
            table: None,
            picture: None,
            drawing: None,
            field: None,
            equation: None,
            ole: None,
            caption: None,
            raw: Arc::new(()),
        }
    }

    pub fn with_caption(&self, caption: Option<crate::Caption>) -> Self {
        Object {
            kind: self.kind,
            inline_size: self.inline_size,
            table: self.table.clone(),
            picture: self.picture.clone(),
            drawing: self.drawing.clone(),
            field: self.field.clone(),
            equation: self.equation.clone(),
            ole: self.ole.clone(),
            caption: caption.map(Box::new),
            raw: self.raw.clone(),
        }
    }

    pub fn new_equation(eq: Equation) -> Self {
        Object { inline_size: Some(eq.outer()), equation: Some(Box::new(eq)), ..Object::new(ObjectKind::Equation) }
    }

    pub fn with_equation(&self, eq: Equation) -> Self {
        Object { raw: self.raw.clone(), caption: self.caption.clone(), ..Object::new_equation(eq) }
    }

    pub fn inline_ascent(&self) -> Option<HwpUnit> {
        self.equation.as_ref().filter(|e| e.place.inline).map(|e| e.ascent())
    }

    pub fn new_field_start(id: u32, field: Field) -> Self {
        Object { field: Some(Box::new(field)), ..Object::new(ObjectKind::Field { end: false, id }) }
    }

    pub fn new_bookmark(name: &str) -> Self {
        Object { field: Some(Box::new(Field::bookmark(name))), ..Object::new(ObjectKind::Bookmark) }
    }

    pub fn new_table(table: Table) -> Self {
        Object { table: Some(Box::new(table)), ..Object::new(ObjectKind::Table) }
    }

    pub fn with_table(&self, table: Table) -> Self {
        Object {
            inline_size: self.inline_size,
            table: Some(Box::new(table)),
            caption: self.caption.clone(),
            raw: self.raw.clone(),
            ..Object::new(self.kind)
        }
    }

    pub fn new_picture(pic: Picture) -> Self {
        Object { inline_size: pic.place.inline.then(|| pic.outer()), picture: Some(Box::new(pic)), ..Object::new(ObjectKind::Picture) }
    }

    pub fn with_picture(&self, pic: Picture) -> Self {
        Object { raw: self.raw.clone(), caption: self.caption.clone(), ..Object::new_picture(pic) }
    }

    pub fn new_drawing(d: Drawing) -> Self {
        Object { inline_size: d.place.inline.then(|| d.outer()), drawing: Some(Box::new(d)), ..Object::new(ObjectKind::Drawing) }
    }

    pub fn with_drawing(&self, d: Drawing) -> Self {
        Object { raw: self.raw.clone(), caption: self.caption.clone(), ..Object::new_drawing(d) }
    }

    pub fn placement(&self) -> Option<Placement> {
        self.table
            .as_ref()
            .map(|t| t.place)
            .or(self.picture.as_ref().map(|p| p.place))
            .or(self.drawing.as_ref().map(|d| d.place))
            .or(self.ole.as_ref().map(|x| x.place))
    }

    pub fn visible(&self) -> bool {
        matches!(self.kind, ObjectKind::Note { .. } | ObjectKind::AutoNum { .. })
            || self.inline_size.is_some()
            || self.placement().is_some_and(|p| p.inline)
    }

    pub fn stories(&self) -> impl Iterator<Item = StoryId> + '_ {
        self.kind
            .story()
            .into_iter()
            .chain(self.table.iter().flat_map(|t| t.stories()))
            .chain(self.drawing.iter().flat_map(|d| d.stories()))
            .chain(self.caption.iter().map(|c| c.story))
    }
}

impl fmt::Debug for Object {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Object")
            .field("kind", &self.kind)
            .field("inline_size", &self.inline_size)
            .field("table", &self.table)
            .field("picture", &self.picture)
            .field("drawing", &self.drawing)
            .field("field", &self.field)
            .field("equation", &self.equation)
            .field("ole", &self.ole)
            .field("caption", &self.caption)
            .finish()
    }
}

#[derive(Clone, Debug)]
pub struct Paragraph {
    id: ParaId,
    rev: u64,
    text: String,
    runs: Vec<Run>,
    objects: Vec<Arc<Object>>,
    pub para_shape: u16,
    pub style: u16,
    pub page_break: bool,
    pub column_break: bool,
}

impl Paragraph {
    pub fn new(char_shape: u16, para_shape: u16, style: u16) -> Self {
        Paragraph {
            id: ParaId(stamp()),
            rev: stamp(),
            text: String::new(),
            runs: vec![Run { start: 0, shape: char_shape }],
            objects: Vec::new(),
            para_shape,
            style,
            page_break: false,
            column_break: false,
        }
    }

    pub fn from_text(text: &str, char_shape: u16, para_shape: u16, style: u16) -> Self {
        let mut p = Self::new(char_shape, para_shape, style);
        p.text.push_str(text);
        p
    }

    pub fn id(&self) -> ParaId {
        self.id
    }

    pub fn duplicate(&self) -> Paragraph {
        Paragraph { id: ParaId(stamp()), rev: stamp(), ..self.clone() }
    }

    pub fn rev(&self) -> u64 {
        self.rev
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn runs(&self) -> &[Run] {
        &self.runs
    }

    pub fn objects(&self) -> &[Arc<Object>] {
        &self.objects
    }

    pub fn field_paired(&self, i: usize) -> bool {
        let Some(ObjectKind::Field { end, id }) = self.objects.get(i).map(|o| o.kind) else { return true };
        let partner = |o: &Arc<Object>| o.kind == ObjectKind::Field { end: !end, id };
        if end { self.objects[..i].iter().any(partner) } else { self.objects[i + 1..].iter().any(partner) }
    }

    pub fn object_index(&self, offset: usize) -> usize {
        self.text[..offset].matches(OBJECT_CHAR).count()
    }

    pub fn object_at(&self, offset: usize) -> Option<&Arc<Object>> {
        if self.text[offset..].starts_with(OBJECT_CHAR) { self.objects.get(self.object_index(offset)) } else { None }
    }

    pub fn segments_iter(&self) -> impl Iterator<Item = (usize, usize, u16)> + '_ {
        let n = self.runs.len();
        (0..n).map(move |i| {
            let end = if i + 1 < n { self.runs[i + 1].start } else { self.text.len() };
            (self.runs[i].start, end, self.runs[i].shape)
        })
    }

    pub fn push_str(&mut self, s: &str, shape: u16) {
        self.insert(self.text.len(), s, shape);
    }

    pub fn push_object(&mut self, obj: Arc<Object>, shape: u16) {
        self.insert_object(self.text.len(), obj, shape);
    }

    pub fn insert_object(&mut self, offset: usize, obj: Arc<Object>, shape: u16) {
        let k = self.object_index(offset);
        let mut buf = [0u8; 4];
        self.insert_raw(offset, OBJECT_CHAR.encode_utf8(&mut buf), shape);
        self.objects.insert(k, obj);
    }

    pub fn replace_object(&mut self, k: usize, obj: Arc<Object>) {
        self.objects[k] = obj;
        self.touch();
    }

    pub fn objects_with_offsets(&self) -> impl Iterator<Item = (usize, &Arc<Object>)> + '_ {
        self.text.match_indices(OBJECT_CHAR).map(|(i, _)| i).zip(self.objects.iter())
    }

    pub fn len(&self) -> usize {
        self.text.len()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn shape_at(&self, offset: usize) -> u16 {
        let i = self.runs.partition_point(|r| r.start <= offset);
        self.runs[i.saturating_sub(1)].shape
    }

    pub fn shape_before(&self, offset: usize) -> u16 {
        if offset == 0 { self.shape_at(0) } else { self.shape_at(offset - 1) }
    }

    fn segments(&self) -> Vec<(usize, usize, u16)> {
        self.segments_iter().collect()
    }

    fn set_segments(&mut self, mut segs: Vec<(usize, usize, u16)>, fallback: u16) {
        segs.sort_by_key(|s| s.0);
        let mut runs: Vec<Run> = Vec::with_capacity(segs.len());
        for (s, e, shape) in segs {
            if e <= s {
                continue;
            }
            if runs.last().is_some_and(|r| r.shape == shape) {
                continue;
            }
            runs.push(Run { start: s, shape });
        }
        if runs.is_empty() {
            runs.push(Run { start: 0, shape: fallback });
        }
        runs[0].start = 0;
        self.runs = runs;
    }

    fn touch(&mut self) {
        self.rev = stamp();
    }

    pub fn insert(&mut self, offset: usize, s: &str, shape: u16) {
        debug_assert!(!s.contains(OBJECT_CHAR), "개체 문자는 insert_object로 넣는다");
        self.insert_raw(offset, s, shape);
    }

    fn insert_raw(&mut self, offset: usize, s: &str, shape: u16) {
        if s.is_empty() {
            return;
        }
        let n = s.len();
        let mut segs = Vec::with_capacity(self.runs.len() + 2);
        if !self.text.is_empty() {
            for (a, b, sh) in self.segments() {
                if b <= offset {
                    segs.push((a, b, sh));
                } else if a >= offset {
                    segs.push((a + n, b + n, sh));
                } else {
                    segs.push((a, offset, sh));
                    segs.push((offset + n, b + n, sh));
                }
            }
        }
        segs.push((offset, offset + n, shape));
        self.text.insert_str(offset, s);
        self.set_segments(segs, shape);
        self.touch();
    }

    pub fn delete(&mut self, range: Range<usize>) {
        if range.is_empty() {
            return;
        }
        let fallback = self.shape_at(range.start);
        let n = range.len();
        let shift = |x: usize| {
            if x <= range.start {
                x
            } else if x <= range.end {
                range.start
            } else {
                x - n
            }
        };
        let segs = self.segments().into_iter().map(|(a, b, sh)| (shift(a), shift(b), sh)).collect();
        let k = self.object_index(range.start);
        let removed = self.text[range.clone()].matches(OBJECT_CHAR).count();
        self.objects.drain(k..k + removed);
        self.text.replace_range(range, "");
        self.set_segments(segs, fallback);
        self.touch();
    }

    pub fn split_off(&mut self, offset: usize) -> Paragraph {
        let tail_fallback = self.shape_at(offset);
        let head_fallback = self.shape_before(offset);
        let segs = self.segments();

        let mut tail = Paragraph::new(tail_fallback, self.para_shape, self.style);
        tail.objects = self.objects.split_off(self.object_index(offset));
        tail.text = self.text[offset..].to_string();
        let tail_segs = segs
            .iter()
            .filter(|s| s.1 > offset)
            .map(|&(a, b, sh)| (a.max(offset) - offset, b - offset, sh))
            .collect();
        tail.set_segments(tail_segs, tail_fallback);

        let head_segs = segs.iter().filter(|s| s.0 < offset).map(|&(a, b, sh)| (a, b.min(offset), sh)).collect();
        self.text.truncate(offset);
        self.set_segments(head_segs, head_fallback);
        self.touch();
        tail
    }

    pub fn append(&mut self, other: Paragraph) {
        if other.text.is_empty() {
            return;
        }
        if self.text.is_empty() {
            self.text = other.text;
            self.runs = other.runs;
            self.objects = other.objects;
            self.touch();
            return;
        }
        let off = self.text.len();
        let mut segs = self.segments();
        segs.extend(other.segments().into_iter().map(|(a, b, sh)| (a + off, b + off, sh)));
        self.text.push_str(&other.text);
        self.objects.extend(other.objects);
        let fallback = self.runs[0].shape;
        self.set_segments(segs, fallback);
        self.touch();
    }

    pub fn map_shapes(&mut self, range: Range<usize>, mut f: impl FnMut(u16) -> u16) {
        if self.text.is_empty() {
            self.runs[0].shape = f(self.runs[0].shape);
            self.touch();
            return;
        }
        let mut segs = Vec::with_capacity(self.runs.len() + 2);
        for (a, b, sh) in self.segments() {
            let cuts = [a, range.start.clamp(a, b), range.end.clamp(a, b), b];
            for w in cuts.windows(2) {
                let (s, e) = (w[0], w[1]);
                if e > s {
                    let inside = s >= range.start && e <= range.end;
                    segs.push((s, e, if inside { f(sh) } else { sh }));
                }
            }
        }
        let fallback = self.runs[0].shape;
        self.set_segments(segs, fallback);
        self.touch();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageMargin {
    pub left: HwpUnit,
    pub right: HwpUnit,
    pub top: HwpUnit,
    pub bottom: HwpUnit,
    pub header: HwpUnit,
    pub footer: HwpUnit,
    pub gutter: HwpUnit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColumnDef {
    pub count: u8,
    pub gap: HwpUnit,
    pub line: bool,
    pub sizes: Option<ColSizes>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColSizes(pub [u16; 2 * MAX_SIZED_COLUMNS - 1]);

pub const MAX_SIZED_COLUMNS: usize = 8;

impl ColSizes {
    pub fn new(count: usize, vals: &[u16]) -> Option<ColSizes> {
        if count < 2 || count > MAX_SIZED_COLUMNS || vals.len() < 2 * count - 1 {
            return None;
        }
        let mut a = [0u16; 2 * MAX_SIZED_COLUMNS - 1];
        a[..2 * count - 1].copy_from_slice(&vals[..2 * count - 1]);
        let w_sum: u32 = (0..count).map(|k| a[2 * k] as u32).sum();
        (w_sum > 0).then_some(ColSizes(a))
    }
}

impl Default for ColumnDef {
    fn default() -> Self {
        ColumnDef { count: 1, gap: 0, line: false, sizes: None }
    }
}

impl ColumnDef {
    pub fn even(count: u8, gap: HwpUnit, line: bool) -> ColumnDef {
        ColumnDef { count, gap, line, sizes: None }
    }

    pub fn size_ratios(&self) -> Option<&[u16]> {
        let n = self.count as usize;
        self.sizes.as_ref().filter(|_| (2..=MAX_SIZED_COLUMNS).contains(&n)).map(|s| &s.0[..2 * n - 1])
    }

    pub fn column(&self, body_w: f32, k: usize) -> (f32, f32) {
        let min_w = 1000.0_f32.min(body_w);
        if let Some(r) = self.size_ratios() {
            let sum: f32 = r.iter().map(|&v| v as f32).sum();
            let scale = body_w / sum.max(1.0);
            let k = k.min(self.count as usize - 1);
            let left: f32 = r[..2 * k].iter().map(|&v| v as f32).sum::<f32>() * scale;
            return (left, (r[2 * k] as f32 * scale).max(min_w));
        }
        let n = self.count.max(1) as f32;
        let w = ((body_w - (n - 1.0) * self.gap.max(0) as f32) / n).max(min_w);
        (k as f32 * (w + self.gap.max(0) as f32), w)
    }

    pub fn width_of(&self, body_w: f32, k: usize) -> f32 {
        self.column(body_w, k).1
    }

    pub fn max_width(&self, body_w: f32) -> f32 {
        (0..self.count.max(1) as usize).map(|k| self.width_of(body_w, k)).fold(0.0, f32::max)
    }

    pub fn rule_x(&self, body_w: f32, k: usize) -> f32 {
        let (l0, w0) = self.column(body_w, k - 1);
        let (l1, _) = self.column(body_w, k);
        (l0 + w0 + l1) / 2.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageDef {
    pub width: HwpUnit,
    pub height: HwpUnit,
    pub landscape: bool,
    pub margin: PageMargin,
    pub columns: ColumnDef,
}

impl PageDef {
    pub fn a4() -> Self {
        PageDef {
            width: 59528,
            height: 84188,
            landscape: false,
            margin: PageMargin {
                left: mm(30.0),
                right: mm(30.0),
                top: mm(20.0),
                bottom: mm(15.0),
                header: mm(15.0),
                footer: mm(15.0),
                gutter: 0,
            },
            columns: ColumnDef::default(),
        }
    }

    pub fn size(&self) -> (HwpUnit, HwpUnit) {
        if self.landscape { (self.height, self.width) } else { (self.width, self.height) }
    }

    pub fn body(&self) -> (HwpUnit, HwpUnit, HwpUnit, HwpUnit) {
        let (w, h) = self.size();
        let m = &self.margin;
        let x = m.left as i64 + m.gutter as i64;
        let y = m.top as i64 + m.header as i64;
        let clamp = |v: i64| v.clamp(i32::MIN as i64, i32::MAX as i64) as HwpUnit;
        (clamp(x), clamp(y), clamp(w as i64 - x - m.right as i64).max(1000), clamp(h as i64 - y - m.bottom as i64 - m.footer as i64).max(1000))
    }
}

#[derive(Clone, Debug)]
pub struct Section {
    pub page: PageDef,
    pub notes: NoteDef,
    pub start_page: u32,
    pub paras: Vec<Paragraph>,
    pub origin: Option<usize>,
    pub view: SectionView,
}

impl Section {
    pub fn new(page: PageDef, paras: Vec<Paragraph>) -> Self {
        Section { page, notes: NoteDef::default(), start_page: 0, paras, origin: None, view: SectionView::default() }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SectionView {
    pub hide_first_header: bool,
    pub hide_first_footer: bool,
    pub hide_first_master: bool,
    pub hide_first_page_num: bool,
    pub hide_empty_line: bool,
}

#[derive(Clone)]
pub struct Source(pub Arc<dyn Any + Send + Sync>);

impl fmt::Debug for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Source(..)")
    }
}

#[derive(Clone, Debug)]
pub struct Document {
    pub fonts: [Vec<FontFace>; Lang::COUNT],
    pub char_shapes: Vec<CharShape>,
    pub para_shapes: Vec<ParaShape>,
    pub styles: Vec<Style>,
    pub tab_defs: Vec<TabDef>,
    pub border_fills: Vec<BorderFill>,
    pub bin_data: Vec<BinItem>,
    pub numberings: Vec<Numbering>,
    pub bullets: Vec<Bullet>,
    pub outline: u16,
    pub sections: Vec<Section>,
    pub stories: Vec<Story>,
    pub source: Option<Source>,
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

impl Document {
    pub fn new() -> Self {
        let fonts = std::array::from_fn(|_| {
            vec![FontFace { name: "함초롬바탕".into() }, FontFace { name: "함초롬돋움".into() }]
        });
        let style = Style {
            name: "바탕글".into(),
            eng_name: "Normal".into(),
            kind: StyleKind::Para,
            para_shape: 0,
            char_shape: 0,
            next_style: 0,
        };
        let (mut char_shapes, mut para_shapes, mut styles) = (vec![CharShape::default()], vec![ParaShape::default()], vec![style]);
        let presets: [(&str, &str, i32, bool, i32, i32, i32, i32); 7] = [
            ("본문", "Body", 1000, false, 0, 0, 0, 160),
            ("개요 1", "Outline 1", 1500, true, 1000, 1000, 400, 160),
            ("개요 2", "Outline 2", 1300, true, 2000, 600, 300, 160),
            ("개요 3", "Outline 3", 1200, true, 3000, 400, 200, 160),
            ("쪽 번호", "Page Number", 900, false, 0, 0, 0, 130),
            ("머리말", "Header", 900, false, 0, 0, 0, 150),
            ("각주", "Footnote", 900, false, 0, 0, 0, 130),
        ];
        for (name, eng, size, bold, left, before, after, spacing) in presets {
            let heading = eng.starts_with("Outline");
            let level = eng.strip_prefix("Outline ").and_then(|n| n.parse::<u8>().ok()).map_or(0, |n| n.saturating_sub(1));
            char_shapes.push(CharShape { height: size, bold, fonts: if heading { [1; Lang::COUNT] } else { [0; Lang::COUNT] }, ..CharShape::default() });
            para_shapes.push(ParaShape {
                heading: if heading { Heading { kind: HeadingKind::Outline, id: 0, level } } else { Heading::default() },
                margin_left: left,
                space_before: before,
                space_after: after,
                line_spacing: crate::LineSpacing::Percent(spacing),
                keep_with_next: heading,
                ..ParaShape::default()
            });
            styles.push(Style {
                name: name.into(),
                eng_name: eng.into(),
                kind: StyleKind::Para,
                para_shape: (para_shapes.len() - 1) as u16,
                char_shape: (char_shapes.len() - 1) as u16,
                next_style: 0,
            });
        }
        Document {
            fonts,
            char_shapes,
            para_shapes,
            styles,
            tab_defs: Vec::new(),
            border_fills: vec![BorderFill::EMPTY, BorderFill::EMPTY],
            bin_data: Vec::new(),
            numberings: vec![Numbering::outline()],
            bullets: Vec::new(),
            outline: 1,
            sections: vec![Section::new(PageDef::a4(), vec![Paragraph::new(0, 0, 0)])],
            stories: Vec::new(),
            source: None,
        }
    }

    pub fn add_story(&mut self, mut paras: Vec<Paragraph>) -> StoryId {
        if paras.is_empty() {
            paras.push(Paragraph::new(0, 0, 0));
        }
        self.stories.push(Story { paras });
        StoryId((self.stories.len() - 1) as u32)
    }

    pub fn story(&self, id: StoryId) -> &Story {
        &self.stories[id.0 as usize]
    }

    pub fn tab_def(&self, id: u16) -> Option<&TabDef> {
        self.tab_defs.get(id as usize)
    }

    pub fn style_by_name(&self, name: &str, eng_name: &str) -> Option<u16> {
        self.styles.iter().position(|s| s.name == name || s.eng_name == eng_name).map(|i| i as u16)
    }

    pub fn intern_font(&mut self, lang: Lang, name: &str) -> u16 {
        let list = &mut self.fonts[lang.idx()];
        if let Some(i) = list.iter().position(|f| f.name == name) {
            return i as u16;
        }
        list.push(FontFace { name: name.to_string() });
        (list.len() - 1) as u16
    }

    pub fn char_shape(&self, id: u16) -> &CharShape {
        self.char_shapes.get(id as usize).unwrap_or(&self.char_shapes[0])
    }

    pub fn para_shape(&self, id: u16) -> &ParaShape {
        self.para_shapes.get(id as usize).unwrap_or(&self.para_shapes[0])
    }

    pub fn font_name(&self, lang: Lang, idx: u16) -> &str {
        self.fonts[lang.idx()].get(idx as usize).map_or("", |f| f.name.as_str())
    }

    pub fn intern_char_shape(&mut self, cs: CharShape) -> u16 {
        if let Some(i) = self.char_shapes.iter().position(|c| *c == cs) {
            return i as u16;
        }
        self.char_shapes.push(cs);
        (self.char_shapes.len() - 1) as u16
    }

    pub fn border_fill(&self, id: u16) -> Option<&BorderFill> {
        (id as usize).checked_sub(1).and_then(|i| self.border_fills.get(i))
    }

    pub fn intern_border_fill(&mut self, bf: BorderFill) -> u16 {
        if let Some(i) = self.border_fills.iter().position(|b| *b == bf) {
            return i as u16 + 1;
        }
        self.border_fills.push(bf);
        self.border_fills.len() as u16
    }

    pub fn bin(&self, id: &str) -> Option<&BinItem> {
        self.bin_data.iter().find(|b| b.id == id)
    }

    pub fn add_bin(&mut self, data: Arc<[u8]>, ext: &str, media_type: &str) -> String {
        if let Some(b) = self.bin_data.iter().find(|b| b.data == data) {
            return b.id.clone();
        }
        let n = (1..).find(|n| self.bin(&format!("image{n}")).is_none()).unwrap_or(1);
        let id = format!("image{n}");
        let path = format!("BinData/{id}.{ext}");
        self.bin_data.push(BinItem { id: id.clone(), path, media_type: media_type.to_string(), data });
        id
    }

    pub fn intern_para_shape(&mut self, ps: ParaShape) -> u16 {
        if let Some(i) = self.para_shapes.iter().position(|p| *p == ps) {
            return i as u16;
        }
        self.para_shapes.push(ps);
        (self.para_shapes.len() - 1) as u16
    }

    pub fn plain_text(&self) -> String {
        let mut out = String::new();
        for (si, sec) in self.sections.iter().enumerate() {
            for (pi, p) in sec.paras.iter().enumerate() {
                if si > 0 || pi > 0 {
                    out.push('\n');
                }
                out.extend(p.text().chars().filter(|&c| c != OBJECT_CHAR));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shapes(p: &Paragraph) -> Vec<(usize, u16)> {
        p.runs().iter().map(|r| (r.start, r.shape)).collect()
    }

    #[test]
    fn insert_keeps_runs() {
        let mut p = Paragraph::from_text("가나다", 0, 0, 0);
        p.insert(3, "X", 1);
        assert_eq!(p.text(), "가X나다");
        assert_eq!(shapes(&p), vec![(0, 0), (3, 1), (4, 0)]);
        p.insert(0, "Y", 1);
        assert_eq!(shapes(&p), vec![(0, 1), (1, 0), (4, 1), (5, 0)]);
    }

    #[test]
    fn delete_merges_runs() {
        let mut p = Paragraph::from_text("가X나다", 0, 0, 0);
        p.map_shapes(3..4, |_| 1);
        assert_eq!(shapes(&p), vec![(0, 0), (3, 1), (4, 0)]);
        p.delete(3..4);
        assert_eq!(p.text(), "가나다");
        assert_eq!(shapes(&p), vec![(0, 0)]);
    }

    #[test]
    fn delete_all_keeps_shape() {
        let mut p = Paragraph::from_text("abc", 2, 0, 0);
        p.delete(0..3);
        assert!(p.is_empty());
        assert_eq!(shapes(&p), vec![(0, 2)]);
    }

    #[test]
    fn split_and_append() {
        let mut p = Paragraph::from_text("abcd", 0, 0, 0);
        p.map_shapes(1..3, |_| 1);
        let id = p.id();
        let tail = p.split_off(2);
        assert_eq!((p.text(), tail.text()), ("ab", "cd"));
        assert_eq!(shapes(&p), vec![(0, 0), (1, 1)]);
        assert_eq!(shapes(&tail), vec![(0, 1), (1, 0)]);
        assert_eq!(p.id(), id);
        assert_ne!(tail.id(), id);
        p.append(tail);
        assert_eq!(p.text(), "abcd");
        assert_eq!(shapes(&p), vec![(0, 0), (1, 1), (3, 0)]);
    }

    #[test]
    fn split_at_end_keeps_shape() {
        let mut p = Paragraph::from_text("ab", 3, 0, 0);
        let tail = p.split_off(2);
        assert!(tail.is_empty());
        assert_eq!(tail.shape_at(0), 3);
    }

    fn obj(w: HwpUnit) -> Arc<Object> {
        Arc::new(Object { inline_size: Some((w, 100)), ..Object::new(ObjectKind::Table) })
    }

    fn widths(p: &Paragraph) -> Vec<HwpUnit> {
        p.objects().iter().map(|o| o.inline_size.unwrap().0).collect()
    }

    #[test]
    fn objects_follow_text_edits() {
        let mut p = Paragraph::from_text("가나", 0, 0, 0);
        p.push_object(obj(1), 0);
        p.push_str("다", 0);
        p.push_object(obj(2), 0);
        p.insert_object(0, obj(0), 0);
        assert_eq!(widths(&p), vec![0, 1, 2]);
        let o1 = p.text().find(OBJECT_CHAR).unwrap() + OBJECT_CHAR.len_utf8() + "가나".len();
        assert_eq!(p.object_at(o1).unwrap().inline_size, Some((1, 100)));

        let tail = p.split_off(o1 + OBJECT_CHAR.len_utf8());
        assert_eq!((widths(&p), widths(&tail)), (vec![0, 1], vec![2]));
        p.append(tail);
        assert_eq!(widths(&p), vec![0, 1, 2]);

        p.delete(0..o1 + OBJECT_CHAR.len_utf8());
        assert_eq!(widths(&p), vec![2]);
        assert_eq!(p.text().matches(OBJECT_CHAR).count(), 1);
    }

    #[test]
    fn rev_changes_on_edit() {
        let mut p = Paragraph::from_text("a", 0, 0, 0);
        let r = p.rev();
        p.insert(1, "b", 0);
        assert_ne!(p.rev(), r);
    }
}
