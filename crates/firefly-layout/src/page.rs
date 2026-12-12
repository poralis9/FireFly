use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use firefly_model::{
    CellAlign, ColumnDef, Document, HeadLabel, NoteDef, NumKind, NumStyle, ObjectKind, PageNumPos, PageNumber, PageSide, ParaId, Paragraph,
    Drawing, Picture, Placement, RelTo, Shape, Side, StoryId, Table, TableSplit, TextFlow, Wrap,
};

use crate::font::FontSystem;
use crate::para::{BASELINE_RATIO, ObjLabel, ObjSize, ParaLayout, WrapBox};

#[derive(Clone, Copy, Debug, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PlacedLine {
    pub para: usize,
    pub line: usize,
    pub y: f32,
    pub x: f32,
    pub w: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct VRule {
    pub x: f32,
    pub y0: f32,
    pub y1: f32,
}

#[derive(Clone, Copy, Debug)]
struct RegionLine {
    gap: f32,
    gap_top: f32,
    height: f32,
    advance: f32,
}

#[derive(Default)]
struct RegionLines {
    key: Option<(usize, i32)>,
    items: Vec<RegionLine>,
    space_after: f32,
    plain: bool,
}

impl RegionLines {
    fn balanced_height(&self, n: usize) -> Option<f32> {
        if !self.plain || self.items.len() < 2 || n < 2 {
            return None;
        }
        let fits = |h: f32| {
            let (mut col, mut y): (usize, Option<f32>) = (0, None);
            for it in &self.items {
                let mut top = y.map_or(it.gap_top, |y| y + it.gap);
                if y.is_some() && top + it.height > h {
                    col += 1;
                    if col >= n {
                        return false;
                    }
                    top = it.gap_top;
                }
                y = Some(top + it.advance);
            }
            true
        };
        let mut lo = self.items.iter().map(|it| it.gap_top + it.height).fold(0.0, f32::max);
        let mut hi = self.items.iter().map(|it| it.gap + it.advance).sum::<f32>() + lo;
        if fits(lo) {
            return Some(lo);
        }
        for _ in 0..40 {
            let mid = (lo + hi) / 2.0;
            if fits(mid) {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        Some(hi)
    }
}

struct Flow {
    cols: ColumnDef,
    col: usize,
    region_top: f32,
    max_y: f32,
}

impl Flow {
    fn new(cols: ColumnDef, top: f32) -> Flow {
        Flow { cols, col: 0, region_top: top, max_y: top }
    }

    fn multi(&self) -> bool {
        self.cols.count > 1
    }

    fn column(&self, body: Rect) -> (f32, f32) {
        let (left, w) = self.cols.column(body.w, self.col);
        (body.x + left, w)
    }

    fn close(&self, page: &mut Page, body: Rect, y: f32) -> f32 {
        let bottom = self.max_y.max(y);
        if self.multi() && self.cols.line && bottom > self.region_top {
            for k in 1..self.cols.count as usize {
                let x = body.x + self.cols.rule_x(body.w, k);
                page.vrules.push(VRule { x, y0: self.region_top, y1: bottom });
            }
        }
        bottom
    }

    fn restart(&mut self, page: &mut Page, body: Rect, y: f32, cols: ColumnDef) -> f32 {
        let y = self.close(page, body, y);
        *self = Flow::new(cols, y);
        y
    }

    fn next_column(&mut self, pages: &mut Vec<Page>, new_page: &dyn Fn(&mut Vec<Page>), body: Rect, y: &mut f32) -> bool {
        if self.col + 1 < self.cols.count as usize {
            self.max_y = self.max_y.max(*y);
            self.col += 1;
            *y = self.region_top;
            return false;
        }
        self.close(pages.last_mut().unwrap(), body, *y);
        new_page(pages);
        *self = Flow::new(self.cols, body.y);
        *y = body.y;
        true
    }
}

#[derive(Clone, Debug)]
pub struct StoryLayout {
    pub paras: Vec<Arc<ParaLayout>>,
    pub tops: Vec<f32>,
    pub width: f32,
    pub height: f32,
    pub tables: Vec<PlacedTable>,
}

#[derive(Clone, Debug)]
pub struct PlacedTable {
    pub para: usize,
    pub object: usize,
    pub x: f32,
    pub y: f32,
    pub layout: Arc<TableLayout>,
}

#[derive(Clone, Debug)]
pub struct CellLayout {
    pub cell: usize,
    pub story: StoryId,
    pub rows: std::ops::Range<usize>,
    pub rect: Rect,
    pub text_x: f32,
    pub text_y: f32,
    pub layout: Arc<StoryLayout>,
    pub border_fill: u16,
    pub pad: (f32, f32),
}

#[derive(Clone, Debug)]
pub struct TableLayout {
    pub cols: Vec<f32>,
    pub rows: Vec<f32>,
    pub cells: Vec<CellLayout>,
    pub out: [f32; 4],
    pub header_rows: usize,
    pub split: TableSplit,
    pub picture: Option<PicBox>,
    pub drawing: Option<Arc<DrawBox>>,
    pub caption: Option<CaptionBox>,
}

#[derive(Clone, Debug)]
pub struct CaptionBox {
    pub story: StoryId,
    pub side: firefly_model::CaptionSide,
    pub x: f32,
    pub y: f32,
    pub layout: Arc<StoryLayout>,
    pub area: Rect,
}

#[derive(Clone, Debug)]
pub struct DrawBox {
    pub obj: usize,
    pub shapes: Vec<Shape>,
    pub texts: Vec<Option<LaidText>>,
    pub front: bool,
    pub z_order: i32,
    pub shadow: Option<firefly_model::DrawShadow>,
}

#[derive(Clone, Debug)]
pub struct LaidText {
    pub x: f32,
    pub y: f32,
    pub story: StoryId,
    pub layout: Arc<StoryLayout>,
    pub area: Rect,
}

#[derive(Clone, Debug)]
pub struct PlacedDrawing {
    pub rect: Rect,
    pub draw: Arc<DrawBox>,
    pub boxes: std::ops::Range<usize>,
}

#[derive(Clone, Debug)]
pub struct PicBox {
    pub obj: usize,
    pub bin: String,
    pub clip: [f32; 4],
    pub look: firefly_model::PicLook,
}

#[derive(Clone, Debug)]
pub struct PlacedPicture {
    pub rect: Rect,
    pub pic: PicBox,
}

impl TableLayout {
    pub fn width(&self) -> f32 {
        *self.cols.last().unwrap_or(&0.0)
    }

    pub fn height(&self) -> f32 {
        *self.rows.last().unwrap_or(&0.0)
    }

    pub fn outer(&self) -> (f32, f32) {
        (self.width() + self.out[0] + self.out[1], self.height() + self.out[2] + self.out[3])
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CellBox {
    pub rect: Rect,
    pub border_fill: u16,
    pub story: StoryId,
}

impl StoryLayout {
    pub fn line_y(&self, para: usize, line: usize) -> f32 {
        self.tops[para] + self.paras[para].lines[line].y
    }

    pub fn content_height(&self) -> f32 {
        let Some((i, p)) = self.paras.iter().enumerate().last() else { return 0.0 };
        p.lines.last().map_or(self.tops[i], |l| self.tops[i] + l.y + l.height)
    }
}

#[derive(Clone, Debug)]
pub struct Block {
    pub story: StoryId,
    pub x: f32,
    pub y: f32,
    pub layout: Arc<StoryLayout>,
    pub cell: Option<Rect>,
    pub clip: Option<Rect>,
    pub visible: Option<(f32, f32)>,
}

impl Block {
    pub fn rect(&self) -> Rect {
        Rect { x: self.x, y: self.y, w: self.layout.width, h: self.layout.height }
    }

    pub fn hit_rect(&self) -> Rect {
        self.cell.unwrap_or_else(|| self.rect())
    }
}

#[derive(Clone, Debug)]
pub struct Mark {
    pub para: Paragraph,
    pub layout: Arc<ParaLayout>,
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Rule {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub thickness: f32,
}

#[derive(Clone, Debug)]
pub struct Page {
    pub section: usize,
    pub width: f32,
    pub height: f32,
    pub body: Rect,
    pub lines: Vec<PlacedLine>,
    pub number: u32,
    pub header: Option<Block>,
    pub footer: Option<Block>,
    pub footnotes: Vec<Block>,
    pub endnotes: Vec<Block>,
    pub notes_height: f32,
    pub rules: Vec<Rule>,
    pub vrules: Vec<VRule>,
    pub page_num: Option<Mark>,
    pub cells: Vec<Block>,
    pub cell_boxes: Vec<CellBox>,
    pub pictures: Vec<PlacedPicture>,
    pub drawings: Vec<PlacedDrawing>,
    pub boxes: Vec<Block>,
}

impl Page {
    fn new(section: usize, width: f32, height: f32, body: Rect) -> Self {
        Page {
            section,
            width,
            height,
            body,
            lines: Vec::new(),
            number: 0,
            header: None,
            footer: None,
            footnotes: Vec::new(),
            endnotes: Vec::new(),
            notes_height: 0.0,
            rules: Vec::new(),
            vrules: Vec::new(),
            page_num: None,
            cells: Vec::new(),
            cell_boxes: Vec::new(),
            pictures: Vec::new(),
            drawings: Vec::new(),
            boxes: Vec::new(),
        }
    }

    pub fn blocks(&self) -> impl Iterator<Item = &Block> {
        self.flow_blocks().chain(&self.boxes)
    }

    pub fn flow_blocks(&self) -> impl Iterator<Item = &Block> {
        self.header.iter().chain(&self.footer).chain(&self.footnotes).chain(&self.endnotes).chain(&self.cells)
    }

    fn is_empty(&self) -> bool {
        self.lines.is_empty() && self.endnotes.is_empty() && self.cell_boxes.is_empty() && self.pictures.is_empty() && self.drawings.is_empty()
    }
}

fn emit_table(page: &mut Page, tl: &TableLayout, x: f32, y: f32, rows: std::ops::Range<usize>, header: std::ops::Range<usize>) {
    if let Some(c) = &tl.caption {
        let n = tl.rows.len().saturating_sub(1);
        let frag_h = (tl.rows[header.end.min(n)] - tl.rows[header.start.min(n)]) + (tl.rows[rows.end.min(n)] - tl.rows[rows.start.min(n)]);
        let (show, dy) = match c.side {
            firefly_model::CaptionSide::Bottom => (rows.end >= n, frag_h - tl.height()),
            _ => (rows.start == 0, 0.0),
        };
        if show {
            let area = Rect { x: x + c.area.x, y: y + c.area.y + dy, w: c.area.w, h: c.area.h };
            page.cells.push(Block { story: c.story, x: x + c.x, y: y + c.y + dy, layout: c.layout.clone(), cell: Some(area), clip: None, visible: None });
            emit_story_tables(page, &c.layout, x + c.x, y + c.y + dy);
        }
    }
    if let Some(pic) = &tl.picture {
        page.pictures.push(PlacedPicture { rect: Rect { x, y, w: tl.width(), h: tl.height() }, pic: pic.clone() });
        return;
    }
    if let Some(dr) = &tl.drawing {
        let start = page.boxes.len();
        for t in dr.texts.iter().flatten() {
            let (bx, by) = (x + t.x, y + t.y);
            let area = Rect { x: x + t.area.x, y: y + t.area.y, w: t.area.w, h: t.area.h };
            page.boxes.push(Block { story: t.story, x: bx, y: by, layout: t.layout.clone(), cell: Some(area), clip: None, visible: None });
        }
        let boxes = start..page.boxes.len();
        page.drawings.push(PlacedDrawing { rect: Rect { x, y, w: tl.width(), h: tl.height() }, draw: dr.clone(), boxes });
        return;
    }
    let hh = tl.rows[header.end] - tl.rows[header.start];
    let put = |page: &mut Page, range: std::ops::Range<usize>, top: f32| {
        for c in &tl.cells {
            if c.rows.end <= range.start || c.rows.start >= range.end {
                continue;
            }
            let (a, b) = (c.rows.start.max(range.start), c.rows.end.min(range.end));
            let ry = top + tl.rows[a] - tl.rows[range.start];
            let rect = Rect { x: x + c.rect.x, y: ry, w: c.rect.w, h: tl.rows[b] - tl.rows[a] };
            page.cell_boxes.push(CellBox { rect, border_fill: c.border_fill, story: c.story });
            if c.rows.start >= range.start {
                let (bx, by) = (x + c.text_x, ry + c.text_y - c.rect.y);
                page.cells.push(Block { story: c.story, x: bx, y: by, layout: c.layout.clone(), cell: Some(rect), clip: None, visible: None });
                emit_story_tables(page, &c.layout, bx, by);
            }
        }
    };
    if hh > 0.0 {
        put(page, header, y);
    }
    put(page, rows, y + hh);
}

fn emit_story_tables(page: &mut Page, sl: &StoryLayout, x: f32, y: f32) {
    for t in &sl.tables {
        let n = t.layout.rows.len() - 1;
        emit_table(page, &t.layout, x + t.x, y + t.y, 0..n, 0..0);
    }
}

#[derive(Clone, Debug)]
struct RowCut {
    used: f32,
    skip: Vec<f32>,
}

struct RowPlan {
    height: f32,
    last: bool,
    nothing: bool,
    shown: Vec<(usize, f32, Option<f32>)>,
    cut: RowCut,
}

fn splittable(tl: &TableLayout, r: usize) -> bool {
    tl.cells.iter().filter(|c| c.rows.start <= r && r < c.rows.end).all(|c| c.rows == (r..r + 1) && c.layout.tables.is_empty())
}

fn plan_row(tl: &TableLayout, r: usize, cut: &RowCut, avail: f32, force: bool) -> RowPlan {
    let row_h = tl.rows[r + 1] - tl.rows[r];
    let cells: Vec<usize> = (0..tl.cells.len()).filter(|&i| tl.cells[i].rows.start == r).collect();
    let remaining = |i: usize| {
        let c = &tl.cells[i];
        (c.layout.content_height() - cut.skip[i]).max(0.0) + c.pad.0 + c.pad.1
    };
    let full = cells.iter().map(|&i| remaining(i)).fold(row_h - cut.used, f32::max).max(0.0);
    let mut plan = RowPlan { height: full, last: true, nothing: false, shown: Vec::new(), cut: cut.clone() };
    if full <= avail + 0.5 || (force && avail < 1.0) {
        for &i in &cells {
            plan.shown.push((i, f32::MAX, None));
        }
        return plan;
    }
    let scan = |first_only: bool| {
        let mut out = Vec::new();
        let (mut any_new, mut any_left) = (false, false);
        for &i in &cells {
            let c = &tl.cells[i];
            let skip = cut.skip[i];
            let room = avail - c.pad.0 - c.pad.1;
            let (mut shown, mut next) = (skip, None);
            let mut count = 0;
            'lines: for (pi, lay) in c.layout.paras.iter().enumerate() {
                for (li, line) in lay.lines.iter().enumerate() {
                    let top = c.layout.line_y(pi, li);
                    let bot = top + line.height;
                    if bot <= skip + 0.01 {
                        continue;
                    }
                    let fits = if first_only { count == 0 } else { bot - skip <= room + 0.01 };
                    if fits {
                        shown = bot;
                        count += 1;
                        any_new = true;
                    } else {
                        next = Some(top);
                        any_left = true;
                        break 'lines;
                    }
                }
            }
            out.push((i, shown, next));
        }
        (out, any_new, any_left)
    };
    let (mut shown, mut any_new, any_left) = scan(false);
    if !any_new && any_left {
        if !force {
            plan.nothing = true;
            plan.last = false;
            return plan;
        }
        (shown, any_new, _) = scan(true);
    }
    let _ = any_new;
    plan.last = false;
    plan.height = avail;
    plan.cut.used = cut.used + avail;
    for &(i, bottom, next) in &shown {
        plan.cut.skip[i] = next.unwrap_or(f32::MAX);
        let _ = bottom;
    }
    plan.shown = shown;
    plan
}

fn emit_row(page: &mut Page, tl: &TableLayout, x: f32, y: f32, r: usize, cut: &RowCut, plan: &RowPlan) {
    let _ = r;
    for &(i, bottom, _) in &plan.shown {
        let c = &tl.cells[i];
        let rect = Rect { x: x + c.rect.x, y, w: c.rect.w, h: plan.height };
        page.cell_boxes.push(CellBox { rect, border_fill: c.border_fill, story: c.story });
        let skip = cut.skip[i];
        if skip >= c.layout.content_height() {
            continue;
        }
        let by = y + c.pad.0 - skip;
        let last_visible = if plan.last { f32::MAX } else { bottom };
        let clip_h = if plan.last { plan.height } else { (by + bottom - y + 1.0).min(plan.height) };
        let clip = Rect { x: rect.x, y, w: rect.w, h: clip_h };
        page.cells.push(Block {
            story: c.story,
            x: x + c.text_x,
            y: by,
            layout: c.layout.clone(),
            cell: Some(rect),
            clip: Some(clip),
            visible: Some((skip, last_visible)),
        });
    }
}

fn flow_table(pages: &mut Vec<Page>, new_page: &dyn Fn(&mut Vec<Page>), y: &mut f32, body: Rect, tl: &TableLayout, x: f32) {
    let n = tl.rows.len() - 1;
    let hdr = tl.header_rows.min(n);
    let bottom = body.y + body.h;
    *y += tl.out[2];
    let breakable = |k: usize| k == n || !tl.cells.iter().any(|c| c.rows.start < k && k < c.rows.end);
    let blank = || RowCut { used: 0.0, skip: vec![0.0; tl.cells.len()] };
    let (mut r, mut first) = (0, true);
    let mut cut: Option<RowCut> = None;
    let mut fresh = false;
    while r < n {
        let page = pages.last().unwrap();
        let limit = bottom - page.notes_height;
        let rep = if !first && r >= hdr { hdr } else { 0 };
        let hh = tl.rows[rep] - tl.rows[0];
        let was_fresh = std::mem::take(&mut fresh);

        if let Some(c) = cut.take() {
            let plan = plan_row(tl, r, &c, limit - (*y + hh), was_fresh);
            if plan.nothing {
                new_page(pages);
                *y = body.y;
                fresh = true;
                cut = Some(c);
                continue;
            }
            let page = pages.last_mut().unwrap();
            emit_table(page, tl, x, *y, r..r, 0..rep);
            emit_row(page, tl, x, *y + hh, r, &c, &plan);
            *y += hh + plan.height;
            first = false;
            if plan.last {
                r += 1;
            } else {
                cut = Some(plan.cut);
                new_page(pages);
                *y = body.y;
                fresh = true;
            }
            continue;
        }

        let mut fit = r;
        while fit < n && *y + hh + tl.rows[fit + 1] - tl.rows[r] <= limit + 0.5 {
            fit += 1;
        }
        let mut k = fit;
        while k > r && !breakable(k) {
            k -= 1;
        }
        let whole = tl.split == TableSplit::None && first;
        if k == r || (whole && k < n) {
            if tl.split == TableSplit::Cell && !whole && splittable(tl, r) {
                let c = blank();
                let plan = plan_row(tl, r, &c, limit - (*y + hh), was_fresh);
                if !plan.nothing && !plan.last {
                    let page = pages.last_mut().unwrap();
                    emit_table(page, tl, x, *y, r..r, 0..rep);
                    emit_row(page, tl, x, *y + hh, r, &c, &plan);
                    first = false;
                    cut = Some(plan.cut);
                    new_page(pages);
                    *y = body.y;
                    fresh = true;
                    continue;
                }
            }
            if !page.is_empty() {
                new_page(pages);
                *y = body.y + if first { tl.out[2] } else { 0.0 };
                fresh = true;
                continue;
            }
            k = if whole { n } else { fit.max(r + 1) };
        }
        emit_table(pages.last_mut().unwrap(), tl, x, *y, r..k, 0..rep);
        *y += hh + tl.rows[k] - tl.rows[r];
        r = k;
        first = false;
        if r < n {
            if tl.split == TableSplit::Cell && splittable(tl, r) {
                let c = blank();
                let limit = bottom - pages.last().unwrap().notes_height;
                let plan = plan_row(tl, r, &c, limit - *y, false);
                if !plan.nothing && !plan.last {
                    emit_row(pages.last_mut().unwrap(), tl, x, *y, r, &c, &plan);
                    cut = Some(plan.cut);
                }
            }
            new_page(pages);
            *y = body.y;
            fresh = true;
        }
    }
    *y += tl.out[3];
}
fn picture_layout(p: &Picture, obj: usize) -> Arc<TableLayout> {
    let o = p.out_margin;
    Arc::new(TableLayout {
        cols: vec![0.0, p.width as f32],
        rows: vec![0.0, p.height as f32],
        cells: Vec::new(),
        out: [o.left as f32, o.right as f32, o.top as f32, o.bottom as f32],
        header_rows: 0,
        split: TableSplit::None,
        picture: Some(PicBox { obj, bin: p.bin.clone(), clip: p.clip_ratio(), look: p.look }),
        drawing: None,
        caption: None,
    })
}

fn ole_layout(x: &firefly_model::Ole, obj: usize) -> Arc<TableLayout> {
    let o = x.out_margin;
    Arc::new(TableLayout {
        cols: vec![0.0, x.width as f32],
        rows: vec![0.0, x.height as f32],
        cells: Vec::new(),
        out: [o.left as f32, o.right as f32, o.top as f32, o.bottom as f32],
        header_rows: 0,
        split: TableSplit::None,
        picture: Some(PicBox { obj, bin: x.bin.clone(), clip: [0.0, 0.0, 1.0, 1.0], look: Default::default() }),
        drawing: None,
        caption: None,
    })
}

fn align_in(start: f32, len: f32, size: f32, side: Side, offset: f32) -> f32 {
    match side {
        Side::Start => start + offset,
        Side::Center => start + (len - size) / 2.0 + offset,
        Side::End => start + len - size - offset,
    }
}

#[derive(Clone, Debug)]
pub struct ParaPlace {
    pub layout: Arc<ParaLayout>,
    pub x: f32,
    pub lines: Vec<(usize, f32)>,
    pub xs: Vec<f32>,
}

impl ParaPlace {
    pub fn line_x(&self, line: usize) -> f32 {
        self.xs.get(line).copied().unwrap_or(self.x)
    }
}

#[derive(Clone, Debug, Default)]
pub struct DocLayout {
    pub pages: Vec<Page>,
    pub sections: Vec<Vec<ParaPlace>>,
}

impl DocLayout {
    pub fn place(&self, section: usize, para: usize) -> &ParaPlace {
        &self.sections[section][para]
    }

    pub fn story_blocks(&self, id: StoryId) -> impl Iterator<Item = (usize, &Block)> {
        self.pages.iter().enumerate().flat_map(move |(i, p)| p.blocks().filter(move |b| b.story == id).map(move |b| (i, b)))
    }
}

pub struct Overlay {
    pub story: Option<StoryId>,
    pub section: usize,
    pub para: usize,
    pub offset: usize,
    pub text: String,
    pub shape: Option<u16>,
}

impl Overlay {
    fn at(&self, story: Option<StoryId>, section: usize, para: usize) -> bool {
        self.story == story && self.section == section && self.para == para
    }
}

struct Cached {
    rev: u64,
    para_shape: u16,
    width: i32,
    used: u64,
    layout: Arc<ParaLayout>,
}

#[derive(Clone, Copy)]
struct NumCtx<'a> {
    page: u32,
    total: Option<u32>,
    note: Option<u32>,
    notes: &'a HashMap<StoryId, u32>,
    note_style: NumStyle,
    heads: &'a HashMap<ParaId, HeadLabel>,
}

fn labels_for(para: &Paragraph, ctx: NumCtx) -> Vec<ObjLabel> {
    let mut out = Vec::new();
    for (index, o) in para.objects().iter().enumerate() {
        let shown = match o.kind {
            ObjectKind::Note { story, .. } => ctx.notes.get(&story).map(|&n| (ctx.note_style.text(n), true)),
            ObjectKind::AutoNum { kind, style, num } => {
                let n = match kind {
                    NumKind::Page => ctx.page,
                    NumKind::TotalPages => ctx.total.unwrap_or(num),
                    NumKind::Footnote | NumKind::Endnote => ctx.note.unwrap_or(num),
                    NumKind::Other => num,
                };
                Some((style.text(n), style.superscript))
            }
            _ => None,
        };
        if let Some((text, superscript)) = shown {
            out.push(ObjLabel { index, text, superscript });
        }
    }
    out
}

fn objects_key(labels: &[ObjLabel], sizes: &[ObjSize], head: Option<&HeadLabel>, wraps: &[WrapBox]) -> u64 {
    if labels.is_empty() && sizes.is_empty() && head.is_none() && wraps.is_empty() {
        return 0;
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    labels.hash(&mut h);
    sizes.hash(&mut h);
    if let Some(head) = head {
        format!("{head:?}").hash(&mut h);
    }
    if !wraps.is_empty() {
        format!("{wraps:?}").hash(&mut h);
    }
    h.finish() | 1
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Float {
    page: usize,
    col: usize,
    x0: f32,
    x1: f32,
    y0: f32,
    y1: f32,
    flow: TextFlow,
}

fn float_wrap(f: &Float, cx0: f32, cw0: f32) -> Option<(f32, f32, Option<(f32, f32)>)> {
    if f.x1 <= cx0 || f.x0 >= cx0 + cw0 {
        return None;
    }
    let (room_l, room_r) = ((f.x0 - cx0).max(0.0), (cx0 + cw0 - f.x1).max(0.0));
    let text_left = (0.0, (cx0 + cw0 - f.x0).clamp(0.0, cw0), None);
    let text_right = ((f.x1 - cx0).clamp(0.0, cw0), 0.0, None);
    let min = min_wrap_side(cw0);
    Some(match f.flow {
        TextFlow::LeftOnly => text_left,
        TextFlow::RightOnly => text_right,
        TextFlow::BothSides if room_l >= min && room_r >= min => (0.0, 0.0, Some((f.x0 - cx0, f.x1 - cx0))),
        _ if room_l >= room_r => text_left,
        _ => text_right,
    })
}

fn min_wrap_side(cw0: f32) -> f32 {
    (cw0 * 0.1).max(1500.0).min(cw0)
}

fn skip_blocks(blocks: &[Float], y: &mut f32, h: f32, pg: usize, (cx, cw): (f32, f32)) {
    while let Some(y1) = blocks
        .iter()
        .filter(|b| b.page == pg && b.x1 > cx && b.x0 < cx + cw && *y < b.y1 && *y + h > b.y0)
        .map(|b| b.y1)
        .reduce(f32::max)
    {
        *y = y1;
    }
}

fn min_wrap_text(cw0: f32) -> f32 {
    (cw0 * 0.2).max(1500.0).min(cw0)
}

fn float_rect(
    pl: &Placement,
    tl: &TableLayout,
    (cx0, cw0): (f32, f32),
    body: Rect,
    (pw, ph): (f32, f32),
    para_top: f32,
) -> (f32, f32, f32, f32) {
    let (ow, oh) = tl.outer();
    let x0 = match pl.horz_rel {
        RelTo::Paper => align_in(0.0, pw, ow, pl.horz_align, pl.horz_offset as f32),
        RelTo::Page => align_in(body.x, body.w, ow, pl.horz_align, pl.horz_offset as f32),
        _ => align_in(cx0, cw0, ow, pl.horz_align, pl.horz_offset as f32),
    };
    let y0 = match pl.vert_rel {
        RelTo::Paper => align_in(0.0, ph, oh, pl.vert_align, pl.vert_offset as f32),
        RelTo::Page => align_in(body.y, body.h, oh, pl.vert_align, pl.vert_offset as f32),
        _ => para_top + pl.vert_offset as f32,
    };
    (x0, x0 + ow, y0, y0 + oh)
}

struct OwnFloats {
    here: Vec<(usize, Float)>,
    next: Vec<(usize, Float)>,
}

impl OwnFloats {
    fn has(&self, k: usize) -> bool {
        self.here.iter().chain(&self.next).any(|(i, _)| *i == k)
    }
}

fn narrow_box(layout_w: f32, col_w: f32, y0: f32) -> Option<WrapBox> {
    let extra = layout_w - col_w;
    (extra > 0.5).then_some(WrapBox { y0, y1: f32::MAX / 4.0, left: 0.0, right: extra, hole: None })
}

#[allow(clippy::too_many_arguments)]
fn wrap_boxes(
    pt: &ParaTables,
    active: &[Float],
    (page, col, top): (usize, usize, f32),
    column: (f32, f32),
    layout_w: f32,
    body: Rect,
    paper: (f32, f32),
    limit: f32,
) -> (OwnFloats, Vec<WrapBox>) {
    let (cx0, cw0) = column;
    let mut own = OwnFloats { here: Vec::new(), next: Vec::new() };
    for (k, &(_, _, pl, ref tl)) in pt.tables.iter().enumerate() {
        if pl.inline || pl.wrap != Wrap::Square {
            continue;
        }
        let (x0, x1, y0, y1) = float_rect(&pl, tl, column, body, paper, top);
        let f = Float { page, col, x0, x1, y0, y1, flow: pl.flow };
        if let Some((l, r, _)) = float_wrap(&f, cx0, cw0) {
            if cw0 - l - r >= min_wrap_text(cw0) {
                let para_rel = matches!(pl.vert_rel, RelTo::Para | RelTo::Column);
                if para_rel && y1 > limit + 0.5 && y0 > body.y + 0.5 && y1 - y0 <= body.h {
                    own.next.push((k, Float { page: page + 1, y0: body.y, y1: body.y + (y1 - y0), ..f }));
                } else {
                    own.here.push((k, f));
                }
            }
        }
    }
    let extra = (layout_w - cw0).max(0.0);
    let mut wraps: Vec<WrapBox> = active
        .iter()
        .chain(own.here.iter().map(|(_, f)| f))
        .filter(|f| f.page == page && f.col == col && f.y1 > top)
        .filter_map(|f| {
            let (left, right, hole) = float_wrap(f, cx0, cw0)?;
            Some(WrapBox { y0: f.y0 - top, y1: f.y1 - top, left, right: right + extra, hole })
        })
        .collect();
    wraps.extend(narrow_box(layout_w, cw0, -f32::MAX / 4.0));
    (own, wraps)
}

fn notes_in(doc: &Document, para: &Paragraph, range: std::ops::Range<usize>, endnote: bool, depth: usize, out: &mut Vec<StoryId>) {
    for (off, o) in para.objects_with_offsets() {
        if !range.contains(&off) {
            continue;
        }
        if let ObjectKind::Note { endnote: e, story } = o.kind {
            if e == endnote {
                out.push(story);
            }
        }
        if let Some(t) = o.table.as_deref().filter(|_| depth < 8) {
            for c in t.cells.iter().filter(|c| (c.story.0 as usize) < doc.stories.len()) {
                for p in &doc.story(c.story).paras {
                    notes_in(doc, p, 0..p.len() + 1, endnote, depth + 1, out);
                }
            }
        }
    }
}

fn furniture_objects(doc: &Document, para: &Paragraph) -> Vec<(usize, ObjectKind)> {
    fn nested(doc: &Document, t: &firefly_model::Table, off: usize, depth: usize, out: &mut Vec<(usize, ObjectKind)>) {
        for c in t.cells.iter().filter(|c| (c.story.0 as usize) < doc.stories.len()) {
            for o in doc.story(c.story).paras.iter().flat_map(|p| p.objects()) {
                if matches!(o.kind, ObjectKind::HeaderFooter { .. } | ObjectKind::PageNum(_) | ObjectKind::NewPageNum(_)) {
                    out.push((off, o.kind));
                }
                if let Some(t) = o.table.as_deref().filter(|_| depth < 8) {
                    nested(doc, t, off, depth + 1, out);
                }
            }
        }
    }
    let mut out = Vec::new();
    for (off, o) in para.objects_with_offsets() {
        out.push((off, o.kind));
        if let Some(t) = o.table.as_deref() {
            nested(doc, t, off, 0, &mut out);
        }
    }
    out
}

struct ParaTables {
    sizes: Vec<ObjSize>,
    tables: Vec<(usize, usize, Placement, Arc<TableLayout>)>,
}

enum Event {
    SectionStart(u32),
    HeaderFooter { footer: bool, side: PageSide, story: StoryId },
    PageNum(PageNumber, u16),
    NewNum(u32),
}

pub struct LayoutEngine {
    pub fonts: FontSystem,
    cache: HashMap<(ParaId, u64), Cached>,
    generation: u64,
}

impl LayoutEngine {
    pub fn new(fonts: FontSystem) -> Self {
        LayoutEngine { fonts, cache: HashMap::new(), generation: 0 }
    }

    pub fn clear_cache(&mut self) {
        self.cache.clear();
    }

    fn para_layout(
        &mut self,
        para: &Paragraph,
        doc: &Document,
        width: f32,
        labels: &[ObjLabel],
        sizes: &[ObjSize],
        head: Option<&HeadLabel>,
        wraps: &[WrapBox],
        overlay: Option<&Overlay>,
    ) -> Arc<ParaLayout> {
        let g = self.generation;
        let key = (para.id(), objects_key(labels, sizes, head, wraps));
        if let Some(o) = overlay {
            if let Some(c) = self.cache.get_mut(&key) {
                c.used = g;
            }
            let mut tmp = para.clone();
            let shape = o.shape.unwrap_or_else(|| tmp.shape_before(o.offset));
            tmp.insert(o.offset, &o.text, shape);
            return Arc::new(ParaLayout::with_wraps(&tmp, doc, &mut self.fonts, width, labels, sizes, head, wraps));
        }
        let w = width as i32;
        if let Some(c) = self.cache.get_mut(&key) {
            if c.rev == para.rev() && c.para_shape == para.para_shape && c.width == w {
                c.used = g;
                return c.layout.clone();
            }
        }
        let layout = Arc::new(ParaLayout::with_wraps(para, doc, &mut self.fonts, width, labels, sizes, head, wraps));
        let entry = Cached { rev: para.rev(), para_shape: para.para_shape, width: w, used: g, layout: layout.clone() };
        self.cache.insert(key, entry);
        layout
    }

    fn para_tables(
        &mut self,
        doc: &Document,
        para: &Paragraph,
        ctx: NumCtx,
        overlay: Option<&Overlay>,
        all: bool,
        depth: usize,
    ) -> ParaTables {
        let mut out = ParaTables { sizes: Vec::new(), tables: Vec::new() };
        for (index, (off, o)) in para.objects_with_offsets().enumerate() {
            let (place, mut tl) = match (o.table.as_deref(), o.picture.as_deref(), o.drawing.as_deref()) {
                (Some(t), ..) => (t.place, self.table_layout(doc, t, ctx, overlay, depth)),
                (None, Some(p), _) => (p.place, picture_layout(p, Arc::as_ptr(o) as usize)),
                (None, None, Some(d)) => (d.place, self.drawing_layout(doc, d, Arc::as_ptr(o) as usize, ctx, overlay, depth)),
                (None, None, None) if o.ole.is_some() => {
                    let x = o.ole.as_deref().unwrap();
                    (x.place, ole_layout(x, Arc::as_ptr(o) as usize))
                }
                _ => continue,
            };
            if let Some(c) = o.caption.as_deref() {
                tl = self.with_caption(doc, c, tl, ctx, overlay, depth);
            }
            if place.inline || all {
                let (w, h) = tl.outer();
                out.sizes.push(ObjSize { index, width: w.round() as i32, height: h.round() as i32 });
            }
            out.tables.push((index, off, place, tl));
        }
        out
    }

    fn table_layout(&mut self, doc: &Document, t: &Table, ctx: NumCtx, overlay: Option<&Overlay>, depth: usize) -> Arc<TableLayout> {
        let cols: Vec<f32> = t.col_bounds().into_iter().map(|v| v as f32).collect();
        let base = t.row_bounds();
        let n = t.rows as usize;
        let mut h: Vec<f32> = base.windows(2).map(|w| (w[1] - w[0]) as f32).collect();
        let mut stories = Vec::with_capacity(t.cells.len());
        for c in &t.cells {
            let m = t.cell_margin(c);
            let w = ((c.width - m.left - m.right) as f32).max(200.0);
            let sl = if depth < 8 && (c.story.0 as usize) < doc.stories.len() {
                self.story_layout_at(doc, c.story, w, ctx, overlay, depth + 1)
            } else {
                Arc::new(StoryLayout { paras: Vec::new(), tops: Vec::new(), width: w, height: 0.0, tables: Vec::new() })
            };
            stories.push(sl);
        }
        for pass in [false, true] {
            for (c, sl) in t.cells.iter().zip(&stories) {
                if (c.row_span > 1) != pass || c.row as usize >= n {
                    continue;
                }
                let m = t.cell_margin(c);
                let need = sl.content_height() + (m.top + m.bottom) as f32;
                let rs = c.row as usize..(c.row as usize + c.row_span as usize).min(n);
                let have: f32 = h[rs.clone()].iter().sum();
                if need > have + 0.5 {
                    h[rs.end - 1] += need - have;
                }
            }
        }
        let mut rows = Vec::with_capacity(n + 1);
        let mut y = 0.0;
        rows.push(0.0);
        for v in &h {
            y += v;
            rows.push(y);
        }
        let mut cells = Vec::with_capacity(t.cells.len());
        for (i, (c, sl)) in t.cells.iter().zip(stories).enumerate() {
            let m = t.cell_margin(c);
            let (c0, c1) = (c.col as usize, ((c.col + c.col_span) as usize).min(cols.len() - 1));
            let (r0, r1) = ((c.row as usize).min(n), ((c.row + c.row_span) as usize).min(n));
            let rect = Rect { x: cols[c0], y: rows[r0], w: cols[c1] - cols[c0], h: rows[r1] - rows[r0] };
            let room = rect.h - (m.top + m.bottom) as f32 - sl.content_height();
            let dy = match c.valign {
                CellAlign::Top => 0.0,
                CellAlign::Center => room.max(0.0) / 2.0,
                CellAlign::Bottom => room.max(0.0),
            };
            cells.push(CellLayout {
                cell: i,
                story: c.story,
                rows: r0..r1,
                rect,
                text_x: rect.x + m.left as f32,
                text_y: rect.y + m.top as f32 + dy,
                layout: sl,
                border_fill: c.border_fill,
                pad: (m.top as f32, m.bottom as f32),
            });
        }
        let header_rows = if t.repeat_header {
            (0..n)
                .take_while(|&r| {
                    let mut it = t.cells.iter().filter(|c| c.row as usize == r).peekable();
                    it.peek().is_some() && it.all(|c| c.header && c.row_span == 1)
                })
                .count()
        } else {
            0
        };
        let o = t.out_margin;
        Arc::new(TableLayout {
            cols,
            rows,
            cells,
            out: [o.left as f32, o.right as f32, o.top as f32, o.bottom as f32],
            header_rows,
            split: t.split,
            picture: None,
            drawing: None,
            caption: None,
        })
    }

    fn drawing_layout(
        &mut self,
        doc: &Document,
        d: &Drawing,
        obj: usize,
        ctx: NumCtx,
        overlay: Option<&Overlay>,
        depth: usize,
    ) -> Arc<TableLayout> {
        let mut texts = Vec::with_capacity(d.shapes.len());
        for s in &d.shapes {
            let laid = s.text.as_ref().filter(|t| depth < 8 && (t.story.0 as usize) < doc.stories.len()).map(|t| {
                let (bx, by, bw, bh) = s.geom.bounds();
                let [ml, mr, mt, mb] = t.margin.map(|v| v as f32);
                let w = (bw - ml - mr).max(200.0);
                let layout = self.story_layout_at(doc, t.story, w, ctx, overlay, depth + 1);
                let room = bh - mt - mb - layout.content_height();
                let dy = match t.valign {
                    CellAlign::Top => 0.0,
                    CellAlign::Center => room.max(0.0) / 2.0,
                    CellAlign::Bottom => room.max(0.0),
                };
                let area = Rect { x: bx + ml, y: by + mt, w, h: (bh - mt - mb).max(layout.content_height()) };
                LaidText { x: bx + ml, y: by + mt + dy, story: t.story, layout, area }
            });
            texts.push(laid);
        }
        let o = d.out_margin;
        Arc::new(TableLayout {
            cols: vec![0.0, d.width as f32],
            rows: vec![0.0, d.height as f32],
            cells: Vec::new(),
            out: [o.left as f32, o.right as f32, o.top as f32, o.bottom as f32],
            header_rows: 0,
            split: TableSplit::None,
            picture: None,
            drawing: Some(Arc::new(DrawBox {
                obj,
                shapes: d.shapes.clone(),
                texts,
                front: d.place.wrap == Wrap::InFront,
                z_order: d.place.z_order,
                shadow: d.shadow,
            })),
            caption: None,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn with_caption(
        &mut self,
        doc: &Document,
        c: &firefly_model::Caption,
        tl: Arc<TableLayout>,
        ctx: NumCtx,
        overlay: Option<&Overlay>,
        depth: usize,
    ) -> Arc<TableLayout> {
        use firefly_model::CaptionSide;
        if depth >= 8 || c.story.0 as usize >= doc.stories.len() {
            return tl;
        }
        let (w, h) = (tl.width(), tl.height());
        let tw = c.text_width(w.round() as i32) as f32;
        let layout = self.story_layout_at(doc, c.story, tw, ctx, overlay, depth + 1);
        let ch = layout.content_height().max(1.0);
        let gap = c.gap.clamp(0, 30_000) as f32;
        let mut t = (*tl).clone();
        let (x, y, area_h) = match c.side {
            CaptionSide::Bottom => {
                t.out[3] += gap + ch;
                (0.0, h + gap, ch)
            }
            CaptionSide::Top => {
                t.out[2] += gap + ch;
                (0.0, -(gap + ch), ch)
            }
            CaptionSide::Left => {
                t.out[0] += gap + tw;
                (-(gap + tw), 0.0, h.max(ch))
            }
            CaptionSide::Right => {
                t.out[1] += gap + tw;
                (w + gap, 0.0, h.max(ch))
            }
        };
        if c.side.beside() && ch > h {
            t.out[3] += ch - h;
        }
        t.caption = Some(CaptionBox { story: c.story, side: c.side, x, y, layout, area: Rect { x, y, w: tw, h: area_h } });
        Arc::new(t)
    }

    fn story_layout(
        &mut self,
        doc: &Document,
        id: StoryId,
        width: f32,
        ctx: NumCtx,
        overlay: Option<&Overlay>,
    ) -> Arc<StoryLayout> {
        self.story_layout_at(doc, id, width, ctx, overlay, 0)
    }

    fn story_layout_at(
        &mut self,
        doc: &Document,
        id: StoryId,
        width: f32,
        ctx: NumCtx,
        overlay: Option<&Overlay>,
        depth: usize,
    ) -> Arc<StoryLayout> {
        self.paras_layout(doc, &doc.story(id).paras, Some(id), width, ctx, overlay, depth)
    }

    #[allow(clippy::too_many_arguments)]
    fn paras_layout(
        &mut self,
        doc: &Document,
        list: &[Paragraph],
        story: Option<StoryId>,
        width: f32,
        ctx: NumCtx,
        overlay: Option<&Overlay>,
        depth: usize,
    ) -> Arc<StoryLayout> {
        let mut paras = Vec::with_capacity(list.len());
        let mut tops = Vec::with_capacity(list.len());
        let mut tables = Vec::new();
        let mut y = 0.0;
        for (pi, p) in list.iter().enumerate() {
            let labels = labels_for(p, ctx);
            let pt = if depth < 8 && p.objects().iter().any(|o| o.placement().is_some()) {
                self.para_tables(doc, p, ctx, overlay, true, depth)
            } else {
                ParaTables { sizes: Vec::new(), tables: Vec::new() }
            };
            let o = story.and_then(|id| overlay.filter(|o| o.at(Some(id), 0, pi)));
            let l = self.para_layout(p, doc, width, &labels, &pt.sizes, ctx.heads.get(&p.id()), &[], o);
            y += l.space_before;
            tops.push(y);
            for (object, off, _, tl) in pt.tables {
                let li = l.line_of(off, false);
                let line = &l.lines[li];
                let (_, oh) = tl.outer();
                let top = y + line.y + line.baseline - oh * BASELINE_RATIO;
                tables.push(PlacedTable { para: pi, object, x: l.x_of(li, off) + tl.out[0], y: top + tl.out[2], layout: tl });
            }
            y += l.height + l.space_after;
            paras.push(l);
        }
        Arc::new(StoryLayout { paras, tops, width, height: y, tables })
    }

    fn break_hint(&self, ps: &firefly_model::ParaShape, layout: &ParaLayout, y: f32, limit: f32) -> Option<usize> {
        let n = layout.lines.len();
        if n < 2 || !(ps.widow_orphan || ps.keep_lines) {
            return None;
        }
        let mut yy = y;
        let mut cut = n;
        for (i, l) in layout.lines.iter().enumerate() {
            if yy + l.height > limit {
                cut = i;
                break;
            }
            yy += l.advance;
        }
        if cut == 0 || cut == n {
            return None;
        }
        if ps.keep_lines {
            return Some(0);
        }
        if cut == 1 || (n - cut == 1 && cut == 2) {
            Some(0)
        } else if n - cut == 1 {
            Some(cut - 1)
        } else {
            None
        }
    }

    fn mark(&mut self, doc: &Document, text: &str, shape: u16, width: f32) -> (Paragraph, Arc<ParaLayout>) {
        let para = Paragraph::from_text(text, shape, 0, 0);
        let layout = Arc::new(ParaLayout::new(&para, doc, &mut self.fonts, width));
        (para, layout)
    }

    pub fn layout(&mut self, doc: &Document, overlay: Option<&Overlay>) -> DocLayout {
        let notes = note_numbers(doc);
        let l = self.layout_numbered(doc, overlay, &notes);
        if !doc.sections.iter().any(|s| s.notes.numbering == firefly_model::NoteNumbering::PerPage) {
            return l;
        }
        let mut per = notes.clone();
        for page in &l.pages {
            let nd = doc.sections[page.section].notes;
            if nd.numbering != firefly_model::NoteNumbering::PerPage {
                continue;
            }
            let mut n = nd.start.max(1);
            for b in page.footnotes.iter().filter(|b| b.visible.is_none_or(|v| v.0 <= 0.0)) {
                per.insert(b.story, n);
                n = n.saturating_add(1);
            }
        }
        if per == notes { l } else { self.layout_numbered(doc, overlay, &per) }
    }

    fn layout_numbered(&mut self, doc: &Document, overlay: Option<&Overlay>, notes: &HashMap<StoryId, u32>) -> DocLayout {
        self.generation += 1;
        let g = self.generation;
        let notes = notes.clone();

        let heads = doc.head_labels();

        let mut pages: Vec<Page> = Vec::new();
        let mut sections = Vec::with_capacity(doc.sections.len());
        let mut events: Vec<(usize, Event)> = Vec::new();
        let mut endnotes: Vec<StoryId> = Vec::new();
        for (si, sec) in doc.sections.iter().enumerate() {
            let (pw, ph) = sec.page.size();
            let (bx, by, bw, bh) = sec.page.body();
            let body = Rect { x: bx as f32, y: by as f32, w: bw as f32, h: bh as f32 };
            let width = body.w;
            let nd: NoteDef = sec.notes;
            let new_page = |pages: &mut Vec<Page>| pages.push(Page::new(si, pw as f32, ph as f32, body));
            let bottom = body.y + body.h;
            let (pages0, events0, endnotes0) = (pages.len(), events.len(), endnotes.len());
            let mut reserve: HashMap<usize, f32> = HashMap::new();
            let mut col_limits: HashMap<(usize, i32), f32> = HashMap::new();
            let mut pass = 0;
            let (mut y, places) = loop {
                pages.truncate(pages0);
                events.truncate(events0);
                endnotes.truncate(endnotes0);
                let mut conflicts: Vec<(usize, f32)> = Vec::new();
                let mut balance_req: Vec<((usize, i32), f32)> = Vec::new();
                let mut region = RegionLines::default();
                let mut deepest: HashMap<usize, f32> = HashMap::new();
                let reserved = |pg: usize| reserve.get(&pg).copied().unwrap_or(0.0);
                new_page(&mut pages);
                events.push((pages.len() - 1, Event::SectionStart(sec.start_page)));
                let mut y = body.y;
                let mut flow = Flow::new(sec.page.columns, body.y);

                let mut active: Vec<Float> = Vec::new();
                let mut later: Vec<(usize, Arc<TableLayout>, f32, f32)> = Vec::new();
                let mut blocks: Vec<Float> = Vec::new();
                let mut note_carry: Vec<(StoryId, Arc<StoryLayout>, f32)> = Vec::new();
                let mut carry_from = 0usize;
                let mut places = Vec::with_capacity(sec.paras.len());
                for (pi, para) in sec.paras.iter().enumerate() {
                    let new_cols = para.objects().iter().find_map(|o| match o.kind {
                        ObjectKind::Columns(def) => Some(def),
                        _ => None,
                    });
                    if let Some(def) = new_cols.filter(|d| *d != flow.cols && (d.count > 1 || flow.cols.count > 1)) {
                        let key = (pages.len() - 1, flow.region_top as i32);
                        if flow.multi() && region.key == Some(key) && !col_limits.contains_key(&key) {
                            if let Some(h) = region.balanced_height(flow.cols.count as usize) {
                                if flow.region_top + h + 0.5 < flow.max_y.max(y) {
                                    balance_req.push((key, flow.region_top + h));
                                }
                            }
                        }
                        y = flow.restart(pages.last_mut().unwrap(), body, y, def);
                    }
                    let col_w = flow.cols.max_width(body.w);
                    let ctx = NumCtx { page: pages.len() as u32, total: None, note: None, notes: &notes, note_style: nd.style, heads: &heads };
                    let labels = labels_for(para, ctx);
                    let pt = if para.objects().iter().any(|o| o.placement().is_some()) {
                        self.para_tables(doc, para, ctx, overlay, false, 0)
                    } else {
                        ParaTables { sizes: Vec::new(), tables: Vec::new() }
                    };
                    let ps = doc.para_shape(para.para_shape);
                    let paper = (pw as f32, ph as f32);
                    let est = (pages.len() - 1, flow.col, y + ps.space_before as f32);
                    let limit = |pages: &Vec<Page>| bottom - pages.last().unwrap().notes_height.max(reserved(pages.len() - 1));
                    let (mut own, wraps) = wrap_boxes(&pt, &active, est, flow.column(body), col_w, body, paper, limit(&pages));
                    let ovl = overlay.filter(|o| o.at(None, si, pi));
                    let mut layout = self.para_layout(para, doc, col_w, &labels, &pt.sizes, heads.get(&para.id()), &wraps, ovl);
                    let mut cur_wraps = wraps;
                    if (ps.page_break_before || para.page_break) && !pages.last().unwrap().is_empty() {
                        flow.close(pages.last_mut().unwrap(), body, y);
                        new_page(&mut pages);
                        flow = Flow::new(flow.cols, body.y);
                        y = body.y;
                    } else if para.column_break && !pages.last().unwrap().is_empty() {
                        flow.next_column(&mut pages, &new_page, body, &mut y);
                    }
                    let mut para_hidden = false;
                    let mut note_ids = Vec::new();
                    notes_in(doc, para, 0..para.len() + 1, false, 0, &mut note_ids);
                    let simple = pt.tables.is_empty() && note_ids.is_empty();
                    if simple && ps.keep_with_next && layout.lines.len() > 0 {
                        if let Some(next) = sec.paras.get(pi + 1) {
                            let nlabels = labels_for(next, ctx);
                            let narrow: Vec<WrapBox> = narrow_box(col_w, flow.column(body).1, -f32::MAX / 4.0).into_iter().collect();
                            let nl = self.para_layout(next, doc, col_w, &nlabels, &[], heads.get(&next.id()), &narrow, None);
                            let page = pages.last().unwrap();
                            let limit = bottom - page.notes_height.max(reserved(pages.len() - 1));
                            let mine = y + layout.space_before + layout.height;
                            let nps = doc.para_shape(next.para_shape);
                            let upto = |k: usize| -> f32 {
                                let ls = &nl.lines[..k.min(nl.lines.len())];
                                ls.iter().rev().skip(1).map(|l| l.advance).sum::<f32>() + ls.last().map_or(0.0, |l| l.height)
                            };
                            let first = if nps.keep_lines {
                                upto(nl.lines.len())
                            } else if nps.widow_orphan {
                                upto(2)
                            } else {
                                upto(1)
                            };
                            if !page.is_empty()
                                && mine <= limit
                                && mine + layout.space_after + nl.space_before + first > limit
                                && layout.space_before + layout.height + layout.space_after + nl.space_before + first <= body.h
                            {
                                flow.next_column(&mut pages, &new_page, body, &mut y);
                            }
                        }
                    }
                    y += layout.space_before;
                    let (para_page, para_top) = (pages.len() - 1, y);
                    if (para_page, flow.col, para_top) != est {
                        let at = (para_page, flow.col, para_top);
                        let (o2, w2) = wrap_boxes(&pt, &active, at, flow.column(body), col_w, body, paper, limit(&pages));
                        if w2 != cur_wraps {
                            layout = self.para_layout(para, doc, col_w, &labels, &pt.sizes, heads.get(&para.id()), &w2, ovl);
                            cur_wraps = w2;
                        }
                        own = o2;
                    }
                    active.extend(own.next.iter().map(|(_, f)| *f));
                    let hint = if simple {
                        let page = pages.last().unwrap();
                        self.break_hint(ps, &layout, y, bottom - page.notes_height.max(reserved(pages.len() - 1)))
                    } else {
                        None
                    };
                    let mut bands = Vec::new();
                    let mut floats = Vec::new();
                    let mut pending: Vec<(usize, Float, bool)> = Vec::new();
                    let (cx0, cw0) = flow.column(body);
                    for (k, &(_, off, pl, ref tl)) in pt.tables.iter().enumerate() {
                        if pl.inline {
                            continue;
                        }
                        let (ow, _) = tl.outer();
                        let x = match pl.horz_rel {
                            RelTo::Paper => align_in(0.0, pw as f32, ow, pl.horz_align, pl.horz_offset as f32),
                            RelTo::Page => align_in(body.x, body.w, ow, pl.horz_align, pl.horz_offset as f32),
                            _ => align_in(cx0, cw0, ow, pl.horz_align, pl.horz_offset as f32),
                        } + tl.out[0];
                        if let Some((_, f)) = own.next.iter().find(|(i, _)| *i == k) {
                            later.push((f.page, tl.clone(), f.x0 + tl.out[0], f.y0 + tl.out[2]));
                            continue;
                        }
                        let wrapped = own.has(k);
                        let takes_place = !wrapped && matches!(pl.wrap, Wrap::TopAndBottom | Wrap::Square);
                        let para_rel = matches!(pl.vert_rel, RelTo::Para | RelTo::Column);
                        let rect = float_rect(&pl, tl, (cx0, cw0), body, paper, para_top);
                        let movable = (tl.picture.is_some() || tl.drawing.is_some()) && rect.3 <= bottom;
                        if takes_place && para_rel && !movable {
                            bands.push((pl.vert_offset as f32, tl.clone(), x));
                        } else {
                            if takes_place {
                                let (x0, x1, y0, y1) = rect;
                                let from = if para_rel { 0 } else { layout.line_of(off, false) };
                                pending.push((from, Float { page: para_page, col: flow.col, x0, x1, y0, y1, flow: pl.flow }, para_rel));
                            }
                            floats.push((off, pl, tl.clone(), x));
                        }
                    }
                    bands.sort_by(|a, b| a.0.total_cmp(&b.0));
                    let mut bi = 0;
                    let mut line_bottom = para_top;
                    let objs = furniture_objects(doc, para);
                    let mut line_pages = Vec::with_capacity(layout.lines.len());
                    let mut line_xs = Vec::with_capacity(layout.lines.len());
                    let mut wrap_at = (para_page, flow.col);
                    let mut li = 0;
                    let mut redo = false;
                    while li < layout.lines.len() {
                        let line = &layout.lines[li];
                        while bi < bands.len() {
                            let by = if pages.len() - 1 == para_page { para_top + bands[bi].0 } else { y };
                            if y + line.height <= by {
                                break;
                            }
                            y = line_bottom.max(by);
                            let before = pages.len();
                            flow_table(&mut pages, &new_page, &mut y, body, &bands[bi].1, bands[bi].2);
                            if pages.len() != before {
                                flow = Flow::new(flow.cols, body.y);
                            }
                            flow.max_y = flow.max_y.max(y);
                            line_bottom = y;
                            bi += 1;
                        }
                        let mut line_notes = Vec::new();
                        let mut ids = Vec::new();
                        notes_in(doc, para, line.start..line.end.max(line.start + 1), false, 0, &mut ids);
                        for story in ids {
                            let nctx = NumCtx { note: notes.get(&story).copied(), ..ctx };
                            line_notes.push((story, self.story_layout(doc, story, width, nctx, overlay)));
                        }
                        let extra = |page: &Page| {
                            let mut h = 0.0;
                            for (k, (_, sl)) in line_notes.iter().enumerate() {
                                let first = page.footnotes.is_empty() && k == 0;
                                h += sl.height + if first { (nd.above_line + nd.below_line) as f32 } else { nd.between as f32 };
                            }
                            h
                        };
                        let mine = blocks.len();
                        blocks.extend(pending.iter().filter(|p| p.0 == li).map(|p| Float { page: pages.len() - 1, ..p.1 }));
                        let mine_rel: Vec<Option<(f32, f32)>> =
                            pending.iter().filter(|p| p.0 == li).map(|p| p.2.then(|| (p.1.y0 - para_top, p.1.y1 - p.1.y0))).collect();
                        skip_blocks(&blocks, &mut y, line.height, pages.len() - 1, flow.column(body));
                        let mut forced = !redo && hint == Some(li) && pages.len() - 1 == para_page;
                        redo = false;
                        let can_split = flow.cols.count <= 1 && !line_notes.is_empty();
                        let mut hide_line = false;
                        loop {
                            if !note_carry.is_empty() && pages.len() - 1 > carry_from {
                                carry_from = pages.len() - 1;
                                place_note_carry(pages.last_mut().unwrap(), &mut note_carry, &nd, bottom);
                            }
                            let page = pages.last().unwrap();
                            let need = if can_split { extra(page) - note_tail(&line_notes) } else { extra(page) };
                            let notes_h = (page.notes_height + need).max(reserved(pages.len() - 1));
                            let capped = flow.col + 1 < flow.cols.count as usize
                                && col_limits.get(&(pages.len() - 1, flow.region_top as i32)).is_some_and(|&l| y + line.height > l + 0.5);
                            if !((forced || capped || y + line.height + notes_h > bottom) && !page.is_empty()) {
                                break;
                            }
                            if sec.view.hide_empty_line && para.is_empty() && !forced && flow.col + 1 >= flow.cols.count as usize {
                                hide_line = true;
                                break;
                            }
                            forced = false;
                            let fresh = flow.next_column(&mut pages, &new_page, body, &mut y);
                            y += if li == 0 { layout.space_before } else { 0.0 };
                            let pg = pages.len() - 1;
                            for (b, rel) in blocks[mine..].iter_mut().zip(&mine_rel) {
                                if let Some((dy, h)) = *rel {
                                    b.y0 = if pg == para_page { para_top } else { body.y } + dy;
                                    b.y1 = b.y0 + h;
                                }
                                b.page = pg;
                            }
                            skip_blocks(&blocks, &mut y, line.height, pg, flow.column(body));
                            if fresh {
                                break;
                            }
                        }
                        let here = (pages.len() - 1, flow.col);
                        if here != wrap_at && blocks.len() == mine {
                            wrap_at = here;
                            let rel: f32 = layout.lines[..li].iter().map(|l| l.advance).sum();
                            let (hx, hw) = flow.column(body);
                            let mut w: Vec<WrapBox> =
                                cur_wraps.iter().filter(|b| b.y0 < rel).map(|b| WrapBox { y1: b.y1.min(rel), ..*b }).collect();
                            for f in active.iter().filter(|f| f.page == here.0 && f.col == here.1 && f.y1 > y) {
                                if let Some((left, right, hole)) = float_wrap(f, hx, hw) {
                                    let right = right + (col_w - hw).max(0.0);
                                    w.push(WrapBox { y0: rel + f.y0 - y, y1: rel + f.y1 - y, left, right, hole });
                                }
                            }
                            w.extend(narrow_box(col_w, hw, rel));
                            if w != cur_wraps {
                                let nl = self.para_layout(para, doc, col_w, &labels, &pt.sizes, heads.get(&para.id()), &w, ovl);
                                let same = nl.lines.len() > li
                                    && nl.lines[..li].iter().zip(&layout.lines[..li]).all(|(a, b)| (a.start, a.end) == (b.start, b.end));
                                if same {
                                    layout = nl;
                                    cur_wraps = w;
                                    redo = true;
                                    continue;
                                }
                            }
                        }
                        if hide_line {
                            para_hidden = true;
                            y -= layout.space_before;
                        }
                        let (col_x, col_width) = flow.column(body);
                        let pg = pages.len() - 1;
                        let mut add = extra(&pages[pg]);
                        let mut split_last: Option<f32> = None;
                        if can_split {
                            let room = bottom - (y + line.height) - pages[pg].notes_height.max(reserved(pg));
                            if add > room + 0.5 {
                                let last_h = line_notes.last().map_or(0.0, |n| n.1.height);
                                if let Some(cut) = story_cut(&line_notes.last().unwrap().1, room - (add - last_h)) {
                                    add -= last_h - cut;
                                    split_last = Some(cut);
                                }
                            }
                        }
                        if add > 0.0 && deepest.get(&pg).is_some_and(|&d| d + pages[pg].notes_height + add > bottom + 0.5) {
                            conflicts.push((pg, pages[pg].notes_height + add));
                        }
                        let d = deepest.entry(pg).or_insert(f32::MIN);
                        *d = d.max(y + line.height);
                        if flow.multi() && !hide_line {
                            let key = (pg, flow.region_top as i32);
                            if region.key != Some(key) {
                                region = RegionLines { key: Some(key), plain: true, ..Default::default() };
                            }
                            let first = li == 0;
                            region.items.push(RegionLine {
                                gap: if first { region.space_after + layout.space_before } else { 0.0 },
                                gap_top: if first { layout.space_before } else { 0.0 },
                                height: line.height,
                                advance: line.advance,
                            });
                            if add > 0.0 || !blocks.is_empty() || !active.is_empty() || (first && para.column_break) || flow.cols.sizes.is_some() {
                                region.plain = false;
                            }
                        }
                        let y_at = if hide_line { y.min(bottom - line.height).max(body.y) } else { y };
                        let page = &mut pages[pg];
                        page.lines.push(PlacedLine { para: pi, line: li, y: y_at, x: col_x, w: col_width });
                        line_xs.push(col_x);
                        page.notes_height += add;
                        let n_notes = line_notes.len();
                        for (k, (story, sl)) in line_notes.into_iter().enumerate() {
                            let visible = split_last.filter(|_| k + 1 == n_notes).map(|cut| (0.0, cut));
                            if let Some((_, cut)) = visible {
                                note_carry.push((story, sl.clone(), cut));
                                carry_from = pg;
                            }
                            page.footnotes.push(Block { story, x: body.x, y: 0.0, layout: sl, cell: None, clip: None, visible });
                        }
                        for (_, off, pl, tl) in &pt.tables {
                            if pl.inline && layout.line_of(*off, false) == li {
                                let (_, oh) = tl.outer();
                                let x = col_x + layout.x_of(li, *off) + tl.out[0];
                                let top = y + line.baseline - oh * BASELINE_RATIO + tl.out[2];
                                emit_table(page, tl, x, top, 0..tl.rows.len() - 1, 0..0);
                            }
                        }
                        line_pages.push((pg, y_at));
                        if !hide_line {
                            line_bottom = y + line.height;
                            y += line.advance;
                        }
                        flow.max_y = flow.max_y.max(y);
                        li += 1;
                    }
                    while bi < bands.len() {
                        let same = pages.len() - 1 == para_page;
                        let mut by = if same { line_bottom.max(para_top + bands[bi].0) } else { line_bottom };
                        let before = pages.len();
                        flow_table(&mut pages, &new_page, &mut by, body, &bands[bi].1, bands[bi].2);
                        if pages.len() != before {
                            flow = Flow::new(flow.cols, body.y);
                        }
                        y = if pages.len() == before { y.max(by) } else { by };
                        flow.max_y = flow.max_y.max(y);
                        line_bottom = by;
                        bi += 1;
                    }
                    for (off, pl, tl, x) in floats {
                        let pg = line_pages[layout.line_of(off, false)].0;
                        let (_, oh) = tl.outer();
                        let y0 = match pl.vert_rel {
                            RelTo::Paper => align_in(0.0, ph as f32, oh, pl.vert_align, pl.vert_offset as f32),
                            RelTo::Page => align_in(body.y, body.h, oh, pl.vert_align, pl.vert_offset as f32),
                            _ => (if pg == para_page { para_top } else { body.y }) + pl.vert_offset as f32,
                        };
                        emit_table(&mut pages[pg], &tl, x, y0 + tl.out[2], 0..tl.rows.len() - 1, 0..0);
                    }
                    if !para_hidden {
                        y += layout.space_after;
                    }
                    flow.max_y = flow.max_y.max(y);
                    for &(off, kind) in &objs {
                        let page = line_pages[layout.line_of(off, false)].0;
                        match kind {
                            ObjectKind::HeaderFooter { footer, pages: side, story } => {
                                events.push((page, Event::HeaderFooter { footer, side, story }))
                            }
                            ObjectKind::PageNum(pn) => events.push((page, Event::PageNum(pn, para.shape_at(off)))),
                            ObjectKind::NewPageNum(n) => events.push((page, Event::NewNum(n))),
                            _ => {}
                        }
                    }
                    notes_in(doc, para, 0..para.len() + 1, true, 0, &mut endnotes);
                    let x = line_xs.first().copied().unwrap_or(body.x);
                    region.space_after = layout.space_after;
                    if !bands.is_empty() {
                        region.plain = false;
                    }
                    places.push(ParaPlace { layout, x, lines: line_pages, xs: line_xs });
                    active.extend(own.here.into_iter().map(|(_, f)| f));
                    let (cur_page, cur_col) = (pages.len() - 1, flow.col);
                    active.retain(|f| f.page > cur_page || (f.page == cur_page && f.col == cur_col && f.y1 > y));
                    blocks.retain(|b| b.page == cur_page);
                    later.retain(|(pg, tl, x, y0)| {
                        let Some(page) = pages.get_mut(*pg) else { return true };
                        emit_table(page, tl, *x, *y0, 0..tl.rows.len() - 1, 0..0);
                        false
                    });
                }
                while !note_carry.is_empty() {
                    new_page(&mut pages);
                    let before = note_carry.iter().map(|c| c.2).sum::<f32>();
                    place_note_carry(pages.last_mut().unwrap(), &mut note_carry, &nd, bottom);
                    if !note_carry.is_empty() && note_carry.iter().map(|c| c.2).sum::<f32>() <= before {
                        note_carry.clear();
                    }
                    y = body.y;
                }
                for (pg, tl, x, y0) in later.drain(..) {
                    while pages.len() <= pg {
                        new_page(&mut pages);
                    }
                    emit_table(&mut pages[pg], &tl, x, y0, 0..tl.rows.len() - 1, 0..0);
                }

                if flow.multi() {
                    y = flow.close(pages.last_mut().unwrap(), body, y);
                }
                if (conflicts.is_empty() && balance_req.is_empty()) || pass >= 3 {
                    break (y, places);
                }
                pass += 1;
                for (pg, h) in conflicts {
                    let r = reserve.entry(pg).or_insert(0.0);
                    *r = r.max(h);
                }
                col_limits.extend(balance_req);
            };

            if si + 1 == doc.sections.len() && !endnotes.is_empty() {
                let limit = |p: &Page| bottom - p.notes_height;
                y += nd.above_line as f32;
                if y > limit(pages.last().unwrap()) {
                    new_page(&mut pages);
                    y = body.y;
                }
                let len = nd.line_len(bw) as f32;
                pages.last_mut().unwrap().rules.push(Rule { x: body.x, y, w: len, thickness: nd.line_width.max(1) as f32 });
                y += nd.below_line as f32;
                for &story in &endnotes {
                    let nctx = NumCtx {
                        page: pages.len() as u32,
                        total: None,
                        note: notes.get(&story).copied(),
                        notes: &notes,
                        note_style: nd.style,
                        heads: &heads,
                    };
                    let sl = self.story_layout(doc, story, width, nctx, overlay);
                    if y + sl.height > limit(pages.last().unwrap()) && !pages.last().unwrap().is_empty() {
                        new_page(&mut pages);
                        y = body.y;
                    }
                    let h = sl.height;
                    let page = pages.last_mut().unwrap();
                    emit_story_tables(page, &sl, body.x, y);
                    page.endnotes.push(Block { story, x: body.x, y, layout: sl, cell: None, clip: None, visible: None });
                    y += h + nd.between as f32;
                }
            }
            sections.push(places);
        }

        for page in &mut pages {
            if page.footnotes.is_empty() {
                continue;
            }
            let nd = doc.sections[page.section].notes;
            let top = page.body.y + page.body.h - page.notes_height;
            let line_y = top + nd.above_line as f32;
            let len = nd.line_len(page.body.w as i32) as f32;
            page.rules.push(Rule { x: page.body.x, y: line_y, w: len, thickness: nd.line_width.max(1) as f32 });
            let mut ny = line_y + nd.below_line as f32;
            let w = page.body.w;
            for b in &mut page.footnotes {
                let (v0, v1) = b.visible.unwrap_or((0.0, b.layout.height));
                b.y = ny - v0;
                b.clip = b.visible.map(|_| Rect { x: b.x, y: ny, w, h: v1 - v0 });
                ny += v1 - v0 + nd.between as f32;
            }
            let notes: Vec<(Arc<StoryLayout>, f32, f32)> =
                page.footnotes.iter().map(|b| (b.layout.clone(), b.x, b.y)).collect();
            for (sl, x, y) in notes {
                emit_story_tables(page, &sl, x, y);
            }
        }

        self.place_page_furniture(doc, &mut pages, events, &notes, &heads, overlay);
        self.cache.retain(|_, c| c.used == g);
        DocLayout { pages, sections }
    }

    fn place_page_furniture(
        &mut self,
        doc: &Document,
        pages: &mut [Page],
        mut events: Vec<(usize, Event)>,
        notes: &HashMap<StoryId, u32>,
        heads: &HashMap<ParaId, HeadLabel>,
        overlay: Option<&Overlay>,
    ) {
        events.sort_by_key(|e| e.0);
        let total = pages.len() as u32;
        let (mut header, mut footer): ([Option<StoryId>; 2], [Option<StoryId>; 2]) = ([None; 2], [None; 2]);
        let mut page_num: Option<(PageNumber, u16)> = None;
        let mut number = 0;
        let mut ei = 0;
        for (pi, page) in pages.iter_mut().enumerate() {
            let mut restart = None;
            while ei < events.len() && events[ei].0 <= pi {
                match events[ei].1 {
                    Event::SectionStart(n) if n > 0 => restart = Some(n),
                    Event::SectionStart(_) => {}
                    Event::NewNum(n) => restart = Some(n),
                    Event::PageNum(pn, shape) => page_num = Some((pn, shape)),
                    Event::HeaderFooter { footer: is_footer, side, story } => {
                        let slot = if is_footer { &mut footer } else { &mut header };
                        match side {
                            PageSide::Both => *slot = [Some(story); 2],
                            PageSide::Odd => slot[0] = Some(story),
                            PageSide::Even => slot[1] = Some(story),
                        }
                    }
                }
                ei += 1;
            }
            number = restart.unwrap_or(number + 1);
            page.number = number;
            let parity = if number % 2 == 1 { 0 } else { 1 };
            let sec = &doc.sections[page.section];
            let m = sec.page.margin;
            let ctx = NumCtx { page: number, total: Some(total), note: None, notes, note_style: sec.notes.style, heads };
            let body = page.body;
            if let Some(id) = header[parity] {
                let sl = self.story_layout(doc, id, body.w, ctx, overlay);
                emit_story_tables(page, &sl, body.x, m.top as f32);
                page.header = Some(Block { story: id, x: body.x, y: m.top as f32, layout: sl, cell: None, clip: None, visible: None });
            }
            if let Some(id) = footer[parity] {
                let sl = self.story_layout(doc, id, body.w, ctx, overlay);
                let y = page.height - m.bottom as f32 - sl.height;
                emit_story_tables(page, &sl, body.x, y);
                page.footer = Some(Block { story: id, x: body.x, y, layout: sl, cell: None, clip: None, visible: None });
            }
            if let Some((pn, shape)) = page_num.filter(|(pn, _)| pn.pos != PageNumPos::None) {
                let (para, layout) = self.mark(doc, &pn.text(number), shape, page.width);
                let line = &layout.lines[0];
                let w = line.xs.last().unwrap() - line.xs[0];
                let h = line.height;
                let x = match pn.pos.side(number) {
                    -1 => body.x,
                    1 => body.x + body.w - w,
                    _ => body.x + (body.w - w) / 2.0,
                };
                let (area_top, area_h, margin_top, margin_h) = if pn.pos.is_top() {
                    (m.top as f32, m.header as f32, 0.0, m.top as f32)
                } else {
                    let bottom = page.height - m.bottom as f32;
                    (bottom - m.footer as f32, m.footer as f32, bottom, m.bottom as f32)
                };
                let mut y = if area_h >= h { area_top + (area_h - h) / 2.0 } else { margin_top + (margin_h - h) / 2.0 };
                let along = if pn.pos.is_top() {
                    page.header.as_ref().map(|b| (b, 0))
                } else {
                    page.footer.as_ref().map(|b| (b, b.layout.paras.len() - 1))
                };
                if let Some((b, pi)) = along {
                    let lines = &b.layout.paras[pi].lines;
                    let li = if pn.pos.is_top() { 0 } else { lines.len() - 1 };
                    y = b.y + b.layout.line_y(pi, li) + lines[li].baseline - line.baseline;
                }
                page.page_num = Some(Mark { para, layout, x, y });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use firefly_model::{Editor, Object, Pos, Selection};

    #[test]
    fn long_document_spans_pages_and_reuses_cache() {
        let mut ed = Editor::new(Document::new());
        let para = "가나다라마바사아자차카타파하 ".repeat(20);
        ed.insert_text(&vec![para.as_str(); 60].join("\n"));
        let mut engine = LayoutEngine::new(FontSystem::new());
        let l1 = engine.layout(&ed.doc, None);
        assert!(l1.pages.len() > 2, "pages = {}", l1.pages.len());
        for p in &l1.pages {
            for pl in &p.lines {
                assert!(pl.y >= p.body.y && pl.y < p.body.y + p.body.h);
            }
        }
        let l2 = engine.layout(&ed.doc, None);
        assert!(Arc::ptr_eq(&l1.sections[0][10].layout, &l2.sections[0][10].layout));
        ed.insert_text("추가");
        let l3 = engine.layout(&ed.doc, None);
        assert!(Arc::ptr_eq(&l1.sections[0][10].layout, &l3.sections[0][10].layout));
        assert!(!Arc::ptr_eq(&l1.sections[0][59].layout, &l3.sections[0][59].layout));
    }

    fn split_of_four_lines(fillers: usize, edit: impl Fn(&mut firefly_model::ParaShape)) -> Vec<usize> {
        split_of_lines(4, fillers, edit)
    }

    fn split_of_lines(n: usize, fillers: usize, edit: impl Fn(&mut firefly_model::ParaShape)) -> Vec<usize> {
        let mut ed = Editor::new(Document::new());
        let mut text = vec!["가"; fillers];
        text.push("첫째 줄");
        ed.insert_text(&text.join("\n"));
        for line in ["둘째 줄", "셋째 줄", "넷째 줄"].into_iter().take(n - 1) {
            ed.insert_line_break();
            ed.insert_text(line);
        }
        ed.set_selection(Selection::caret(Pos::new(0, fillers, 0)));
        ed.apply_para_shape(edit);
        let mut engine = LayoutEngine::new(FontSystem::new());
        let l = engine.layout(&ed.doc, None);
        l.pages.iter().map(|p| p.lines.iter().filter(|pl| pl.para == fillers).count()).collect()
    }

    fn fillers_for(first: usize) -> usize {
        (0..120)
            .find(|&k| split_of_four_lines(k, |_| {}).first() == Some(&first) && split_of_four_lines(k, |_| {}).len() > 1)
            .unwrap_or_else(|| panic!("{first}줄이 첫 쪽에 놓이는 경우가 없다"))
    }

    #[test]
    fn widow_orphan_control_keeps_two_lines_together() {
        let k = fillers_for(1);
        assert_eq!(split_of_four_lines(k, |_| {}), vec![1, 3]);
        assert_eq!(split_of_four_lines(k, |p| p.widow_orphan = true), vec![0, 4]);
        let k = fillers_for(3);
        assert_eq!(split_of_four_lines(k, |_| {}), vec![3, 1]);
        assert_eq!(split_of_four_lines(k, |p| p.widow_orphan = true), vec![2, 2]);
        let k = fillers_for(2);
        assert_eq!(split_of_four_lines(k, |p| p.widow_orphan = true), vec![2, 2]);
    }

    #[test]
    fn a_three_line_paragraph_with_its_last_line_alone_moves_whole() {
        let k = (0..120).find(|&k| split_of_lines(3, k, |_| {}) == vec![2, 1]).expect("2+1로 나뉘는 경우가 있어야 한다");
        assert_eq!(split_of_lines(3, k, |p| p.widow_orphan = true), vec![0, 3]);
        let k = (0..120).find(|&k| split_of_lines(3, k, |_| {}) == vec![1, 2]).expect("1+2로 나뉘는 경우가 있어야 한다");
        assert_eq!(split_of_lines(3, k, |p| p.widow_orphan = true), vec![0, 3]);
    }

    #[test]
    fn keep_lines_moves_the_whole_paragraph() {
        let k = fillers_for(2);
        assert_eq!(split_of_four_lines(k, |p| p.keep_lines = true), vec![0, 4]);
        assert_eq!(split_of_four_lines(0, |p| p.keep_lines = true), vec![4]);
    }

    #[test]
    fn hidden_empty_lines_only_vanish_at_the_top_of_an_overflowed_page() {
        let place = |hide: bool, text: &str, brk: Option<usize>| -> (usize, f32) {
            let mut doc = Document::new();
            doc.para_shapes[0].line_spacing = firefly_model::LineSpacing::Fixed(2050);
            let mut ed = Editor::new(doc);
            ed.insert_text(text);
            let mut doc = ed.doc;
            if let Some(i) = brk {
                doc.sections[0].paras[i].page_break = true;
            }
            doc.sections[0].view.hide_empty_line = hide;
            let body_y = doc.sections[0].page.body().1 as f32;
            let l = LayoutEngine::new(FontSystem::new()).layout(&doc, None);
            let ps = &l.sections[0];
            let (pg, y) = ps[ps.len() - 2].lines[0];
            (pg, y - body_y)
        };
        let natural: String = (1..=32).map(|i| format!("N{i:02}\n")).collect();
        let natural = format!("{natural}\n\nPAGE TWO TEXT\nEND");
        assert_eq!(place(false, &natural, None), (1, 4100.0), "끄면 빈 줄 둘 아래");
        assert_eq!(place(true, &natural, None), (1, 0.0), "켜면 둘째 쪽 맨 위");
        let tail: String = (1..=32).map(|i| format!("N{i:02}\n")).collect();
        let pages = |hide: bool| {
            let mut doc = Document::new();
            doc.para_shapes[0].line_spacing = firefly_model::LineSpacing::Fixed(2050);
            let mut ed = Editor::new(doc);
            ed.insert_text(&format!("{tail}\n"));
            let mut doc = ed.doc;
            doc.sections[0].view.hide_empty_line = hide;
            LayoutEngine::new(FontSystem::new()).layout(&doc, None).pages.len()
        };
        assert_eq!((pages(false), pages(true)), (2, 1));
        for hide in [false, true] {
            assert_eq!(place(hide, "\n\nFIRST TEXT\nSECOND", None), (0, 4100.0), "문서 첫머리 {hide}");
            assert_eq!(place(hide, "PAGE ONE\n\n\nPAGE TWO TEXT\nEND", Some(1)), (1, 4100.0), "쪽 나누기 뒤 {hide}");
        }
    }

    #[test]
    fn keep_with_next_pulls_a_heading_to_the_next_page() {
        let make = |fillers: usize, keep: bool| {
            let mut ed = Editor::new(Document::new());
            let mut text = vec!["가"; fillers];
            text.push("제목");
            text.push("본문 첫째 줄");
            ed.insert_text(&text.join("\n"));
            ed.insert_line_break();
            ed.insert_text("둘째 줄");
            ed.set_selection(Selection::caret(Pos::new(0, fillers, 0)));
            ed.apply_para_shape(|p| p.keep_with_next = keep);
            let mut engine = LayoutEngine::new(FontSystem::new());
            let l = engine.layout(&ed.doc, None);
            let page_of = |para: usize| l.pages.iter().position(|p| p.lines.iter().any(|pl| pl.para == para)).unwrap();
            (page_of(fillers), page_of(fillers + 1))
        };
        let k = (0..120).find(|&k| make(k, false) == (0, 1)).expect("제목과 본문이 갈리는 경우가 있어야 한다");
        assert_eq!(make(k, false), (0, 1));
        assert_eq!(make(k, true), (1, 1));
    }

    #[test]
    fn keep_with_next_follows_a_next_paragraph_that_keeps_its_lines() {
        let make = |fillers: usize, keep: bool| {
            let mut ed = Editor::new(Document::new());
            let mut text = vec!["가"; fillers];
            text.push("제목");
            text.push("본문 첫째 줄");
            ed.insert_text(&text.join("\n"));
            for line in ["둘째 줄", "셋째 줄", "넷째 줄"] {
                ed.insert_line_break();
                ed.insert_text(line);
            }
            ed.set_selection(Selection::caret(Pos::new(0, fillers + 1, 0)));
            ed.apply_para_shape(|p| p.keep_lines = true);
            ed.set_selection(Selection::caret(Pos::new(0, fillers, 0)));
            ed.apply_para_shape(|p| p.keep_with_next = keep);
            let mut engine = LayoutEngine::new(FontSystem::new());
            let l = engine.layout(&ed.doc, None);
            let page_of = |para: usize| l.pages.iter().position(|p| p.lines.iter().any(|pl| pl.para == para)).unwrap();
            (page_of(fillers), page_of(fillers + 1))
        };
        let k = (0..120).find(|&k| make(k, false) == (0, 1)).expect("본문이 다음 쪽으로 가는 경우가 있어야 한다");
        assert_eq!(make(k, true), (1, 1));
    }

    fn table_doc(rows: u16, inline: bool, text: impl Fn(usize) -> String) -> (Editor, Pos, Vec<StoryId>) {
        let mut ed = Editor::new(Document::new());
        ed.insert_text("표 앞 문장");
        let mut t = firefly_model::Table::new(rows, 2, 30000, 1, || ed.new_story(Vec::new()));
        t.place.inline = inline;
        t.cells[0].header = true;
        t.cells[1].header = true;
        let ids: Vec<StoryId> = t.stories().collect();
        let at = ed.insert_block_object(Arc::new(Object::new_table(t)));
        for (k, id) in ids.iter().enumerate() {
            ed.set_selection(Selection::caret(Pos::in_story(*id, 0, 0)));
            ed.insert_text(&text(k));
        }
        ed.set_selection(Selection::caret(Pos::new(0, 2, 0)));
        ed.insert_text("표 뒤 문장");
        (ed, at, ids)
    }

    fn float_picture(w: i32, h: i32, align: Side, wrap: Wrap) -> Arc<Object> {
        let mut p = firefly_model::Picture::new("i".into(), w, h, (w, h));
        p.place.inline = false;
        p.place.wrap = wrap;
        p.place.vert_rel = RelTo::Para;
        p.place.horz_rel = RelTo::Column;
        p.place.horz_align = align;
        Arc::new(Object::new_picture(p))
    }

    fn line_span(l: &DocLayout, doc: &Document, pl: &PlacedLine) -> (f32, f32) {
        let lay = &l.place(0, pl.para).layout;
        let ln = &lay.lines[pl.line];
        let text = &doc.sections[0].paras[pl.para].text()[ln.start..ln.end];
        let visible = ln.start + text.trim_end().len();
        (pl.x + ln.xs[0], pl.x + lay.x_of(pl.line, visible))
    }

    #[test]
    fn a_paragraph_anchored_picture_moved_down_lets_later_paragraphs_fill_the_space_above() {
        let mut ed = Editor::new(Document::new());
        let mut pic = float_picture(15000, 9000, Side::Start, Wrap::TopAndBottom);
        Arc::get_mut(&mut pic).unwrap().picture.as_mut().unwrap().place.vert_offset = 9000;
        ed.insert_object(pic);
        let text = (0..12).map(|i| format!("그림 시험 문단 {i:02} 이 문단은 글이 그림 옆이나 아래로 흐르는지 보려고 일부러 길게 쓴 문장입니다")).collect::<Vec<_>>();
        ed.insert_text(&text.join("\n"));
        let mut engine = LayoutEngine::new(FontSystem::new());
        let l = engine.layout(&ed.doc, None);
        let page = &l.pages[0];
        let pic = page.pictures[0].rect;
        assert!((pic.y - (page.body.y + 9000.0)).abs() < 1.0, "{} {}", pic.y, page.body.y);
        for pl in &page.lines {
            let h = l.place(0, pl.para).layout.lines[pl.line].height;
            assert!(pl.y + h <= pic.y + 0.5 || pl.y >= pic.y + pic.h - 0.5, "문단 {} 줄 {} 이 그림과 겹침", pl.para, pl.line);
        }
        assert!(page.lines.iter().any(|pl| pl.para >= 1 && pl.y + 1.0 < pic.y), "그림 위에 뒤 문단이 와야 함");
    }

    #[test]
    fn a_square_picture_that_would_overflow_the_page_moves_to_the_next_page_top() {
        let mut ed = Editor::new(Document::new());
        let mut lines = Vec::new();
        let long = "어울림 그림이 쪽 아래를 넘을 때 글이 어떻게 이어지는지 보려고 일부러 길게 쓴 문장입니다 ".repeat(8);
        for fillers in 30..60 {
            lines.clear();
            lines.extend((0..fillers).map(|i| format!("채움 문단 {i:02}")));
            lines.push(long.clone());
            let mut e = Editor::new(Document::new());
            e.insert_text(&lines.join("\n"));
            let mut engine = LayoutEngine::new(FontSystem::new());
            let l = engine.layout(&e.doc, None);
            let first = l.place(0, fillers).lines.first().map(|x| x.0);
            let last = l.place(0, fillers).lines.last().map(|x| x.0);
            if first == Some(0) && last == Some(1) {
                let bottom = l.pages[0].body.y + l.pages[0].body.h;
                let top = l.place(0, fillers).lines[0].1;
                if bottom - top < 12000.0 {
                    e.set_selection(Selection::caret(Pos::new(0, fillers, 0)));
                    e.insert_object(float_picture(15000, 15000, Side::End, Wrap::Square));
                    ed = e;
                    break;
                }
            }
        }
        let k = ed.doc.sections[0].paras.len() - 1;
        assert!(k > 0, "알맞은 채움 수를 못 찾음");
        let mut engine = LayoutEngine::new(FontSystem::new());
        let l = engine.layout(&ed.doc, None);
        assert!(l.pages[0].pictures.is_empty(), "그림이 첫 쪽에 남음");
        let p2 = &l.pages[1];
        let pic = p2.pictures[0].rect;
        assert!((pic.y - p2.body.y).abs() < 1.0, "그림 위 {} 본문 위 {}", pic.y, p2.body.y);
        let place = l.place(0, k);
        let (body0, body1) = (l.pages[0].body, p2.body);
        let text = ed.doc.sections[0].paras[k].text();
        for (li, &(pg, y)) in place.lines.iter().enumerate() {
            let ln = &place.layout.lines[li];
            let visible = ln.start + text[ln.start..ln.end].trim_end().len();
            let right = place.xs[li] + place.layout.x_of(li, visible);
            if pg == 0 {
                assert!(right > body0.x + body0.w * 0.8, "첫 쪽 줄 {li}이 짧아짐: {right}");
            } else if y + ln.height <= pic.y + pic.h {
                assert!(right <= pic.x + 0.5, "둘째 쪽 줄 {li}이 그림과 겹침: {right} > {}", pic.x);
            } else {
                assert!(right > body1.x + body1.w * 0.8 || li + 1 == place.lines.len(), "그림 아래 줄 {li}이 짧음");
            }
        }
    }

    #[test]
    fn page_anchored_top_and_bottom_object_pushes_lines_below_it() {
        for wrap in [Wrap::TopAndBottom, Wrap::Square] {
            let mut ed = Editor::new(Document::new());
            let body_w = ed.doc.sections[0].page.body().2;
            let w = if wrap == Wrap::Square { body_w * 9 / 10 } else { 12000 };
            let mut p = firefly_model::Picture::new("i".into(), w, 6000, (w, 6000));
            p.place.inline = false;
            p.place.wrap = wrap;
            p.place.vert_rel = RelTo::Page;
            p.place.horz_rel = RelTo::Page;
            p.place.vert_offset = 9000;
            ed.insert_object(Arc::new(Object::new_picture(p)));
            ed.insert_text(&"가나다라마바사 아자차카타파하 ".repeat(60));
            let mut engine = LayoutEngine::new(FontSystem::new());
            let l = engine.layout(&ed.doc, None);
            let page = &l.pages[0];
            let pic = page.pictures[0].rect;
            let lay = &l.place(0, 0).layout;
            let (mut above, mut below) = (0, 0);
            for pl in &page.lines {
                let h = lay.lines[pl.line].height;
                assert!(pl.y + h <= pic.y + 0.5 || pl.y >= pic.y + pic.h - 0.5, "{wrap:?}: 줄 {} 이 개체 띠에 걸림", pl.line);
                if pl.y < pic.y { above += 1 } else { below += 1 }
            }
            assert!(above >= 3 && below >= 3, "{wrap:?}: {above} {below}");
        }
    }

    #[test]
    fn square_wrap_shortens_lines_beside_a_right_aligned_picture() {
        let mut ed = Editor::new(Document::new());
        ed.insert_object(float_picture(12000, 9000, Side::End, Wrap::Square));
        ed.insert_text(&"가나다라마바사 아자차카타파하 ".repeat(60));
        let mut engine = LayoutEngine::new(FontSystem::new());
        let l = engine.layout(&ed.doc, None);
        let page = &l.pages[0];
        let pic = page.pictures[0].rect;
        let top = page.lines[0].y;
        let beside: Vec<_> = page.lines.iter().filter(|pl| pl.y < pic.y + pic.h && pl.y + 1000.0 > pic.y).collect();
        let below: Vec<_> = page.lines.iter().filter(|pl| pl.y >= pic.y + pic.h).collect();
        assert!(beside.len() >= 4 && !below.is_empty(), "{} {}", beside.len(), below.len());
        assert_eq!(top, page.body.y);
        for pl in &beside {
            let (_, right) = line_span(&l, &ed.doc, pl);
            assert!(right <= pic.x + 1.0, "줄이 그림을 덮음: {right} > {}", pic.x);
        }
        let full = page.body.x + page.body.w;
        assert!(below.iter().any(|pl| line_span(&l, &ed.doc, pl).1 > pic.x + 1.0), "그림 아래에서는 폭이 돌아와야 함 {full}");
    }

    #[test]
    fn square_wrap_on_the_left_pushes_the_text_to_the_right_of_the_picture() {
        let mut ed = Editor::new(Document::new());
        ed.insert_object(float_picture(12000, 6000, Side::Start, Wrap::Square));
        ed.insert_text(&"가나다라마바사 아자차카타파하 ".repeat(40));
        let mut engine = LayoutEngine::new(FontSystem::new());
        let l = engine.layout(&ed.doc, None);
        let page = &l.pages[0];
        let pic = page.pictures[0].rect;
        let beside: Vec<_> = page.lines.iter().filter(|pl| pl.y < pic.y + pic.h && pl.y + 1000.0 > pic.y).collect();
        assert!(beside.len() >= 3);
        for pl in &beside {
            let (left, _) = line_span(&l, &ed.doc, pl);
            assert!(left >= pic.x + pic.w - 1.0, "줄이 그림 속에서 시작함: {left} < {}", pic.x + pic.w);
        }
    }

    #[test]
    fn a_centered_square_picture_splits_lines_on_both_sides() {
        for flow in [TextFlow::BothSides, TextFlow::LeftOnly] {
            let mut ed = Editor::new(Document::new());
            let mut p = firefly_model::Picture::new("i".into(), 15000, 9000, (15000, 9000));
            p.place = Placement { inline: false, wrap: Wrap::Square, flow, vert_rel: RelTo::Para, horz_rel: RelTo::Column, horz_align: Side::Center, ..p.place };
            ed.insert_object(Arc::new(Object::new_picture(p)));
            ed.insert_text(&"가나다라마바사 아자차카타파하 ".repeat(40));
            let mut engine = LayoutEngine::new(FontSystem::new());
            let l = engine.layout(&ed.doc, None);
            let page = &l.pages[0];
            let pic = page.pictures[0].rect;
            let beside: Vec<_> = page.lines.iter().filter(|pl| pl.y < pic.y + pic.h && pl.y + 1000.0 > pic.y).collect();
            assert!(beside.len() >= 4, "{}", beside.len());
            for pl in &beside {
                let lay = &l.place(0, pl.para).layout;
                let line = &lay.lines[pl.line];
                match flow {
                    TextFlow::BothSides => {
                        let (g, end_a) = line.gap.expect("가운데 그림 옆 줄은 두 토막");
                        assert!(pl.x + end_a <= pic.x + 1.0, "왼쪽 토막이 그림을 덮음: {} > {}", pl.x + end_a, pic.x);
                        assert!(pl.x + line.xs[g] >= pic.x + pic.w - 1.0, "오른쪽 토막이 그림 속에서 시작");
                        assert!(line.cluster_right(g - 1) == end_a && line.spans(line.xs[0], *line.xs.last().unwrap()).len() == 2);
                    }
                    _ => {
                        assert!(line.gap.is_none());
                        assert!(line_span(&l, &ed.doc, pl).1 <= pic.x + 1.0);
                    }
                }
            }
            assert!(page.lines.iter().filter(|pl| pl.y >= pic.y + pic.h).all(|pl| l.place(0, pl.para).layout.lines[pl.line].gap.is_none()));
            if flow == TextFlow::BothSides {
                let pl = beside[1];
                let lay = &l.place(0, pl.para).layout;
                let line = &lay.lines[pl.line];
                let (g, _) = line.gap.unwrap();
                let off = lay.clusters[line.clusters.start + g].start;
                assert!(pl.x + lay.x_of(pl.line, off) >= pic.x + pic.w - 1.0);
            }
        }
    }
    #[test]
    fn a_tall_wrapped_picture_makes_the_following_paragraphs_wrap_too() {
        let mut ed = Editor::new(Document::new());
        ed.insert_object(float_picture(12000, 16000, Side::End, Wrap::Square));
        ed.insert_text("짧은 첫 문단");
        ed.insert_text("\n");
        ed.insert_text(&"가나다라마바사 아자차카타파하 ".repeat(60));
        let mut engine = LayoutEngine::new(FontSystem::new());
        let l = engine.layout(&ed.doc, None);
        let page = &l.pages[0];
        let pic = page.pictures[0].rect;
        let second: Vec<_> = page.lines.iter().filter(|pl| pl.para == 1).collect();
        let beside: Vec<_> = second.iter().filter(|pl| pl.y < pic.y + pic.h && pl.y + 1000.0 > pic.y).collect();
        assert!(beside.len() >= 4, "{}", beside.len());
        for pl in &beside {
            assert!(line_span(&l, &ed.doc, pl).1 <= pic.x + 1.0, "둘째 문단 줄이 그림을 덮음");
        }
        assert!(second.iter().filter(|pl| pl.y >= pic.y + pic.h).any(|pl| line_span(&l, &ed.doc, pl).1 > pic.x + 1.0));
    }

    #[test]
    fn a_picture_that_leaves_no_room_for_text_falls_back_to_top_and_bottom() {
        let mut ed = Editor::new(Document::new());
        let body_w = Document::new().sections[0].page.body().2;
        ed.insert_object(float_picture(body_w * 9 / 10, 5000, Side::Start, Wrap::Square));
        ed.insert_text(&"가나다라마바사 ".repeat(30));
        let mut engine = LayoutEngine::new(FontSystem::new());
        let l = engine.layout(&ed.doc, None);
        let page = &l.pages[0];
        let pic = page.pictures[0].rect;
        assert!(page.lines.iter().all(|pl| pl.y >= pic.y + pic.h - 1.0), "글이 그림 아래로 가야 함");
    }

    #[test]
    fn two_columns_picture_wrap_stays_inside_its_column() {
        let mut ed = Editor::new(Document::new());
        ed.doc.sections[0].page.columns = two_columns();
        ed.insert_object(float_picture(6000, 7000, Side::End, Wrap::Square));
        ed.insert_text(&"가나다라마바사 아자차카타파하 ".repeat(120));
        let mut engine = LayoutEngine::new(FontSystem::new());
        let l = engine.layout(&ed.doc, None);
        let page = &l.pages[0];
        let pic = page.pictures[0].rect;
        let first_col = page.body.x;
        for pl in page.lines.iter().filter(|pl| pl.x == first_col && pl.y < pic.y + pic.h && pl.y + 1000.0 > pic.y) {
            assert!(line_span(&l, &ed.doc, pl).1 <= pic.x + 1.0);
        }
        let second = page.lines.iter().find(|pl| pl.x > first_col).expect("둘째 단");
        assert_eq!(second.w, page.lines[0].w);
    }

    fn two_columns() -> ColumnDef {
        ColumnDef::even(2, 1000, true)
    }

    fn column_xs(page: &Page) -> Vec<i32> {
        let mut xs: Vec<i32> = page.lines.iter().map(|pl| pl.x.round() as i32).collect();
        xs.sort();
        xs.dedup();
        xs
    }

    #[test]
    fn unequal_columns_keep_each_line_inside_its_own_column() {
        let mut ed = Editor::new(Document::new());
        let sizes = firefly_model::ColSizes::new(3, &[15291, 873, 7864, 873, 7867]);
        ed.doc.sections[0].page.columns = ColumnDef { sizes, ..ColumnDef::even(3, 1133, false) };
        ed.insert_text(&"가나다라마바사 아자차카타파하 ".repeat(700));
        let mut engine = LayoutEngine::new(FontSystem::new());
        let l = engine.layout(&ed.doc, None);
        let page = &l.pages[0];
        let body = page.body;
        let cols = ed.doc.sections[0].page.columns;
        let xs = column_xs(page);
        assert_eq!(xs.len(), 3, "{xs:?}");
        let text = ed.doc.sections[0].paras[0].text();
        let lay = &l.place(0, 0).layout;
        for pl in &page.lines {
            let k = (0..3).find(|&k| (body.x + cols.column(body.w, k).0 - pl.x).abs() < 1.0).expect("단 왼쪽");
            let w = cols.width_of(body.w, k);
            assert!((pl.w - w).abs() < 1.0, "단 {k} 너비 {} != {w}", pl.w);
            let ln = &lay.lines[pl.line];
            let visible = ln.start + text[ln.start..ln.end].trim_end().len();
            let right = lay.x_of(pl.line, visible);
            assert!(right <= w + 1.0, "단 {k} 줄 {}이 단을 넘음: {right} > {w}", pl.line);
            if k == 0 && pl.line + 1 < lay.lines.len() {
                assert!(right > cols.width_of(body.w, 1) * 1.5, "넓은 단 줄 {}이 좁음: {right}", pl.line);
            }
        }
    }

    #[test]
    fn text_flows_down_the_first_column_then_up_into_the_second() {
        let mut ed = Editor::new(Document::new());
        ed.doc.sections[0].page.columns = two_columns();
        ed.insert_text(&"가나다라마바사 ".repeat(900));
        let mut engine = LayoutEngine::new(FontSystem::new());
        let l = engine.layout(&ed.doc, None);
        assert!(l.pages.len() >= 2, "{}", l.pages.len());
        let page = &l.pages[0];
        let body = page.body;
        let cw = ((body.w - 1000.0) / 2.0).round() as i32;
        assert_eq!(column_xs(page), vec![body.x.round() as i32, body.x.round() as i32 + cw + 1000]);
        assert!(page.lines.iter().all(|pl| (pl.w - cw as f32).abs() < 1.0));
        let first: Vec<_> = page.lines.iter().filter(|pl| pl.x == body.x).collect();
        let second: Vec<_> = page.lines.iter().filter(|pl| pl.x > body.x).collect();
        assert_eq!(second[0].y, body.y);
        let last = first.last().unwrap();
        let para = &l.place(0, 0).layout;
        assert!(last.y + para.lines[last.line].height <= body.y + body.h + 0.5);
        assert!(body.y + body.h - (last.y + para.lines[last.line].advance) < para.lines[last.line].advance + 1.0);
        let p2 = &l.pages[1];
        assert_eq!(p2.lines[0].x, body.x);
        assert_eq!(p2.lines[0].y, body.y);
        assert_eq!(page.vrules.len(), 1);
        assert!((page.vrules[0].x - (body.x + cw as f32 + 500.0)).abs() < 1.0);
        let place = l.place(0, 0);
        assert_eq!(place.xs.len(), place.layout.lines.len());
        assert!(place.xs.iter().any(|&x| x > body.x) && place.line_x(0) == body.x);
    }

    #[test]
    fn column_break_jumps_to_the_next_column_and_a_single_column_section_is_unchanged() {
        let mut ed = Editor::new(Document::new());
        ed.doc.sections[0].page.columns = two_columns();
        ed.insert_text("첫 단 글");
        ed.insert_column_break();
        ed.insert_text("둘째 단 글");
        let mut engine = LayoutEngine::new(FontSystem::new());
        let l = engine.layout(&ed.doc, None);
        let page = &l.pages[0];
        assert_eq!(page.lines.len(), 2);
        assert!(page.lines[1].x > page.lines[0].x);
        assert_eq!(page.lines[1].y, page.body.y);
        ed.doc.sections[0].page.columns = ColumnDef::default();
        let l = engine.layout(&ed.doc, None);
        assert_eq!(l.pages.len(), 2);
    }

    #[test]
    fn a_columns_control_in_the_middle_changes_the_flow_from_that_paragraph() {
        let mut ed = Editor::new(Document::new());
        ed.insert_text("제목 한 줄");
        ed.insert_text("\n");
        ed.insert_object(Arc::new(Object::new(ObjectKind::Columns(two_columns()))));
        ed.insert_text(&"단 글 ".repeat(40));
        ed.insert_text("\n");
        ed.insert_object(Arc::new(Object::new(ObjectKind::Columns(ColumnDef::default()))));
        ed.insert_text("끝 글");
        let mut engine = LayoutEngine::new(FontSystem::new());
        let l = engine.layout(&ed.doc, None);
        let page = &l.pages[0];
        let body = page.body;
        let title = l.place(0, 0);
        let mid = l.place(0, 1);
        let tail = l.place(0, 2);
        assert_eq!(page.lines[0].w, body.w);
        assert!(page.lines.iter().any(|pl| pl.para == 1 && pl.w < body.w));
        let left = mid.xs.iter().filter(|&&x| x == body.x).count();
        let right = mid.xs.len() - left;
        assert!(right > 0 && left.abs_diff(right) <= 1, "왼쪽 {left} 오른쪽 {right}");
        let tail_line = page.lines.iter().find(|pl| pl.para == 2).unwrap();
        assert_eq!(tail_line.w, body.w);
        let mid_bottom = page.lines.iter().filter(|pl| pl.para == 1).map(|pl| pl.y + mid.layout.lines[pl.line].advance).fold(0.0, f32::max);
        assert!(tail_line.y >= mid_bottom - 1.0, "{} {}", tail_line.y, mid_bottom);
        let _ = (title, tail);
    }

    #[test]
    fn a_column_region_starting_at_the_page_bottom_never_overflows() {
        let text = (0..40).map(|i| format!("다단 시험 문단 {i:02} 단을 나누면 이 글이 첫 단 아래까지 찬 뒤 다음 단 위로 이어집니다")).collect::<Vec<_>>();
        let mut base = Document::new();
        base.sections[0].page.columns = two_columns();
        let mut ed = Editor::new(base);
        ed.insert_text(&text.join("\n"));
        let base = ed.doc.clone();
        let three = ColumnDef::even(3, 1000, false);
        let mut engine = LayoutEngine::new(FontSystem::new());
        for k in 10..40 {
            let mut ed = Editor::new(base.clone());
            ed.insert_object_at(Pos::new(0, k, 0), Arc::new(Object::new(ObjectKind::Columns(three))));
            let l = engine.layout(&ed.doc, None);
            for (pg, page) in l.pages.iter().enumerate() {
                let bottom = page.body.y + page.body.h;
                for pl in &page.lines {
                    let h = l.place(0, pl.para).layout.lines[pl.line].height;
                    assert!(pl.y + h <= bottom + 0.5, "k={k} 쪽 {pg} 문단 {} 줄 {}: {} > {bottom}", pl.para, pl.line, pl.y + h);
                }
            }
        }
    }

    #[test]
    fn a_column_region_ending_mid_page_is_balanced() {
        let mut ed = Editor::new(Document::new());
        ed.insert_text("제목");
        ed.insert_text("\n");
        ed.insert_object(Arc::new(Object::new(ObjectKind::Columns(two_columns()))));
        let body: Vec<String> = (1..70).map(|i| format!("다단 시험 문단 {i:02} 단을 나누면 이 글이 첫 단 아래까지 찬 뒤 다음 단 위로 이어집니다")).collect();
        ed.insert_text(&body.join("\n"));
        ed.insert_text("\n");
        ed.insert_object(Arc::new(Object::new(ObjectKind::Columns(ColumnDef::default()))));
        ed.insert_text("끝 글 한 단");
        let mut engine = LayoutEngine::new(FontSystem::new());
        let l = engine.layout(&ed.doc, None);
        let last_para = ed.doc.sections[0].paras.len() - 1;
        let tail_page = l.pages.iter().position(|p| p.lines.iter().any(|pl| pl.para == last_para)).unwrap();
        assert!(tail_page >= 1, "두 단 영역이 둘째 쪽까지 가야 시험이 됨");
        let page = &l.pages[tail_page];
        let bx = page.body.x;
        let two: Vec<_> = page.lines.iter().filter(|pl| pl.para != last_para && pl.w < page.body.w).collect();
        let bottom = |xs: &mut dyn Iterator<Item = &&PlacedLine>| xs.map(|pl| pl.y + l.place(0, pl.para).layout.lines[pl.line].height).fold(0.0, f32::max);
        let left = bottom(&mut two.iter().filter(|pl| pl.x == bx));
        let right = bottom(&mut two.iter().filter(|pl| pl.x > bx));
        let line_h = l.place(0, 1).layout.lines[0].advance;
        assert!(right > 0.0 && (left - right).abs() <= line_h + 1.0, "왼쪽 아래 {left} 오른쪽 아래 {right}");
        let tail = page.lines.iter().find(|pl| pl.para == last_para).unwrap();
        assert!(tail.y >= left.max(right) - 1.0);
        let p0 = &l.pages[0];
        assert!(p0.lines.iter().any(|pl| pl.x > p0.body.x));
    }

    fn head_texts(l: &DocLayout, count: usize) -> Vec<Option<String>> {
        (0..count).map(|p| l.place(0, p).layout.head.as_ref().map(|h| h.text.clone())).collect()
    }

    #[test]
    fn outline_numbers_follow_edits_after_a_cached_layout() {
        let mut ed = Editor::new(Document::new());
        let h1 = ed.doc.style_by_name("개요 1", "Outline 1").unwrap();
        ed.insert_text("가\n나\n다");
        for p in 0..3 {
            ed.set_selection(Selection::caret(Pos::new(0, p, 0)));
            ed.apply_style(h1);
        }
        let mut engine = LayoutEngine::new(FontSystem::new());
        let l = engine.layout(&ed.doc, None);
        let some = |s: &str| Some(s.to_string());
        assert_eq!(head_texts(&l, 3), [some("1."), some("2."), some("3.")]);
        ed.set_selection(Selection::caret(Pos::new(0, 0, 0)));
        ed.apply_style(0);
        let l = engine.layout(&ed.doc, None);
        assert_eq!(head_texts(&l, 3), [None, some("1."), some("2.")]);
        assert!(l.place(0, 1).layout.lines[0].xs[0] > l.place(0, 0).layout.lines[0].xs[0]);
    }

    #[test]
    fn numbered_paragraphs_inside_table_cells_continue_the_body_count() {
        let (mut ed, _, ids) = table_doc(1, true, |_| "칸".into());
        let h1 = ed.doc.style_by_name("개요 1", "Outline 1").unwrap();
        ed.set_selection(Selection::caret(Pos::new(0, 0, 0)));
        ed.apply_style(h1);
        ed.set_selection(Selection::caret(Pos::in_story(ids[1], 0, 0)));
        ed.apply_style(h1);
        let mut engine = LayoutEngine::new(FontSystem::new());
        let l = engine.layout(&ed.doc, None);
        let page = &l.pages[0];
        let cell = page.cells.iter().find(|b| b.story == ids[1]).unwrap();
        assert_eq!(cell.layout.paras[0].head.as_ref().map(|h| h.text.as_str()), Some("2."));
        assert_eq!(l.place(0, 0).layout.head.as_ref().map(|h| h.text.as_str()), Some("1."));
    }

    #[test]
    fn inline_table_grows_with_cell_text() {
        let (mut ed, at, ids) = table_doc(2, true, |_| "칸".into());
        let mut engine = LayoutEngine::new(FontSystem::new());
        let l = engine.layout(&ed.doc, None);
        let h0 = l.place(0, at.para).layout.lines[0].height;
        assert_eq!(h0, 2.0 * 1282.0 + 2.0 * 283.0);
        let page = &l.pages[0];
        assert_eq!(page.cell_boxes.len(), 4);
        assert!(page.cells.iter().any(|b| b.story == ids[3] && b.cell.is_some()));
        ed.set_selection(Selection::caret(Pos::in_story(ids[2], 0, "칸".len())));
        ed.insert_text("\n둘째 줄");
        let l = engine.layout(&ed.doc, None);
        assert_eq!(l.place(0, at.para).layout.lines[0].height, h0 + 1600.0);
    }

    #[test]
    fn footnote_in_a_cell_is_numbered_and_placed() {
        let (mut ed, _, ids) = table_doc(2, true, |_| "칸".into());
        let n1 = ed.new_story(vec![Paragraph::from_text("본문 각주", 0, 0, 0)]);
        let n2 = ed.new_story(vec![Paragraph::from_text("칸 각주", 0, 0, 0)]);
        ed.set_selection(Selection::caret(Pos::new(0, 0, 0)));
        ed.insert_object(Arc::new(Object::new(ObjectKind::Note { endnote: false, story: n1 })));
        ed.set_selection(Selection::caret(Pos::in_story(ids[2], 0, "칸".len())));
        ed.insert_object(Arc::new(Object::new(ObjectKind::Note { endnote: false, story: n2 })));
        let mut engine = LayoutEngine::new(FontSystem::new());
        let l = engine.layout(&ed.doc, None);
        let page = &l.pages[0];
        assert_eq!(page.footnotes.iter().map(|b| b.story).collect::<Vec<_>>(), vec![n1, n2]);
        let cell = page.cells.iter().find(|b| b.story == ids[2]).unwrap();
        assert!(cell.layout.paras[0].items.iter().any(|it| it.label.as_deref() == Some("2)")));
    }

    #[test]
    fn floating_table_splits_across_pages_with_header_rows() {
        let (ed, _, ids) = table_doc(60, false, |k| format!("{k}번 칸"));
        let mut engine = LayoutEngine::new(FontSystem::new());
        let l = engine.layout(&ed.doc, None);
        assert!(l.pages.len() >= 2, "pages = {}", l.pages.len());
        let on = |p: &Page, id: StoryId| p.cell_boxes.iter().filter(|c| c.story == id).count();
        for p in &l.pages[..l.pages.len() - 1] {
            assert_eq!(on(p, ids[0]), 1);
        }
        let body_total: usize = l.pages.iter().map(|p| on(p, ids[10])).sum();
        assert_eq!(body_total, 1);
        for p in &l.pages {
            for c in &p.cell_boxes {
                assert!(c.rect.y + c.rect.h <= p.body.y + p.body.h + 1.0);
            }
        }
        let last = l.pages.iter().rposition(|p| !p.cell_boxes.is_empty()).unwrap();
        let tail = l.place(0, 2).lines[0];
        assert_eq!(tail.0, last);
        let bottom = l.pages[last].cell_boxes.iter().map(|c| c.rect.y + c.rect.h).fold(0.0, f32::max);
        assert!(tail.1 >= bottom);
    }

    #[test]
    fn a_tall_cell_splits_across_pages_between_lines() {
        let make = |split: firefly_model::TableSplit| {
            let mut ed = Editor::new(Document::new());
            ed.insert_text("표 앞 문장");
            let mut t = firefly_model::Table::new(1, 1, 30000, 1, || ed.new_story(Vec::new()));
            t.place.inline = false;
            t.split = split;
            let story = t.cells[0].story;
            ed.insert_block_object(Arc::new(Object::new_table(t)));
            ed.set_selection(Selection::caret(Pos::in_story(story, 0, 0)));
            let lines: Vec<String> = (0..90).map(|k| format!("{k}번째 줄")).collect();
            ed.insert_text(&lines.join("\n"));
            (ed, story)
        };
        let (ed, story) = make(firefly_model::TableSplit::Cell);
        let mut engine = LayoutEngine::new(FontSystem::new());
        let l = engine.layout(&ed.doc, None);
        let pages: Vec<&Page> = l.pages.iter().filter(|p| p.cell_boxes.iter().any(|c| c.story == story)).collect();
        assert!(pages.len() >= 2, "나뉘지 않았다: {}쪽", l.pages.len());
        let mut covered = Vec::new();
        for p in &pages {
            let b = p.cells.iter().find(|b| b.story == story).expect("나뉜 칸 글");
            let cell = b.cell.unwrap();
            assert!(cell.y + cell.h <= p.body.y + p.body.h + 1.0, "{cell:?}");
            let (a, z) = b.visible.unwrap();
            assert!(b.clip.is_some());
            covered.push((a, z));
        }
        assert_eq!(covered[0].0, 0.0);
        for w in covered.windows(2) {
            assert!(w[1].0 >= w[0].1 - 0.5 && w[1].0 - w[0].1 < 1000.0, "{covered:?}");
        }
        let sl = &pages[0].cells.iter().find(|b| b.story == story).unwrap().layout;
        let total: usize = sl.paras.iter().map(|p| p.lines.len()).sum();
        let shown: usize = covered
            .iter()
            .map(|&(a, z)| {
                (0..sl.paras.len())
                    .flat_map(|pi| (0..sl.paras[pi].lines.len()).map(move |li| (pi, li)))
                    .filter(|&(pi, li)| {
                        let y = sl.line_y(pi, li);
                        y + 0.01 >= a && y < z
                    })
                    .count()
            })
            .sum();
        assert_eq!(shown, total);
        let (ed, story) = make(firefly_model::TableSplit::Rows);
        let l = engine.layout(&ed.doc, None);
        let blocks: usize = l.pages.iter().map(|p| p.cells.iter().filter(|b| b.story == story).count()).sum();
        assert_eq!(blocks, 1);
    }

    #[test]
    fn merged_rows_move_together_to_next_page() {
        let mut ed = Editor::new(Document::new());
        ed.insert_text("표 앞 문장");
        let mut t = firefly_model::Table::new(61, 2, 30000, 1, || ed.new_story(Vec::new()));
        t.place.inline = false;
        let mut merged = Vec::new();
        for r in (1..61).step_by(4) {
            let (nt, _) = t.merge(r, 0, r + 3, 0).unwrap();
            t = nt;
            merged.push(t.cells[t.cell_at(r as usize, 0).unwrap()].story);
        }
        ed.insert_block_object(Arc::new(Object::new_table(t)));
        let mut engine = LayoutEngine::new(FontSystem::new());
        let l = engine.layout(&ed.doc, None);
        assert!(l.pages.len() >= 2, "pages = {}", l.pages.len());
        for id in merged {
            let n: usize = l.pages.iter().map(|p| p.cell_boxes.iter().filter(|c| c.story == id).count()).sum();
            assert_eq!(n, 1, "{id:?}");
        }
    }

    #[test]
    fn header_inside_a_table_cell_applies() {
        let mut ed = Editor::new(Document::new());
        ed.insert_text(&vec!["가나다라마바사 ".repeat(30); 60].join("\n"));
        let header = ed.new_story(vec![Paragraph::from_text("칸 속 머리말", 0, 0, 0)]);
        ed.set_selection(Selection::caret(Pos::new(0, 0, 0)));
        let t = Table::new(1, 1, 20000, 0, || ed.new_story(Vec::new()));
        let cell = t.cells[0].story;
        ed.insert_block_object(Arc::new(Object::new_table(t)));
        ed.set_selection(Selection::caret(Pos::in_story(cell, 0, 0)));
        ed.insert_object(Arc::new(Object::new(ObjectKind::HeaderFooter { footer: false, pages: PageSide::Both, story: header })));
        let mut engine = LayoutEngine::new(FontSystem::new());
        let l = engine.layout(&ed.doc, None);
        assert!(l.pages.len() > 1);
        for p in &l.pages {
            assert_eq!(p.header.as_ref().map(|b| b.story), Some(header));
        }
    }

    #[test]
    fn a_footnote_in_the_second_column_shortens_the_first_column_too() {
        let text = (0..40).map(|i| format!("다단 시험 문단 {i:02} 단을 나누면 이 글이 첫 단 아래까지 찬 뒤 다음 단 위로 이어집니다")).collect::<Vec<_>>();
        let mut base = Document::new();
        base.sections[0].page.columns = two_columns();
        let mut ed = Editor::new(base);
        ed.insert_text(&text.join("\n"));
        let mut engine = LayoutEngine::new(FontSystem::new());
        let before = engine.layout(&ed.doc, None);
        let body = before.pages[0].body;
        let second: Vec<_> = before.pages[0].lines.iter().filter(|pl| pl.x > body.x).collect();
        let para = second[second.len() / 2].para;
        let note = ed.new_story(vec![Paragraph::from_text(&"두 줄이 되도록 길게 쓴 각주 글입니다 ".repeat(6), 0, 0, 0)]);
        let end = ed.doc.sections[0].paras[para].len();
        ed.set_selection(Selection::caret(Pos::new(0, para, end)));
        ed.insert_object(Arc::new(Object::new(ObjectKind::Note { endnote: false, story: note })));
        let l = engine.layout(&ed.doc, None);
        let page = &l.pages[0];
        assert_eq!(page.footnotes.len(), 1, "각주는 1쪽에");
        let limit = body.y + body.h - page.notes_height;
        for pl in &page.lines {
            let h = l.place(0, pl.para).layout.lines[pl.line].height;
            assert!(pl.y + h <= limit + 0.5, "문단 {} 줄 {} (x {}) 아래 {} > 각주 위 {limit}", pl.para, pl.line, pl.x, pl.y + h);
        }
        let last_first = |l: &DocLayout| l.pages[0].lines.iter().filter(|pl| pl.x == body.x).map(|pl| (pl.para, pl.line)).max().unwrap();
        assert!(last_first(&l) < last_first(&before));
    }

    fn doc_with_notes(n: usize, at: &[(usize, usize)]) -> (Editor, Vec<StoryId>) {
        let mut ed = Editor::new(Document::new());
        ed.insert_text(&(0..n).map(|k| format!("문단 {k:02}")).collect::<Vec<_>>().join("\n"));
        let mut ids = Vec::new();
        for &(p, lines) in at {
            let paras: Vec<Paragraph> = (0..lines).map(|k| Paragraph::from_text(&format!("각주 줄 {k:02}"), 0, 0, 0)).collect();
            let note = ed.new_story(paras);
            let len = ed.doc.sections[0].paras[p].len();
            ed.set_selection(Selection::caret(Pos::new(0, p, len)));
            ed.insert_object(Arc::new(Object::new(ObjectKind::Note { endnote: false, story: note })));
            ids.push(note);
        }
        (ed, ids)
    }

    #[test]
    fn a_long_footnote_continues_on_the_next_page() {
        let mut engine = LayoutEngine::new(FontSystem::new());
        let per_page = {
            let (ed, _) = doc_with_notes(200, &[]);
            let l = engine.layout(&ed.doc, None);
            l.pages[0].lines.len()
        };
        let anchor = per_page - 8;
        let (ed, ids) = doc_with_notes(per_page * 2, &[(anchor, 30)]);
        let l = engine.layout(&ed.doc, None);
        let note = ids[0];
        let blocks: Vec<(usize, Option<(f32, f32)>)> = l
            .pages
            .iter()
            .enumerate()
            .flat_map(|(i, p)| p.footnotes.iter().filter(|b| b.story == note).map(move |b| (i, b.visible)))
            .collect();
        assert!(blocks.len() >= 2, "{blocks:?}");
        let p0 = blocks[0].0;
        assert!(l.pages[p0].lines.iter().any(|pl| pl.para == anchor));
        let mut at = 0.0;
        for (k, (p, v)) in blocks.iter().enumerate() {
            assert_eq!(*p, p0 + k);
            let (a, z) = v.unwrap();
            assert_eq!(a, at);
            assert!(z > a);
            at = z;
        }
        let note_h = l.pages[p0].footnotes.iter().find(|b| b.story == note).unwrap().layout.height;
        assert_eq!(at, note_h);
        for p in blocks.iter().map(|b| &l.pages[b.0]) {
            let bottom = p.body.y + p.body.h;
            for b in &p.footnotes {
                let c = b.clip.unwrap();
                assert!(c.y + c.h <= bottom + 1.0, "각주가 쪽 아래를 넘음");
            }
            let note_top = p.footnotes.iter().map(|b| b.clip.map_or(b.y, |c| c.y)).fold(f32::MAX, f32::min);
            for pl in &p.lines {
                assert!(pl.y < note_top);
            }
        }
    }

    #[test]
    fn footnotes_can_restart_on_every_page() {
        let mut engine = LayoutEngine::new(FontSystem::new());
        let (mut ed, ids) = doc_with_notes(120, &[(2, 1), (5, 1), (70, 1), (75, 1)]);
        let label = |l: &DocLayout, p: usize| l.place(0, p).layout.items.iter().find_map(|it| it.label.clone());
        let l = engine.layout(&ed.doc, None);
        assert_eq!(label(&l, 70).as_deref(), Some("3)"));
        let pg = |l: &DocLayout, id: StoryId| l.pages.iter().position(|p| p.footnotes.iter().any(|b| b.story == id)).unwrap();
        assert_ne!(pg(&l, ids[0]), pg(&l, ids[2]), "각주 셋째는 다른 쪽이어야 시험이 된다");
        ed.doc.sections[0].notes.numbering = firefly_model::NoteNumbering::PerPage;
        let l = engine.layout(&ed.doc, None);
        assert_eq!(label(&l, 2).as_deref(), Some("1)"));
        assert_eq!(label(&l, 5).as_deref(), Some("2)"));
        assert_eq!(label(&l, 70).as_deref(), Some("1)"));
        assert_eq!(label(&l, 75).as_deref(), Some("2)"));
        ed.doc.sections[0].notes.numbering = firefly_model::NoteNumbering::PerSection;
        ed.doc.sections[0].notes.start = 5;
        let l = engine.layout(&ed.doc, None);
        assert_eq!(label(&l, 2).as_deref(), Some("5)"));
        assert_eq!(label(&l, 75).as_deref(), Some("8)"));
    }

    #[test]
    fn header_footer_page_number_and_footnotes() {
        let mut ed = Editor::new(Document::new());
        let para = "가나다라마바사아자차카타파하 ".repeat(20);
        ed.insert_text(&vec![para.as_str(); 40].join("\n"));
        let header = ed.new_story(vec![Paragraph::from_text("머리말", 0, 0, 0)]);
        let note = ed.new_story(vec![Paragraph::from_text("각주 내용", 0, 0, 0)]);
        ed.set_selection(Selection::caret(Pos::new(0, 0, 0)));
        ed.insert_object(Arc::new(Object::new(ObjectKind::HeaderFooter {
            footer: false,
            pages: PageSide::Both,
            story: header,
        })));
        ed.insert_object(Arc::new(Object::new(ObjectKind::PageNum(PageNumber {
            side: Some('-'),
            ..Default::default()
        }))));
        ed.set_selection(Selection::caret(Pos::new(0, 3, 9)));
        ed.insert_object(Arc::new(Object::new(ObjectKind::Note { endnote: false, story: note })));

        let mut engine = LayoutEngine::new(FontSystem::new());
        let l = engine.layout(&ed.doc, None);
        assert!(l.pages.len() > 1);
        for (i, p) in l.pages.iter().enumerate() {
            assert_eq!(p.number, i as u32 + 1);
            assert_eq!(p.header.as_ref().map(|b| b.story), Some(header));
            let mark = p.page_num.as_ref().unwrap();
            assert_eq!(mark.para.text(), format!("- {} -", i + 1));
            assert!(mark.y > p.body.y + p.body.h);
        }
        let first = &l.pages[0];
        assert_eq!(first.footnotes.len(), 1);
        assert!(first.notes_height > 0.0);
        let note_top = first.footnotes[0].y;
        let last = first.lines.last().unwrap();
        let lay = &l.place(0, last.para).layout;
        assert!(last.y + lay.lines[last.line].height <= note_top);
        assert_eq!(l.story_blocks(note).count(), 1);
        assert_eq!(l.story_blocks(header).count(), l.pages.len());
        let anchor = &l.place(0, 3).layout;
        assert!(anchor.items.iter().any(|it| it.label.as_deref() == Some("1)")));

        let at = ed.find_objects(|k| matches!(k, ObjectKind::PageNum(_)))[0];
        let pn = PageNumber { pos: PageNumPos::TopRight, side: None, ..Default::default() };
        ed.replace_object(at, Arc::new(Object::new(ObjectKind::PageNum(pn))));
        let l = engine.layout(&ed.doc, None);
        let p = &l.pages[0];
        let (hb, mark) = (p.header.as_ref().unwrap(), p.page_num.as_ref().unwrap());
        let header_base = hb.y + hb.layout.line_y(0, 0) + hb.layout.paras[0].lines[0].baseline;
        assert!((header_base - (mark.y + mark.layout.lines[0].baseline)).abs() < 0.5);
        assert!(mark.x > p.body.x + p.body.w / 2.0);
    }
}

fn note_tail(notes: &[(StoryId, Arc<StoryLayout>)]) -> f32 {
    let Some((_, sl)) = notes.last() else { return 0.0 };
    let first = sl.paras.first().and_then(|p| p.lines.first()).map_or(sl.height, |l| l.height);
    (sl.height - first).max(0.0)
}

fn story_cut(sl: &StoryLayout, room: f32) -> Option<f32> {
    if sl.height <= room + 0.5 {
        return None;
    }
    let mut cut = None;
    for (pi, p) in sl.paras.iter().enumerate() {
        for (li, l) in p.lines.iter().enumerate() {
            let top = sl.line_y(pi, li);
            if top + l.height > room + 0.5 {
                return cut.filter(|&c: &f32| c > 0.0);
            }
            cut = Some(top + l.advance.max(l.height));
        }
    }
    None
}

fn place_note_carry(page: &mut Page, carry: &mut Vec<(StoryId, Arc<StoryLayout>, f32)>, nd: &NoteDef, bottom: f32) {
    let room_all = (bottom - page.body.y) * 0.5;
    let mut used = 0.0;
    let mut rest = Vec::new();
    for (k, (story, sl, from)) in std::mem::take(carry).into_iter().enumerate() {
        let gap = if page.footnotes.is_empty() { (nd.above_line + nd.below_line) as f32 } else { nd.between as f32 };
        let left = sl.height - from;
        let room = room_all - used - gap;
        let end = if left <= room + 0.5 || k > 0 && room <= 0.0 {
            sl.height
        } else {
            story_cut_from(&sl, from, room).unwrap_or(sl.height)
        };
        page.notes_height += end - from + gap;
        used += end - from + gap;
        page.footnotes.push(Block { story, x: page.body.x, y: 0.0, layout: sl.clone(), cell: None, clip: None, visible: Some((from, end)) });
        if end < sl.height - 0.5 {
            rest.push((story, sl, end));
        }
    }
    *carry = rest;
}

fn story_cut_from(sl: &StoryLayout, from: f32, room: f32) -> Option<f32> {
    let mut cut = None;
    for (pi, p) in sl.paras.iter().enumerate() {
        for (li, l) in p.lines.iter().enumerate() {
            let top = sl.line_y(pi, li);
            if top + 0.5 < from {
                continue;
            }
            if top + l.height - from > room + 0.5 {
                return cut.filter(|&c: &f32| c > from + 0.5);
            }
            cut = Some(top + l.advance.max(l.height));
        }
    }
    None
}

fn note_numbers(doc: &Document) -> HashMap<StoryId, u32> {
    let mut notes: HashMap<StoryId, u32> = HashMap::new();
    for endnote in [false, true] {
        let mut n = 0u32;
        for (si, s) in doc.sections.iter().enumerate() {
            if !endnote && (si == 0 || s.notes.numbering != firefly_model::NoteNumbering::Continuous) {
                n = s.notes.start.max(1) - 1;
            }
            let mut ids = Vec::new();
            for p in &s.paras {
                notes_in(doc, p, 0..p.len() + 1, endnote, 0, &mut ids);
            }
            for id in ids {
                if let std::collections::hash_map::Entry::Vacant(e) = notes.entry(id) {
                    n = n.saturating_add(1);
                    e.insert(n);
                }
            }
        }
    }
    notes
}
