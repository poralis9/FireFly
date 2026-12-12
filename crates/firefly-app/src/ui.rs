use std::sync::Arc;

use firefly_layout::{Block, DocLayout, FontSystem, ItemKind, LayoutEngine, Overlay, Page, ParaLayout, Rect};
use firefly_model::{
    Align, Border, BorderFill, CharShape, Color, Document, Editor, Lang, LineShape, LineSpacing, NumKind, OBJECT_CHAR,
    Object, ObjectKind,
    PageDef, PageNumPos, PageNumber, PageSide, Paragraph, Picture, Pos, Script, Selection, ShadowKind, StoryId, Strikeout,
    Table,
    Underline,
    UnderlinePos, mm,
};

use crate::canvas::Canvas;
use crate::find::{FindBar, Marks};
use crate::glyphs::GlyphCache;
use crate::image::ImageCache;
use crate::menu::MenuBar;
use crate::panel::{self, Act, Item as PanelItem, PagePanel, PanelState};
use crate::sheet::Sheet;
use crate::shapes::ShapeCache;
use crate::widgets::{
    Cmd, Dialog, FormatState, HAlign, ListView, PALETTE, Painter, Popup, PopupKind, SIZES, SPACINGS, TABLE_COLS,
    Toolbar, toolbar_height,
};

mod captions;
mod cellsize;
mod columns;
mod defsheets;
mod drawings;
mod equations;
mod finding;
mod menus;
mod pictures;
mod printing;
mod sheets;

use drawings::Frame;
pub use captions::CaptionOp;
pub use drawings::DrawOp;
pub use menus::MenuKey;

const PAGE_GAP: f32 = 1200.0;
const STATUS_H: f32 = 26.0;

mod color {
    pub const DESK: u32 = 0xE3E5E8;
    pub const PAGE: u32 = 0xFFFFFF;
    pub const SHADOW: u32 = 0x000000;
    pub const MARGIN_MARK: u32 = 0xC2C7CE;
    pub const SELECTION: u32 = 0x2F6FEB;
    pub const CARET: u32 = 0x101418;
    pub const PREEDIT: u32 = 0x2F6FEB;
    pub const STATUS_BG: u32 = 0xF4F5F7;
    pub const STATUS_LINE: u32 = 0xD3D7DD;
    pub const STATUS_TEXT: u32 = 0x4A5059;
    pub const ERROR_TEXT: u32 = 0xC0262D;
    pub const OBJECT_FILL: u32 = 0xF3F5F8;
    pub const OBJECT_LINE: u32 = 0xC3C9D2;
    pub const OBJECT_TEXT: u32 = 0x8A929D;
    pub const NOTE_RULE: u32 = 0x3A3F46;
    pub const STORY_FRAME: u32 = 0x2F6FEB;
    pub const FOUND: u32 = 0xFFC400;
}

struct Geom {
    layout: Arc<ParaLayout>,
    xs: Vec<f32>,
    lines: Vec<(usize, f32)>,
}

fn grow(r: Rect, d: f32) -> Rect {
    Rect { x: r.x - d, y: r.y - d, w: r.w + 2.0 * d, h: r.h + 2.0 * d }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileCmd {
    New,
    Open,
    Save,
    Picture,
    SaveAs,
    Print,
    ExportPdf,
    Quit,
    Cut,
    Copy,
    Paste,
}

#[derive(Clone, Copy, Debug)]
pub struct PicHit {
    at: Pos,
    pub handle: usize,
    page: usize,
    rect: Rect,
}

struct PicDrag {
    hit: PicHit,
    orig: Paragraph,
    frame: Frame,
    last: Option<Frame>,
    start: (f32, f32),
    crop: bool,
}

pub const MOVE_HANDLE: usize = 99;
pub const VERTEX_HANDLE: usize = 100;

struct FreshStory {
    id: StoryId,
    section: usize,
    page: PageDef,
    mark: u64,
    created: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct CellSel {
    at: Pos,
    anchor: usize,
    focus: usize,
    extend: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BorderHit {
    at: Pos,
    pub vertical: bool,
    index: usize,
    origin: f32,
}

struct BorderDrag {
    hit: BorderHit,
    page: usize,
    orig: Paragraph,
    table: Table,
    last: Option<Table>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableOp {
    RowAbove,
    RowBelow,
    ColLeft,
    ColRight,
    DeleteRow,
    DeleteCol,
    Merge,
    Split,
    LinesAll,
    LinesOuterBold,
    LinesNone,
    Fill,
    FillNone,
    DeleteTable,
}

impl TableOp {
    pub const MENU: [(TableOp, &'static str); 14] = [
        (TableOp::RowAbove, "위에 줄 넣기"),
        (TableOp::RowBelow, "아래에 줄 넣기"),
        (TableOp::ColLeft, "왼쪽에 칸 넣기"),
        (TableOp::ColRight, "오른쪽에 칸 넣기"),
        (TableOp::DeleteRow, "줄 지우기"),
        (TableOp::DeleteCol, "칸 지우기"),
        (TableOp::Merge, "칸 합치기 (끌어서 고른 칸)"),
        (TableOp::Split, "합친 칸 나누기"),
        (TableOp::LinesAll, "선: 모두 가는 실선"),
        (TableOp::LinesOuterBold, "선: 바깥선 굵게"),
        (TableOp::LinesNone, "선: 모두 없애기"),
        (TableOp::Fill, "칸 배경색 ▸"),
        (TableOp::FillNone, "칸 배경 지우기"),
        (TableOp::DeleteTable, "표 지우기"),
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PicOp {
    AsChar,
    Wrap,
    Flow,
    Original,
    FitWidth,
    Uncrop,
    Crop([i32; 4]),
    RotateRight,
    RotateLeft,
    FlipH,
    FlipV,
    Effect(firefly_model::PicEffect),
    Brighter,
    Darker,
    ResetLook,
    Delete,
}

impl PicOp {
    pub const MENU: [(PicOp, &'static str); 15] = [
        (PicOp::AsChar, "글자처럼 취급 켜기/끄기"),
        (PicOp::Wrap, "글이 옆으로 흐르게(어울림) 켜기/끄기"),
        (PicOp::Flow, "어울림 글 자리: 양쪽 → 왼쪽만 → 오른쪽만 → 넓은 쪽만"),
        (PicOp::Original, "원래 크기로"),
        (PicOp::FitWidth, "글 너비에 맞추기"),
        (PicOp::Uncrop, "자르기 풀기 (Ctrl+손잡이 끌기로 자름)"),
        (PicOp::RotateRight, "오른쪽으로 90° 돌리기"),
        (PicOp::RotateLeft, "왼쪽으로 90° 돌리기"),
        (PicOp::FlipH, "좌우 뒤집기"),
        (PicOp::FlipV, "상하 뒤집기"),
        (PicOp::Effect(firefly_model::PicEffect::Gray), "회색조"),
        (PicOp::Effect(firefly_model::PicEffect::BlackWhite), "흑백"),
        (PicOp::Brighter, "밝게"),
        (PicOp::Darker, "어둡게"),
        (PicOp::ResetLook, "회전·효과 원래대로"),
    ];
}

struct Preedit {
    text: String,
    cursor: Option<(usize, usize)>,
}

impl Preedit {
    fn caret(&self) -> usize {
        caret_in_preedit(self.text.len(), self.cursor)
    }
}

fn caret_in_preedit(len: usize, cursor: Option<(usize, usize)>) -> usize {
    match cursor {
        Some((_, end)) if end > 0 && end <= len => end,
        _ => len,
    }
}

pub struct Ui {
    pub editor: Editor,
    engine: LayoutEngine,
    layout: DocLayout,
    page_tops: Vec<f32>,
    content_height: f32,
    max_page_w: f32,
    dirty: bool,
    glyphs: GlyphCache,
    images: ImageCache,
    width: u32,
    height: u32,
    scale: f32,
    zoom: f32,
    scroll_x: f32,
    scroll_y: f32,
    preedit: Option<Preedit>,
    upstream: bool,
    goal_x: Option<f32>,
    pub caret_on: bool,
    pub focused: bool,
    toolbar: Toolbar,
    popup: Option<Popup>,
    families: Vec<String>,
    panel: Option<PagePanel>,
    story_page: usize,
    story_return: Option<Pos>,
    press_origin: Option<Pos>,
    fresh_story: Option<FreshStory>,
    cell_sel: Option<CellSel>,
    key_resize: Option<cellsize::KeyResize>,
    border_drag: Option<BorderDrag>,
    pub dialog: Option<Dialog>,
    pub message: Option<(String, bool)>,
    pub pending_file: Option<FileCmd>,
    pic_drag: Option<PicDrag>,
    find: Option<FindBar>,
    eq: Option<equations::EqEdit>,
    menu: MenuBar,
    sheet: Option<Sheet>,
    shape_cache: ShapeCache,
    shape_tool: Option<firefly_model::ShapeKind>,
    rubber: Option<drawings::Rubber>,
    drawing_clip: Option<drawings::DrawingClip>,
    multi: Vec<Pos>,
    border_pick: defsheets::BorderPick,
}

impl Ui {
    pub fn new(doc: Document, fonts: FontSystem) -> Self {
        Ui {
            editor: Editor::new(doc),
            engine: LayoutEngine::new(fonts),
            layout: DocLayout::default(),
            page_tops: Vec::new(),
            content_height: 0.0,
            max_page_w: 0.0,
            dirty: true,
            glyphs: GlyphCache::new(),
            images: ImageCache::default(),
            width: 800,
            height: 600,
            scale: 1.0,
            zoom: 1.0,
            scroll_x: 0.0,
            scroll_y: 0.0,
            preedit: None,
            upstream: false,
            goal_x: None,
            caret_on: true,
            focused: true,
            toolbar: Toolbar::default(),
            popup: None,
            families: Vec::new(),
            panel: None,
            story_page: 0,
            story_return: None,
            press_origin: None,
            fresh_story: None,
            cell_sel: None,
            key_resize: None,
            border_drag: None,
            dialog: None,
            message: None,
            pending_file: None,
            pic_drag: None,
            find: None,
            eq: None,
            menu: MenuBar::default(),
            sheet: None,
            shape_cache: ShapeCache::default(),
            shape_tool: None,
            rubber: None,
            drawing_clip: None,
            multi: Vec::new(),
            border_pick: defsheets::BorderPick::default(),
        }
    }

    pub fn load(&mut self, doc: Document) {
        self.editor = Editor::new(doc);
        self.engine.clear_cache();
        self.preedit = None;
        self.popup = None;
        self.panel = None;
        self.story_return = None;
        self.press_origin = None;
        self.fresh_story = None;
        self.cell_sel = None;
        self.key_resize = None;
        self.border_drag = None;
        self.find = None;
        self.sheet = None;
        self.shape_tool = None;
        self.rubber = None;
        self.menu = MenuBar::default();
        self.scroll_x = 0.0;
        self.scroll_y = 0.0;
        self.upstream = false;
        self.goal_x = None;
        self.dirty = true;
        self.caret_on = true;
    }

    pub fn set_viewport(&mut self, width: u32, height: u32, scale: f32) {
        self.width = width.max(1);
        self.height = height.max(1);
        self.scale = scale;
        self.ensure_layout();
        self.clamp_scroll();
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }

    fn hu(&self) -> f32 {
        self.zoom * self.scale * 96.0 / 7200.0
    }

    fn status_h(&self) -> f32 {
        (STATUS_H * self.scale).round()
    }

    fn doc_top(&self) -> f32 {
        self.chrome_h() + self.find_h() + self.eq_h()
    }

    fn view_h(&self) -> f32 {
        (self.height as f32 - self.status_h() - self.doc_top()).max(1.0)
    }

    fn side_margin(&self) -> f32 {
        16.0 * self.scale
    }

    fn max_scroll_x(&self) -> f32 {
        let avail = self.width as f32 - 2.0 * self.side_margin();
        ((self.max_page_w * self.hu() - avail) / self.hu()).max(0.0)
    }

    fn page_left(&self, page_w: f32) -> f32 {
        let s = self.hu();
        let wide = self.max_page_w * s;
        if self.max_scroll_x() <= 0.0 {
            ((self.width as f32 - page_w * s) / 2.0).round()
        } else {
            (self.side_margin() - self.scroll_x * s + (wide - page_w * s) / 2.0).round()
        }
    }

    fn page_top(&self, i: usize) -> f32 {
        self.doc_top() + ((self.page_tops[i] - self.scroll_y) * self.hu()).round()
    }

    pub fn in_document_area(&self, y: f32) -> bool {
        y >= self.doc_top() && y < self.doc_top() + self.view_h()
    }

    pub fn in_toolbar(&self, y: f32) -> bool {
        y >= self.menu_h() && y < self.chrome_h()
    }

    fn ensure_layout(&mut self) {
        if !self.dirty {
            return;
        }
        let overlay = self.preedit.as_ref().map(|p| {
            let c = self.editor.caret();
            Overlay {
                story: c.story,
                section: c.section,
                para: c.para,
                offset: c.offset,
                text: p.text.clone(),
                shape: Some(self.editor.typing_shape()),
            }
        });
        self.layout = self.engine.layout(&self.editor.doc, overlay.as_ref());
        if let Some(f) = self.find.as_mut() {
            f.stale = true;
        }
        if let Some(id) = self.editor.caret().story {
            if self.layout.story_blocks(id).next().is_none() {
                let back = self.body_return();
                self.story_return = None;
                self.editor.set_selection(Selection::caret(back));
                self.preedit = None;
            }
        }
        self.page_tops.clear();
        let mut y = PAGE_GAP;
        self.max_page_w = 0.0;
        for p in &self.layout.pages {
            self.page_tops.push(y);
            y += p.height + PAGE_GAP;
            self.max_page_w = self.max_page_w.max(p.width);
        }
        self.content_height = y;
        self.dirty = false;
    }

    fn clamp_scroll(&mut self) {
        let max = (self.content_height - self.view_h() / self.hu()).max(0.0);
        self.scroll_y = self.scroll_y.clamp(0.0, max);
        self.scroll_x = self.scroll_x.clamp(0.0, self.max_scroll_x());
    }

    pub fn scroll_by_px(&mut self, dy: f32) {
        self.ensure_layout();
        self.scroll_y += dy / self.hu();
        self.clamp_scroll();
    }

    pub fn scroll_x_by_px(&mut self, dx: f32) {
        self.ensure_layout();
        self.scroll_x += dx / self.hu();
        self.clamp_scroll();
    }

    pub fn set_zoom(&mut self, zoom: f32, anchor_y: Option<f32>) {
        self.ensure_layout();
        let zoom = zoom.clamp(0.25, 4.0);
        let ay = anchor_y.map_or(self.view_h() / 2.0, |y| (y - self.doc_top()).clamp(0.0, self.view_h()));
        let doc_y = self.scroll_y + ay / self.hu();
        self.zoom = zoom;
        self.scroll_y = doc_y - ay / self.hu();
        self.clamp_scroll();
    }

    fn story_block(&self, id: StoryId) -> Option<(usize, &Block)> {
        let here = self.layout.pages.get(self.story_page).and_then(|p| p.blocks().find(|b| b.story == id));
        match here {
            Some(b) => Some((self.story_page, b)),
            None => self.layout.story_blocks(id).next(),
        }
    }

    fn geom(&self, p: Pos) -> Geom {
        if let Some(id) = p.story {
            let blocks: Vec<(usize, &Block)> = self
                .layout
                .pages
                .iter()
                .enumerate()
                .flat_map(|(pi, pg)| pg.blocks().filter(move |b| b.story == id).map(move |b| (pi, b)))
                .collect();
            if blocks.len() > 1 && blocks.iter().all(|(_, b)| b.visible.is_some()) {
                let (_, b0) = blocks[0];
                let sl = &b0.layout;
                let i = p.para.min(sl.paras.len() - 1);
                let layout = sl.paras[i].clone();
                let lines = (0..layout.lines.len())
                    .map(|li| {
                        let ly = sl.line_y(i, li);
                        let shown = blocks.iter().find(|(_, b)| b.visible.is_some_and(|(a, z)| ly + 0.01 >= a && ly < z));
                        let (page, b) = shown.copied().unwrap_or(blocks[0]);
                        (page, b.y + ly)
                    })
                    .collect();
                let xs = vec![b0.x; layout.lines.len()];
                return Geom { layout, xs, lines };
            }
        }
        if let Some((page, b)) = p.story.and_then(|id| self.story_block(id)) {
            let sl = &b.layout;
            let i = p.para.min(sl.paras.len() - 1);
            let layout = sl.paras[i].clone();
            let lines = (0..layout.lines.len()).map(|li| (page, b.y + sl.line_y(i, li))).collect();
            let xs = vec![b.x; layout.lines.len()];
            return Geom { layout, xs, lines };
        }
        let (s, i) = if p.story.is_some() { (0, 0) } else { (p.section, p.para) };
        let place = self.layout.place(s, i);
        let xs = (0..place.layout.lines.len()).map(|li| place.line_x(li)).collect();
        Geom { layout: place.layout.clone(), xs, lines: place.lines.clone() }
    }

    fn caret_doc_rect(&mut self) -> (usize, f32, f32, f32) {
        self.ensure_layout();
        let c = self.editor.caret();
        let offset = c.offset + self.preedit.as_ref().map_or(0, Preedit::caret);
        let g = self.geom(c);
        let li = g.layout.line_of(offset, self.upstream || self.preedit.is_some());
        let (page, y) = g.lines[li];
        let line = &g.layout.lines[li];
        let text_h = self.editor.doc.char_shape(self.editor.typing_shape()).height as f32;
        let (y, h) = if line.height > text_h * 2.0 {
            (y + line.height - text_h * 1.15, text_h)
        } else {
            (y, line.height)
        };
        (page, g.xs[li] + g.layout.x_of(li, offset), y, h)
    }

    pub fn caret_screen_rect(&mut self) -> (f32, f32, f32) {
        if let Some(r) = self.eq_caret_rect().or_else(|| self.find_caret_rect()) {
            return r;
        }
        let (page, x, y, h) = self.caret_doc_rect();
        let s = self.hu();
        (self.page_left(self.layout.pages[page].width) + x * s, self.page_top(page) + y * s, h * s)
    }

    fn scroll_to_caret(&mut self) {
        let (page, x, y, h) = self.caret_doc_rect();
        let s = self.hu();
        let top = self.page_tops[page] + y;
        let margin = 24.0 * self.scale / s;
        let vh = self.view_h() / s;
        if top - margin < self.scroll_y {
            self.scroll_y = top - margin;
        } else if top + h + margin > self.scroll_y + vh {
            self.scroll_y = top + h + margin - vh;
        }
        if self.max_scroll_x() > 0.0 {
            let sx = self.page_left(self.layout.pages[page].width) + x * s;
            let edge = 48.0 * self.scale;
            if sx < edge {
                self.scroll_x -= (edge - sx) / s;
            } else if sx > self.width as f32 - edge {
                self.scroll_x += (sx - (self.width as f32 - edge)) / s;
            }
        }
        self.clamp_scroll();
    }

    fn page_point(&mut self, x: f32, y: f32) -> (usize, f32, f32) {
        self.ensure_layout();
        let s = self.hu();
        let doc_y = (y - self.doc_top()) / s + self.scroll_y;
        let pi = self.page_tops.partition_point(|&t| t <= doc_y).saturating_sub(1);
        let page = &self.layout.pages[pi];
        (pi, (x - self.page_left(page.width)) / s, doc_y - self.page_tops[pi])
    }

    fn body_hit(&self, pi: usize, px: f32, py: f32) -> (Pos, bool) {
        let Some(pi) = (0..=pi).rev().find(|&i| !self.layout.pages[i].lines.is_empty()) else {
            return (self.editor.doc_start(), false);
        };
        let page = &self.layout.pages[pi];
        let in_column: Vec<usize> = {
            let hit: Vec<usize> = (0..page.lines.len()).filter(|&i| page.lines[i].x <= px && px < page.lines[i].x + page.lines[i].w).collect();
            if hit.is_empty() {
                let dist = |i: usize| {
                    let l = &page.lines[i];
                    (px - l.x).abs().min((px - (l.x + l.w)).abs())
                };
                let best = (0..page.lines.len()).min_by(|&a, &b| dist(a).total_cmp(&dist(b))).unwrap_or(0);
                let bx = page.lines[best].x;
                (0..page.lines.len()).filter(|&i| page.lines[i].x == bx).collect()
            } else {
                hit
            }
        };
        let k = in_column.partition_point(|&i| page.lines[i].y <= py).saturating_sub(1);
        let pl = page.lines[in_column[k.min(in_column.len() - 1)]];
        let place = self.layout.place(page.section, pl.para);
        let (off, up) = place.layout.offset_at_x(pl.line, px - pl.x);
        (Pos::new(page.section, pl.para, off), up)
    }

    fn story_hit(b: &Block, px: f32, py: f32) -> (Pos, bool) {
        let sl = &b.layout;
        let ry = py - b.y;
        let mut best = (0, 0);
        for (i, lay) in sl.paras.iter().enumerate() {
            for li in 0..lay.lines.len() {
                if sl.line_y(i, li) <= ry {
                    best = (i, li);
                }
            }
        }
        let (off, up) = sl.paras[best.0].offset_at_x(best.1, px - b.x);
        (Pos::in_story(b.story, best.0, off), up)
    }

    pub fn hit_test(&mut self, x: f32, y: f32) -> (Pos, bool) {
        let (pi, px, py) = self.page_point(x, y);
        self.body_hit(pi, px, py)
    }

    fn after_edit(&mut self) {
        self.dirty = true;
        self.prune_multi();
        if let Some(f) = self.find.as_mut() {
            f.stale = true;
        }
        self.upstream = false;
        self.goal_x = None;
        self.caret_on = true;
        self.cell_sel = None;
        self.scroll_to_caret();
    }

    pub fn type_text(&mut self, text: &str) {
        self.redirect_typing();
        self.editor.insert_text(text);
        self.after_edit();
    }

    pub fn line_break(&mut self) {
        self.editor.insert_line_break();
        self.after_edit();
    }

    pub fn split_paragraph(&mut self) {
        self.editor.split_paragraph();
        self.after_edit();
    }

    pub fn page_break(&mut self) {
        self.editor.insert_page_break();
        self.after_edit();
    }

    pub fn column_break(&mut self) {
        self.editor.insert_column_break();
        self.after_edit();
    }

    pub fn backspace(&mut self, word: bool) {
        if self.multi.len() > 1 {
            self.drawing_op(DrawOp::Delete);
            return;
        }
        if !self.clear_selected_cells() {
            self.editor.backspace(word);
        }
        self.after_edit();
    }

    pub fn delete(&mut self, word: bool) {
        if self.multi.len() > 1 {
            self.drawing_op(DrawOp::Delete);
            return;
        }
        if !self.clear_selected_cells() {
            self.editor.delete_forward(word);
        }
        self.after_edit();
    }

    fn clear_selected_cells(&mut self) -> bool {
        self.each_selected_cell(|ed| {
            ed.delete_selection();
        })
    }

    pub fn undo(&mut self) {
        if self.editor.undo() {
            self.after_edit();
        }
    }

    pub fn redo(&mut self) {
        if self.editor.redo() {
            self.after_edit();
        }
    }

    pub fn select_all(&mut self) {
        self.editor.select_all();
        self.caret_on = true;
    }

    pub fn paste_rich(&mut self, clip: &firefly_model::RichClip) {
        if clip.cells().is_some() {
            let target = match self.cell_range() {
                Some((at, r0, c0, ..)) => Some((at, r0, c0)),
                None => self.table_ctx().and_then(|(at, ci)| self.editor.table_at(at).map(|t| (at, t.cells[ci].row, t.cells[ci].col))),
            };
            if let Some((at, r, c)) = target {
                let n = self.editor.paste_cells(clip, at, r, c);
                self.after_edit();
                self.message = Some((format!("칸 {n}개에 붙였습니다"), false));
                return;
            }
        }
        let (a, b) = self.editor.selection().ordered();
        let one_object = (a.story, a.section, a.para) == (b.story, b.section, b.para)
            && b.offset == a.offset + OBJECT_CHAR.len_utf8()
            && self.editor.para_at(a).object_at(a.offset).is_some();
        if one_object {
            self.editor.set_selection(Selection::caret(b));
        }
        self.editor.paste_rich(clip);
        self.after_edit();
    }

    pub fn copy_cells(&self) -> Option<firefly_model::RichClip> {
        let (at, r0, c0, r1, c1) = self.cell_range()?;
        self.editor.copy_cells(at, r0, c0, r1, c1)
    }

    pub fn cut_cells(&mut self) -> bool {
        if !self.clear_selected_cells() {
            return false;
        }
        self.after_edit();
        true
    }

    pub fn forget_drawing_clip(&mut self) {
        self.drawing_clip = None;
    }

    pub fn copy_text(&self) -> Option<String> {
        (!self.editor.selection().is_collapsed()).then(|| self.editor.selected_text())
    }

    pub fn cut_text(&mut self) -> Option<String> {
        let t = self.copy_text()?;
        self.editor.delete_selection();
        self.after_edit();
        Some(t)
    }

    pub fn collapse_selection(&mut self) {
        let f = self.editor.caret();
        self.editor.set_selection(Selection::caret(f));
    }

    pub fn set_preedit(&mut self, text: String, cursor: Option<(usize, usize)>) {
        if let Some(p) = self.popup.as_mut().filter(|p| p.kind == PopupKind::Fonts) {
            p.preedit = text;
            p.scroll = 0;
            return;
        }
        if text.is_empty() {
            if self.preedit.take().is_some() {
                self.dirty = true;
            }
            return;
        }
        self.redirect_typing();
        if !self.editor.selection().is_collapsed() {
            self.editor.delete_selection();
        }
        self.preedit = Some(Preedit { text, cursor });
        self.dirty = true;
        self.caret_on = true;
        self.upstream = false;
        self.scroll_to_caret();
    }

    pub fn take_preedit(&mut self) -> Option<String> {
        let p = self.preedit.take()?;
        self.dirty = true;
        Some(p.text)
    }

    pub fn escape(&mut self) {
        if self.multi.len() > 1 {
            self.multi.clear();
            self.dirty = true;
            return;
        }
        if self.find_owns_selection() {
            self.find_close();
            return;
        }
        if self.cell_sel.take().is_some() {
            self.dirty = true;
            return;
        }
        let sel = self.editor.selection();
        if !sel.is_collapsed() {
            self.collapse_selection();
            return;
        }
        if sel.focus.story.is_none() {
            if self.find_h() > 0.0 {
                self.find_close();
            }
            return;
        }
        if let Some(at) = self.text_box_owner() {
            self.story_return = None;
            self.select_object(at);
            return;
        }
        self.leave_story(self.body_return());
        self.after_edit();
    }

    fn story_context(&self, id: StoryId) -> Option<StoryId> {
        let mut id = id;
        for _ in 0..16 {
            let owner = self
                .editor
                .cell_owner(id)
                .map(|(at, _)| at)
                .or_else(|| self.editor.drawing_owner(id).map(|(at, _)| at))
                .or_else(|| self.editor.caption_owner(id));
            match owner {
                Some(at) => match at.story {
                    Some(s) => id = s,
                    None => return None,
                },
                None => return Some(id),
            }
        }
        Some(id)
    }

    fn table_ctx(&self) -> Option<(Pos, usize)> {
        self.editor.caret().story.and_then(|id| self.editor.cell_owner(id))
    }

    fn body_return(&self) -> Pos {
        let c = self.editor.caret();
        let Some(id) = c.story else { return c };
        self.story_return
            .or_else(|| self.editor.story_anchor(id).map(|p| Pos { offset: p.offset + OBJECT_CHAR.len_utf8(), ..p }))
            .unwrap_or_else(|| self.editor.doc_start())
    }

    fn leave_story(&mut self, to: Pos) {
        let from = self.editor.caret().story;
        self.editor.set_selection(Selection::caret(to));
        self.story_return = None;
        self.dirty = true;
        let fresh = self.fresh_story.take();
        let Some(id) = from else { return };
        if !self.editor.doc.story(id).paras.iter().all(Paragraph::is_empty) {
            return;
        }
        if let Some(at) = self.editor.story_anchor(id) {
            let kind = self.editor.para_at(at).object_at(at.offset).map(|o| o.kind);
            if matches!(kind, Some(ObjectKind::HeaderFooter { .. })) {
                let fresh = fresh.filter(|f| f.id == id);
                if fresh.as_ref().is_some_and(|f| self.editor.rollback_story(f.mark, f.created, id)) {
                    let to = if to.story.is_none() && (to.section, to.para) == (at.section, at.para) && to.offset > at.offset {
                        Pos { offset: to.offset - OBJECT_CHAR.len_utf8(), ..to }
                    } else {
                        to
                    };
                    self.editor.set_selection(Selection::caret(to));
                } else {
                    self.editor.remove_object_at(at);
                    if let Some(f) = fresh {
                        self.editor.set_page(f.section, f.page);
                    }
                }
            }
        }
    }

    fn current_section(&self) -> usize {
        let c = self.editor.caret();
        match c.story {
            None => c.section,
            Some(id) => self.story_return.or_else(|| self.editor.story_anchor(id)).map_or(0, |p| p.section),
        }
    }

    fn style_shapes(&self, name: &str, eng: &str) -> Option<(u16, u16, u16)> {
        let doc = &self.editor.doc;
        let i = doc.style_by_name(name, eng)?;
        let st = &doc.styles[i as usize];
        Some((st.para_shape, st.char_shape, i))
    }

    pub fn insert_footnote(&mut self) {
        if let Some(id) = self.editor.caret().story {
            if self.story_context(id).is_some() {
                self.message = Some(("머리말·각주 안에는 각주를 넣을 수 없습니다".into(), true));
                return;
            }
        }
        let typing = self.editor.typing_shape();
        let (ps, cs, st) = match self.style_shapes("각주", "Footnote") {
            Some(x) => x,
            None => {
                let doc = &mut self.editor.doc;
                let mut c = doc.char_shape(typing).clone();
                c.height = ((c.height * 9 / 10) / 50 * 50).max(500);
                let mut p = doc.para_shapes[0].clone();
                (p.indent, p.margin_left, p.margin_right, p.space_before, p.space_after) = (0, 0, 0, 0, 0);
                p.line_spacing = LineSpacing::Percent(130);
                (doc.intern_para_shape(p), doc.intern_char_shape(c), 0)
            }
        };
        let section = self.current_section();
        let style = self.editor.doc.sections[section].notes.style;
        let mut para = Paragraph::new(cs, ps, st);
        let auto = ObjectKind::AutoNum { kind: NumKind::Footnote, style, num: 1 };
        para.push_object(Arc::new(Object::new(auto)), cs);
        para.push_str(" ", cs);
        let end = para.len();
        let id = self.editor.new_story(vec![para]);
        self.editor.insert_object(Arc::new(Object::new(ObjectKind::Note { endnote: false, story: id })));
        self.story_return = None;
        self.editor.set_selection(Selection::caret(Pos::in_story(id, 0, end)));
        self.dirty = true;
        self.ensure_layout();
        self.story_page = self.layout.story_blocks(id).next().map_or(0, |(p, _)| p);
        self.after_edit();
    }

    pub fn edit_header_footer(&mut self, footer: bool, page: Option<usize>, at: Option<(f32, f32)>, back: Option<Pos>) {
        self.ensure_layout();
        let pi = match page {
            Some(p) => p,
            None => self.caret_doc_rect().0,
        };
        let back = back.unwrap_or_else(|| self.body_return());
        if self.editor.caret().story.is_some() {
            self.leave_story(back);
        } else {
            self.editor.set_selection(Selection::caret(back));
        }
        self.ensure_layout();
        let pi = pi.min(self.layout.pages.len() - 1);
        let pg = &self.layout.pages[pi];
        let existing = if footer { pg.footer.as_ref() } else { pg.header.as_ref() }.map(|b| b.story);
        let section = pg.section;
        let id = match existing {
            Some(id) => id,
            None => {
                let (name, eng) = if footer { ("꼬리말", "Footer") } else { ("머리말", "Header") };
                let (ps, cs, st) = self.style_shapes(name, eng).unwrap_or((0, 0, 0));
                let need = {
                    let h = self.editor.doc.char_shape(cs).height * 16 / 10;
                    (h + mm(1.0) - 1) / mm(1.0) * mm(1.0)
                };
                let before = self.editor.doc.sections[section].page;
                self.editor.seal();
                let mark = self.editor.history_serial();
                self.change_page_of(section, |pg| {
                    let m = &mut pg.margin;
                    let (outer, inner) = if footer { (&mut m.bottom, &mut m.footer) } else { (&mut m.top, &mut m.header) };
                    if *inner < need {
                        let add = need - *inner;
                        *outer -= add.min((*outer - mm(5.0)).max(0));
                        *inner += add;
                    }
                });
                let id = self.editor.new_story(vec![Paragraph::new(cs, ps, st)]);
                let obj = Object::new(ObjectKind::HeaderFooter { footer, pages: PageSide::Both, story: id });
                self.editor.insert_object_at(Pos::new(section, 0, 0), Arc::new(obj));
                let created = self.editor.history_serial();
                self.fresh_story = Some(FreshStory { id, section, page: before, mark, created });
                self.dirty = true;
                self.ensure_layout();
                id
            }
        };
        self.story_return = Some(self.editor.caret());
        self.story_page = pi;
        let hit = at.and_then(|(px, py)| {
            let b = self.layout.pages.get(pi)?.blocks().find(|b| b.story == id)?;
            Some(Self::story_hit(b, px, py).0)
        });
        let pos = hit.unwrap_or_else(|| self.editor.flow_end(Pos::in_story(id, 0, 0)));
        self.editor.set_selection(Selection::caret(pos));
        self.after_edit();
    }

    pub fn edit_header_footer_side(&mut self, footer: bool, side: PageSide) {
        self.ensure_layout();
        let back = self.body_return();
        if self.editor.caret().story.is_some() {
            self.leave_story(back);
        } else {
            self.editor.set_selection(Selection::caret(back));
        }
        let sec = self.current_section();
        let found = self
            .editor
            .find_objects(|k| matches!(k, ObjectKind::HeaderFooter { footer: f, pages, .. } if *f == footer && *pages == side))
            .into_iter()
            .find(|p| p.section == sec)
            .and_then(|p| self.editor.para_at(p).object_at(p.offset).and_then(|o| o.kind.story()));
        let id = match found {
            Some(id) => id,
            None => {
                let (name, eng) = if footer { ("꼬리말", "Footer") } else { ("머리말", "Header") };
                let (ps, cs, st) = self.style_shapes(name, eng).unwrap_or((0, 0, 0));
                self.editor.seal();
                let id = self.editor.new_story(vec![Paragraph::new(cs, ps, st)]);
                let obj = Object::new(ObjectKind::HeaderFooter { footer, pages: side, story: id });
                self.editor.insert_object_at(Pos::new(sec, 0, 0), Arc::new(obj));
                self.dirty = true;
                self.ensure_layout();
                id
            }
        };
        let pi = (0..self.layout.pages.len())
            .find(|&i| {
                let pg = &self.layout.pages[i];
                pg.section == sec && if footer { pg.footer.as_ref() } else { pg.header.as_ref() }.is_some_and(|b| b.story == id)
            })
            .unwrap_or_else(|| self.caret_doc_rect().0);
        self.story_return = Some(self.editor.caret());
        self.story_page = pi;
        let pos = self.editor.flow_end(Pos::in_story(id, 0, 0));
        self.editor.set_selection(Selection::caret(pos));
        self.after_edit();
    }

    pub fn insert_num_code(&mut self, kind: firefly_model::NumKind) {
        let style = firefly_model::NumStyle { format: firefly_model::NumFormat::Digit, ..Default::default() };
        self.editor.insert_object(Arc::new(Object::new(ObjectKind::AutoNum { kind, style, num: 1 })));
        self.after_edit();
    }

    pub fn remove_header_footer(&mut self, footer: bool) {
        let sec = self.current_section();
        let found: Vec<Pos> = self
            .editor
            .find_objects(|k| matches!(k, ObjectKind::HeaderFooter { footer: f, .. } if *f == footer))
            .into_iter()
            .filter(|p| p.section == sec)
            .collect();
        if let Some(id) = self.editor.caret().story {
            if found.iter().any(|p| self.editor.para_at(*p).object_at(p.offset).and_then(|o| o.kind.story()) == Some(id)) {
                self.leave_story(self.body_return());
            }
        }
        for p in found.into_iter().rev() {
            self.editor.remove_object_at(p);
        }
        self.dirty = true;
    }

    fn page_number(&self) -> Option<(Pos, PageNumber)> {
        let sec = self.current_section();
        let at = self
            .editor
            .find_objects(|k| matches!(k, ObjectKind::PageNum(_)))
            .into_iter()
            .find(|p| p.section == sec)?;
        match self.editor.para_at(at).object_at(at.offset)?.kind {
            ObjectKind::PageNum(pn) => Some((at, pn)),
            _ => None,
        }
    }

    fn set_page_number(&mut self, f: impl FnOnce(Option<PageNumber>) -> Option<PageNumber>) {
        let current = self.page_number();
        let new = f(current.map(|c| c.1)).filter(|p| p.pos != PageNumPos::None);
        match (current, new) {
            (Some((at, old)), Some(pn)) if old != pn => {
                self.editor.replace_object(at, Arc::new(Object::new(ObjectKind::PageNum(pn))))
            }
            (Some((at, _)), None) => self.editor.remove_object_at(at),
            (None, Some(pn)) => {
                let at = Pos::new(self.current_section(), 0, 0);
                self.editor.insert_object_at(at, Arc::new(Object::new(ObjectKind::PageNum(pn))));
            }
            _ => {}
        }
        self.dirty = true;
    }

    pub fn add_page_number(&mut self) {
        self.set_page_number(|cur| cur.or(Some(PageNumber { side: Some('-'), ..Default::default() })));
    }

    fn change_page(&mut self, f: impl FnOnce(&mut PageDef)) {
        self.change_page_of(self.current_section(), f);
    }

    fn change_page_of(&mut self, s: usize, f: impl FnOnce(&mut PageDef)) {
        let mut page = self.editor.doc.sections[s].page;
        f(&mut page);
        let (w, h) = page.size();
        let m = page.margin;
        if w - m.left - m.right - m.gutter < mm(20.0) || h - m.top - m.bottom - m.header - m.footer < mm(20.0) {
            self.message = Some(("여백이 너무 커서 본문 자리가 남지 않습니다".into(), true));
            return;
        }
        self.editor.set_page(s, page);
        self.dirty = true;
        self.caret_on = true;
    }

    fn cell_range(&self) -> Option<(Pos, u16, u16, u16, u16)> {
        let cs = self.cell_sel?;
        let t = self.editor.table_at(cs.at)?;
        let (a, b) = (t.cells.get(cs.anchor)?, t.cells.get(cs.focus)?);
        let mut r = (a.row.min(b.row), a.col.min(b.col), (a.row + a.row_span).max(b.row + b.row_span) - 1, (a.col + a.col_span).max(b.col + b.col_span) - 1);
        loop {
            let mut next = r;
            for c in &t.cells {
                if c.row <= next.2 && c.row + c.row_span > next.0 && c.col <= next.3 && c.col + c.col_span > next.1 {
                    next = (next.0.min(c.row), next.1.min(c.col), next.2.max(c.row + c.row_span - 1), next.3.max(c.col + c.col_span - 1));
                }
            }
            if next == r {
                break;
            }
            r = next;
        }
        Some((cs.at, r.0, r.1, r.2, r.3))
    }

    fn cell_selection_stories(&self) -> Vec<StoryId> {
        let Some((at, r0, c0, r1, c1)) = self.cell_range() else { return Vec::new() };
        let Some(t) = self.editor.table_at(at) else { return Vec::new() };
        t.cells.iter().filter(|c| c.row >= r0 && c.row <= r1 && c.col >= c0 && c.col <= c1).map(|c| c.story).collect()
    }

    fn text_width_at(&self, at: Pos) -> i32 {
        if let Some((_, b)) = at.story.and_then(|id| self.story_block(id)) {
            return b.layout.width as i32;
        }
        let sec = &self.editor.doc.sections[at.section];
        let mut cols = sec.page.columns;
        for p in sec.paras.iter().take(at.para + 1) {
            for o in p.objects() {
                if let ObjectKind::Columns(def) = o.kind {
                    cols = def;
                }
            }
        }
        let body_w = sec.page.body().2 as f32;
        if cols.size_ratios().is_none() {
            return cols.width_of(body_w, 0) as i32;
        }
        let k = self.layout.sections.get(at.section).and_then(|s| s.get(at.para)).and_then(|place| {
            let li = place.layout.line_of(at.offset, false);
            let x = *place.xs.get(li)?;
            let (pg, _) = *place.lines.get(li)?;
            let bx = self.layout.pages.get(pg)?.body.x;
            (0..cols.count as usize).min_by(|&a, &b| {
                let d = |k| (bx + cols.column(body_w, k).0 - x).abs();
                d(a).total_cmp(&d(b))
            })
        });
        cols.width_of(body_w, k.unwrap_or(0)) as i32
    }

    pub fn insert_table(&mut self, rows: u16, cols: u16) {
        self.ensure_layout();
        let avail = self.text_width_at(self.editor.caret());
        let width = (avail - 2 * 283).max(cols as i32 * 1200);
        let doc = &mut self.editor.doc;
        let bf = doc.intern_border_fill(firefly_model::BorderFill::grid());
        let (ps, cs) = doc.styles.first().map_or((0, 0), |s| (s.para_shape, s.char_shape));
        let ed = &mut self.editor;
        let table = Table::new(rows.max(1), cols.max(1), width, bf, || ed.new_story(vec![Paragraph::new(cs, ps, 0)]));
        let first = table.cells[0].story;
        self.editor.insert_block_object(Arc::new(Object::new_table(table)));
        self.story_return = None;
        self.editor.set_selection(Selection::caret(Pos::in_story(first, 0, 0)));
        self.after_edit();
    }

    pub fn table_op(&mut self, op: TableOp) {
        let Some((at, ci)) = self.table_ctx() else {
            self.message = Some(("표 칸 안에 커서를 두고 쓰는 명령입니다".into(), true));
            return;
        };
        let (thin, bold) = (Border::solid(34), Border::solid(113));
        match op {
            TableOp::LinesAll => return self.restyle_cells(|sides, bf| set_lines(sides, bf, Some(thin), Some(thin))),
            TableOp::LinesOuterBold => return self.restyle_cells(|sides, bf| set_lines(sides, bf, None, Some(bold))),
            TableOp::LinesNone => {
                return self.restyle_cells(|sides, bf| set_lines(sides, bf, Some(Border::NONE), Some(Border::NONE)));
            }
            TableOp::FillNone => return self.fill_cells(None),
            TableOp::Fill => {
                self.open_popup(PopupKind::CellColors);
                return;
            }
            _ => {}
        }
        let Some(t) = self.editor.table_at(at).cloned() else { return };
        let cell = t.cells[ci].clone();
        let tpl = {
            let p = &self.editor.doc.story(cell.story).paras[0];
            (p.shape_at(0), p.para_shape, p.style)
        };
        let here = Pos::in_story(cell.story, 0, 0);
        let caret = self.editor.caret();
        let ed = &mut self.editor;
        let mut new_story = || ed.new_story(vec![Paragraph::new(tpl.0, tpl.1, tpl.2)]);
        let mut moved = Vec::new();
        let result: Option<(Option<Table>, Pos)> = match op {
            TableOp::RowAbove => Some((Some(t.insert_row(cell.row, cell.row, &mut new_story)), caret)),
            TableOp::RowBelow => {
                let at_row = cell.row + cell.row_span;
                Some((Some(t.insert_row(at_row, at_row - 1, &mut new_story)), caret))
            }
            TableOp::ColLeft => Some((Some(t.insert_col(cell.col, cell.col, &mut new_story)), caret)),
            TableOp::ColRight => {
                let at_col = cell.col + cell.col_span;
                Some((Some(t.insert_col(at_col, at_col - 1, &mut new_story)), caret))
            }
            TableOp::DeleteRow | TableOp::DeleteCol => {
                let nt = if op == TableOp::DeleteRow {
                    t.delete_rows(cell.row, cell.row + cell.row_span - 1)
                } else {
                    t.delete_cols(cell.col, cell.col + cell.col_span - 1)
                };
                match nt {
                    Some(nt) => {
                        let row = (cell.row as usize).min(nt.rows as usize - 1);
                        let col = (cell.col as usize).min(nt.cols as usize - 1);
                        let k = nt.cell_at(row, col).unwrap_or(0);
                        let to = Pos::in_story(nt.cells[k].story, 0, 0);
                        Some((Some(nt), to))
                    }
                    None => Some((None, at)),
                }
            }
            TableOp::Merge => match self.cell_range() {
                Some((_, r0, c0, r1, c1)) if (r0, c0) == (r1, c1) => {
                    self.message = Some(("합칠 칸을 둘 이상 고르세요 (끌거나 F5 두 번 + 화살표)".into(), true));
                    None
                }
                Some((_, r0, c0, r1, c1)) => match t.merge(r0, c0, r1, c1) {
                    Some((nt, gone)) => {
                        let keep = nt.cells[nt.cell_at(r0 as usize, c0 as usize).unwrap_or(0)].story;
                        let doc = &self.editor.doc;
                        let blank = |id: StoryId| doc.story(id).paras.iter().all(Paragraph::is_empty);
                        let mut paras: Vec<Paragraph> =
                            if blank(keep) { Vec::new() } else { doc.story(keep).paras.clone() };
                        for id in gone.iter().copied().filter(|&id| !blank(id)) {
                            paras.extend(doc.story(id).paras.iter().cloned());
                        }
                        if !paras.is_empty() {
                            moved.push((keep, paras));
                        }
                        Some((Some(nt), Pos::in_story(keep, 0, 0)))
                    }
                    None => {
                        self.message = Some(("합친 칸을 반만 걸치게 고르면 합칠 수 없습니다".into(), true));
                        None
                    }
                },
                None => {
                    self.message = Some(("합칠 칸들을 끌거나 F5 두 번 + 화살표로 고르세요".into(), true));
                    None
                }
            },
            TableOp::Split => {
                if cell.row_span == 1 && cell.col_span == 1 {
                    self.message = Some(("합친 칸이 아닙니다".into(), true));
                    None
                } else {
                    Some((Some(t.unmerge(ci, &mut new_story)), here))
                }
            }
            TableOp::DeleteTable => Some((None, at)),
            TableOp::LinesAll | TableOp::LinesOuterBold | TableOp::LinesNone | TableOp::Fill | TableOp::FillNone => None,
        };
        let Some((nt, to)) = result else { return };
        match nt {
            Some(nt) => {
                let Some(obj) = self.editor.para_at(at).object_at(at.offset).map(|o| o.with_table(nt)) else { return };
                self.editor.replace_object_with_stories(at, Arc::new(obj), moved, Selection::caret(to));
            }
            None => {
                self.editor.remove_object_at(at);
                self.editor.set_selection(Selection::caret(at));
            }
        }
        self.story_return = None;
        self.after_edit();
    }

    fn restyle_cells(&mut self, f: impl Fn(&[Option<bool>; 4], &mut BorderFill)) {
        let Some((at, ci)) = self.table_ctx() else { return };
        let Some(old) = self.editor.table_at(at) else { return };
        let mut t = old.clone();
        let (r0, c0, r1, c1) = match self.cell_range() {
            Some((a, r0, c0, r1, c1)) if a == at => (r0, c0, r1, c1),
            _ => {
                let c = &t.cells[ci];
                (c.row, c.col, c.row + c.row_span - 1, c.col + c.col_span - 1)
            }
        };
        let doc = &mut self.editor.doc;
        for (i, sides) in t.range_edges(r0, c0, r1, c1) {
            let mut bf = doc.border_fill(t.cells[i].border_fill).copied().unwrap_or(BorderFill::EMPTY);
            f(&sides, &mut bf);
            t.cells[i].border_fill = doc.intern_border_fill(bf);
        }
        if self.editor.table_at(at) == Some(&t) {
            return;
        }
        let Some(obj) = self.editor.para_at(at).object_at(at.offset).map(|o| o.with_table(t)) else { return };
        let (sel, cells) = (self.editor.selection(), self.cell_sel);
        self.editor.replace_object_with_stories(at, Arc::new(obj), Vec::new(), sel);
        self.after_edit();
        self.cell_sel = cells;
    }

    pub fn fill_cells(&mut self, fill: Option<Color>) {
        self.restyle_cells(|sides, bf| set_fill(sides, bf, fill));
    }

    pub fn insert_picture(&mut self, data: Vec<u8>) {
        self.insert_picture_sized(data, None);
    }

    pub fn selected_picture_source(&self) -> Option<(Arc<[u8]>, Picture)> {
        let (_, pic) = self.selected_picture()?;
        let data = self.editor.doc.bin(&pic.bin)?.data.clone();
        Some((data, pic))
    }

    pub fn delete_selected_picture(&mut self) {
        if self.selected_picture().is_some() {
            self.picture_op(PicOp::Delete);
        }
    }

    pub fn insert_picture_sized(&mut self, data: Vec<u8>, size: Option<(i32, i32)>) {
        let Some((media, pw, ph, dpi)) = firefly_model::image_info(&data) else {
            self.message = Some(("넣을 수 있는 그림 형식이 아닙니다 (PNG·JPEG·BMP·GIF)".into(), true));
            return;
        };
        if crate::image::decode(&data).is_none() {
            self.message = Some(("그림 파일이 손상되었거나 지원하지 않는 방식입니다".into(), true));
            return;
        }
        let (ext, media) = match media {
            "image/png" => ("png", media),
            "image/jpeg" => ("jpg", "image/jpg"),
            "image/bmp" => ("bmp", media),
            _ => ("gif", media),
        };
        let hu = |px: u32| ((px as f32 * 7200.0 / dpi).round() as i32).max(1);
        let dim = (hu(pw), hu(ph));
        self.ensure_layout();
        let avail = self.text_width_at(self.editor.caret());
        let (mut w, mut h) = size.filter(|&(w, h)| w > 0 && h > 0).unwrap_or(dim);
        if w > avail {
            h = ((h as i64 * avail as i64) / w as i64).max(1) as i32;
            w = avail;
        }
        let bin = self.editor.doc.add_bin(Arc::from(data), ext, media);
        self.editor.insert_object(Arc::new(Object::new_picture(Picture::new(bin, w, h, dim))));
        self.after_edit();
    }

    pub fn select_picture_before_caret(&mut self) {
        let c = self.editor.caret();
        let n = OBJECT_CHAR.len_utf8();
        let Some(off) = c.offset.checked_sub(n) else { return };
        let at = Pos { offset: off, ..c };
        if self.editor.para_at(at).object_at(off).is_some_and(|o| o.picture.is_some()) {
            self.editor.set_selection(Selection { anchor: at, focus: c });
            self.dirty = true;
        }
    }

    fn selected_picture(&self) -> Option<(Pos, Picture)> {
        let (a, b) = self.editor.selection().ordered();
        let n = OBJECT_CHAR.len_utf8();
        if (a.story, a.section, a.para) != (b.story, b.section, b.para) || b.offset != a.offset + n {
            return None;
        }
        let pic = self.editor.para_at(a).object_at(a.offset)?.picture.as_deref()?.clone();
        Some((a, pic))
    }

    #[cfg(test)]
    fn picture_rect(&self, at: Pos) -> Option<(usize, Rect)> {
        self.frame_rect(at)
    }

    pub fn picture_handle_at(&mut self, x: f32, y: f32) -> Option<PicHit> {
        if !self.in_document_area(y) {
            return None;
        }
        let (at, _) = self.selected_frame()?;
        let (page, rect) = self.frame_rect(at)?;
        let (pi, px, py) = self.page_point(x, y);
        if pi != page {
            return None;
        }
        let tol = 5.0 * self.scale / self.hu();
        if let Some((_, pts)) = self.vertex_handles() {
            if let Some(i) = pts.iter().position(|&(hx, hy)| (px - hx).abs() <= tol && (py - hy).abs() <= tol) {
                return Some(PicHit { at, handle: VERTEX_HANDLE + i, page, rect });
            }
        }
        let handle = picture_handles(rect).iter().position(|&(hx, hy)| (px - hx).abs() <= tol && (py - hy).abs() <= tol)?;
        Some(PicHit { at, handle, page, rect })
    }

    pub fn picture_move_at(&mut self, x: f32, y: f32) -> Option<PicHit> {
        if !self.in_document_area(y) {
            return None;
        }
        let (at, frame) = self.selected_frame()?;
        if frame.place().inline {
            return None;
        }
        let (page, rect) = self.frame_rect(at)?;
        let (pi, px, py) = self.page_point(x, y);
        (pi == page && rect.contains(px, py)).then_some(PicHit { at, handle: MOVE_HANDLE, page, rect })
    }

    pub fn picture_at(&mut self, x: f32, y: f32) -> Option<Pos> {
        if !self.in_document_area(y) {
            return None;
        }
        let (pi, px, py) = self.page_point(x, y);
        let page = self.layout.pages.get(pi)?;
        let pic = page.pictures.iter().rev().find(|pp| pp.rect.contains(px, py)).map(|pp| pp.pic.obj);
        let drawing = self.drawing_hit(page, px, py);
        let obj = match (drawing, pic) {
            (Some(pd), _) if pd.draw.front || pic.is_none() => {
                if Self::in_text_area(page, pd, px, py) {
                    return None;
                }
                pd.draw.obj
            }
            (_, Some(p)) => p,
            _ => return None,
        };
        let at = self.editor.object_pos(obj)?;
        let ctx = |id: Option<StoryId>| id.and_then(|s| self.story_context(s));
        (ctx(at.story) == ctx(self.editor.caret().story)).then_some(at)
    }

    pub fn select_picture_at(&mut self, x: f32, y: f32) -> bool {
        let Some(at) = self.picture_at(x, y) else { return false };
        self.multi.clear();
        self.select_object(at);
        true
    }

    pub fn picture_op(&mut self, op: PicOp) {
        let Some((at, mut pic)) = self.selected_picture() else {
            self.message = Some(("그림을 먼저 누르세요".into(), true));
            return;
        };
        match op {
            PicOp::Delete => {
                self.editor.remove_object_at(at);
                self.editor.set_selection(Selection::caret(at));
                self.after_edit();
                return;
            }
            PicOp::AsChar => {
                let pl = &mut pic.place;
                pl.inline = !pl.inline;
                if !pl.inline {
                    pl.wrap = firefly_model::Wrap::TopAndBottom;
                    (pl.vert_rel, pl.horz_rel) = (firefly_model::RelTo::Para, firefly_model::RelTo::Column);
                    (pl.vert_offset, pl.horz_offset) = (0, 0);
                }
            }
            PicOp::Wrap => {
                let m = pic.out_margin;
                if m.left == 0 && m.right == 0 && m.top == 0 && m.bottom == 0 {
                    pic.out_margin = firefly_model::Margins { left: 283, right: 283, top: 283, bottom: 283 };
                }
                let pl = &mut pic.place;
                if pl.inline {
                    pl.inline = false;
                    pl.wrap = firefly_model::Wrap::Square;
                    (pl.vert_rel, pl.horz_rel) = (firefly_model::RelTo::Para, firefly_model::RelTo::Column);
                    (pl.vert_offset, pl.horz_offset) = (0, 0);
                } else {
                    pl.wrap = if pl.wrap == firefly_model::Wrap::Square {
                        firefly_model::Wrap::TopAndBottom
                    } else {
                        firefly_model::Wrap::Square
                    };
                }
            }
            PicOp::Flow => {
                pic.place.flow = pic.place.flow.next();
                let note = if pic.place.wrap == firefly_model::Wrap::Square && !pic.place.inline { "" } else { " (어울림일 때 쓰임)" };
                self.message = Some((format!("글 자리: {}{note}", pic.place.flow.label()), false));
            }
            PicOp::Original => {
                let [l, t, r, b] = pic.clip;
                let cropped = r > l && b > t && l >= 0 && t >= 0 && r <= pic.dim.0 && b <= pic.dim.1;
                (pic.width, pic.height) = if cropped { (r - l, b - t) } else { pic.dim };
            }
            PicOp::Uncrop => pic.uncrop(),
            PicOp::RotateRight | PicOp::RotateLeft => {
                let d = if op == PicOp::RotateRight { 90 } else { 270 };
                pic.look.rotation = (pic.look.rotation + d).rem_euclid(360);
                std::mem::swap(&mut pic.width, &mut pic.height);
            }
            PicOp::FlipH => pic.look.flip_h = !pic.look.flip_h,
            PicOp::FlipV => pic.look.flip_v = !pic.look.flip_v,
            PicOp::Effect(e) => {
                pic.look.effect = if pic.look.effect == e { firefly_model::PicEffect::Real } else { e };
            }
            PicOp::Brighter => pic.look.bright = (pic.look.bright as i32 + 10).min(100) as i8,
            PicOp::Darker => pic.look.bright = (pic.look.bright as i32 - 10).max(-100) as i8,
            PicOp::ResetLook => {
                if pic.look.rotation.rem_euclid(180) == 90 {
                    std::mem::swap(&mut pic.width, &mut pic.height);
                }
                pic.look = firefly_model::PicLook::default();
            }
            PicOp::Crop(d) => {
                pic.crop_by(d.map(|v| v as f32));
            }
            PicOp::FitWidth => {
                self.ensure_layout();
                let avail = self.text_width_at(at);
                pic.height =((pic.height as i64 * avail as i64) / pic.width.max(1) as i64).max(1) as i32;
                pic.width = avail;
            }
        }
        if pic.width <= 0 || pic.height <= 0 {
            return;
        }
        let Some(obj) = self.editor.para_at(at).object_at(at.offset).map(|o| o.with_picture(pic)) else { return };
        self.editor.replace_object(at, Arc::new(obj));
        let n = OBJECT_CHAR.len_utf8();
        self.editor.set_selection(Selection { anchor: at, focus: Pos { offset: at.offset + n, ..at } });
        self.after_edit();
    }

    #[cfg(test)]
    pub fn begin_picture_drag(&mut self, hit: PicHit, x: f32, y: f32) {
        self.begin_picture_drag_mode(hit, x, y, false);
    }

    pub fn begin_picture_drag_mode(&mut self, hit: PicHit, x: f32, y: f32, crop: bool) {
        let Some((_, frame)) = self.selected_frame() else { return };
        let crop = crop && matches!(frame, Frame::Pic(_));
        let orig = self.editor.para_at(hit.at).clone();
        let (_, px, py) = self.page_point(x, y);
        self.pic_drag = Some(PicDrag { hit, orig, frame, last: None, start: (px, py), crop });
    }

    pub fn picture_dragging(&self) -> bool {
        self.pic_drag.is_some()
    }

    pub fn picture_drag_to(&mut self, x: f32, y: f32) {
        let s = self.hu();
        let Some(d) = self.pic_drag.as_ref() else { return };
        let pg = d.hit.page.min(self.layout.pages.len() - 1);
        let px = (x - self.page_left(self.layout.pages[pg].width)) / s;
        let py = (y - self.doc_top()) / s + self.scroll_y - self.page_tops[pg];
        let (r, h) = (d.hit.rect, d.hit.handle);
        let mut frame = d.frame.clone();
        if h >= VERTEX_HANDLE {
            let page = &self.layout.pages[pg];
            let p = (px.clamp(0.0, page.width) - r.x, py.clamp(0.0, page.height) - r.y);
            if let Frame::Draw(dr) = &mut frame {
                if let Some(s) = dr.shapes.first_mut() {
                    s.geom.set_vertex(h - VERTEX_HANDLE, p);
                }
                let (dx, dy) = dr.fit_to_shapes();
                let pl = &mut dr.place;
                if !pl.inline {
                    pl.horz_offset += (if pl.horz_align == firefly_model::Side::End { -dx } else { dx }).round() as i32;
                    pl.vert_offset += (if pl.vert_align == firefly_model::Side::End { -dy } else { dy }).round() as i32;
                }
            }
        } else if h == MOVE_HANDLE {
            let page = &self.layout.pages[pg];
            let still = (px - d.start.0).abs().max((py - d.start.1).abs()) * s < 3.0 * self.scale;
            let dx = if still { 0.0 } else { (px - d.start.0).clamp(-r.x, (page.width - r.x - r.w).max(-r.x)) };
            let dy = if still { 0.0 } else { (py - d.start.1).clamp(-r.y, (page.height - r.y - r.h).max(-r.y)) };
            let pl = frame.place_mut();
            pl.horz_offset += (if pl.horz_align == firefly_model::Side::End { -dx } else { dx }).round() as i32;
            pl.vert_offset += (if pl.vert_align == firefly_model::Side::End { -dy } else { dy }).round() as i32;
        } else if d.crop {
            let (left, right) = (matches!(h, 0 | 6 | 7), matches!(h, 2..=4));
            let (top, bottom) = (matches!(h, 0..=2), matches!(h, 4..=6));
            if let Frame::Pic(pic) = &mut frame {
                pic.crop_by([
                    if left { px - r.x } else { 0.0 },
                    if top { py - r.y } else { 0.0 },
                    if right { r.x + r.w - px } else { 0.0 },
                    if bottom { r.y + r.h - py } else { 0.0 },
                ]);
            }
        } else {
            let (left, right) = (matches!(h, 0 | 6 | 7), matches!(h, 2..=4));
            let (top, bottom) = (matches!(h, 0..=2), matches!(h, 4..=6));
            let mut w = if right { px - r.x } else if left { r.x + r.w - px } else { r.w };
            let mut hh = if bottom { py - r.y } else if top { r.y + r.h - py } else { r.h };
            let min = 300.0;
            if frame.keeps_ratio() && (left || right) && (top || bottom) {
                let k = (w / r.w).max(hh / r.h).max(min / r.w.min(r.h).max(1.0));
                (w, hh) = (r.w * k, r.h * k);
            }
            let (w, hh) = (w.max(min).round(), hh.max(min).round());
            let pl = frame.place_mut();
            if !pl.inline {
                let fix = |off: &mut i32, align: firefly_model::Side, moved: f32, old: f32, new: f32| {
                    let v = match align {
                        firefly_model::Side::Start => moved,
                        firefly_model::Side::Center => moved + (new - old) / 2.0,
                        firefly_model::Side::End => old - new - moved,
                    };
                    *off += v.round() as i32;
                };
                fix(&mut pl.horz_offset, pl.horz_align, if left { r.w - w } else { 0.0 }, r.w, w);
                fix(&mut pl.vert_offset, pl.vert_align, if top { r.h - hh } else { 0.0 }, r.h, hh);
            }
            frame.set_size(w as i32, hh as i32);
        }
        let mut p = d.orig.clone();
        let k = p.object_index(d.hit.at.offset);
        let Some(obj) = p.objects().get(k).map(|o| frame.object(o)) else { return };
        p.replace_object(k, Arc::new(obj));
        let at = d.hit.at;
        self.editor.swap_para_unrecorded(at, p);
        if let Some(d) = self.pic_drag.as_mut() {
            d.last = Some(frame);
        }
        self.dirty = true;
    }

    pub fn end_picture_drag(&mut self) {
        let Some(d) = self.pic_drag.take() else { return };
        let at = d.hit.at;
        self.editor.swap_para_unrecorded(at, d.orig);
        let changed = d.last.filter(|f| *f != d.frame);
        if let Some(f) = &changed {
            if let Some(obj) = self.editor.para_at(at).object_at(at.offset).map(|o| f.object(o)) {
                self.editor.replace_object(at, Arc::new(obj));
            }
        }
        self.select_object(at);
        if changed.is_none() && d.hit.handle == MOVE_HANDLE && matches!(d.frame, Frame::Draw(_)) {
            self.click_into_text_box(d.hit.page, d.start);
        }
    }

    fn cell_fill(&self) -> Option<Color> {
        let (at, ci) = self.table_ctx()?;
        let t = self.editor.table_at(at)?;
        self.editor.doc.border_fill(t.cells[ci].border_fill)?.fill
    }

    pub fn tab(&mut self, back: bool) {
        let Some((at, ci)) = self.table_ctx() else {
            let sel = self.editor.selection();
            if sel.is_collapsed() && self.editor.caret().offset == 0 && self.list_kind() != firefly_model::HeadingKind::None {
                self.change_level(!back);
                return;
            }
            self.type_text("\t");
            return;
        };
        let Some(t) = self.editor.table_at(at) else { return };
        let next = if back { ci.checked_sub(1) } else { Some(ci + 1).filter(|&k| k < t.cells.len()) };
        if let Some(k) = next {
            let id = t.cells[k].story;
            self.goal_x = None;
            self.set_focus(Pos::in_story(id, 0, 0), false, false);
            return;
        }
        if back {
            return;
        }
        let new_row = t.rows as usize;
        self.table_op(TableOp::RowBelow);
        let first = self.editor.table_at(at).and_then(|t| t.cell_at(new_row, 0).map(|k| t.cells[k].story));
        if let Some(id) = first {
            self.set_focus(Pos::in_story(id, 0, 0), false, false);
        }
    }

    fn cross_table(&self, f: Pos, dir: i32) -> Option<Pos> {
        let para = self.editor.para_at(f);
        let n = OBJECT_CHAR.len_utf8();
        if dir > 0 {
            if let Some(t) = para.object_at(f.offset).and_then(|o| o.table.as_deref()) {
                return Some(Pos::in_story(t.cells.first()?.story, 0, 0));
            }
        } else if f.offset >= n && para.text()[..f.offset].ends_with(OBJECT_CHAR) {
            if let Some(t) = para.object_at(f.offset - n).and_then(|o| o.table.as_deref()) {
                return Some(self.editor.flow_end(Pos::in_story(t.cells.last()?.story, 0, 0)));
            }
        }
        let id = f.story?;
        let edge = if dir > 0 { self.editor.flow_end(f) } else { self.editor.flow_start(f) };
        if f != edge {
            return None;
        }
        let (at, ci) = self.editor.cell_owner(id)?;
        let t = self.editor.table_at(at)?;
        Some(if dir > 0 {
            match t.cells.get(ci + 1) {
                Some(c) => Pos::in_story(c.story, 0, 0),
                None => Pos { offset: at.offset + n, ..at },
            }
        } else if ci > 0 {
            self.editor.flow_end(Pos::in_story(t.cells[ci - 1].story, 0, 0))
        } else {
            at
        })
    }

    pub fn border_at(&mut self, x: f32, y: f32) -> Option<BorderHit> {
        if !self.in_document_area(y) {
            return None;
        }
        let (pi, px, py) = self.page_point(x, y);
        let tol = 3.0 * self.scale / self.hu();
        let here = self.editor.caret().story.and_then(|c| self.story_context(c));
        let page = self.layout.pages.get(pi)?;
        for cb in page.cell_boxes.iter().rev() {
            let r = cb.rect;
            let in_y = py >= r.y - tol && py <= r.y + r.h + tol;
            let in_x = px >= r.x - tol && px <= r.x + r.w + tol;
            let edge = if in_y && (px - (r.x + r.w)).abs() <= tol {
                (true, true)
            } else if in_y && (px - r.x).abs() <= tol {
                (true, false)
            } else if in_x && (py - (r.y + r.h)).abs() <= tol {
                (false, true)
            } else {
                continue;
            };
            let Some((at, ci)) = self.editor.cell_owner(cb.story) else { continue };
            if self.story_context(cb.story) != here {
                continue;
            }
            let t = self.editor.table_at(at)?;
            let c = &t.cells[ci];
            let hit = match edge {
                (true, right) => {
                    let index = if right { (c.col + c.col_span) as usize } else { c.col as usize };
                    if index == 0 {
                        continue;
                    }
                    BorderHit { at, vertical: true, index, origin: r.x - t.col_bounds()[c.col as usize] as f32 }
                }
                _ if c.row_span == 1 => BorderHit { at, vertical: false, index: c.row as usize, origin: r.y },
                _ => continue,
            };
            return Some(hit);
        }
        None
    }

    pub fn begin_border_drag(&mut self, hit: BorderHit, x: f32, y: f32) {
        let (page, ..) = self.page_point(x, y);
        let Some(table) = self.editor.table_at(hit.at).cloned() else { return };
        let orig = self.editor.para_at(hit.at).clone();
        self.cell_sel = None;
        self.border_drag = Some(BorderDrag { hit, page, orig, table, last: None });
    }

    pub fn border_dragging(&self) -> bool {
        self.border_drag.is_some()
    }

    pub fn border_drag_to(&mut self, x: f32, y: f32) {
        let s = self.hu();
        let Some(d) = self.border_drag.as_ref() else { return };
        let page = &self.layout.pages[d.page.min(self.layout.pages.len() - 1)];
        let px = (x - self.page_left(page.width)) / s;
        let py = (y - self.doc_top()) / s + self.scroll_y - self.page_tops[d.page.min(self.page_tops.len() - 1)];
        let (hit, t0) = (d.hit, &d.table);
        let nt = if hit.vertical {
            let b = t0.col_bounds();
            let min = 600;
            let lo = b[hit.index - 1] + min;
            let hi = b.get(hit.index + 1).map_or(i32::MAX, |&v| v - min).max(lo);
            t0.move_col_bound(hit.index, ((px - hit.origin) as i32).clamp(lo, hi))
        } else {
            t0.set_row_height(hit.index, ((py - hit.origin) as i32).max(300))
        };
        let mut p = d.orig.clone();
        let k = p.object_index(hit.at.offset);
        let Some(obj) = p.objects().get(k).map(|o| o.with_table(nt.clone())) else { return };
        p.replace_object(k, Arc::new(obj));
        self.editor.swap_para_unrecorded(hit.at, p);
        if let Some(d) = self.border_drag.as_mut() {
            d.last = Some(nt);
        }
        self.dirty = true;
    }

    pub fn end_border_drag(&mut self) {
        let Some(d) = self.border_drag.take() else { return };
        self.editor.swap_para_unrecorded(d.hit.at, d.orig);
        if let Some(nt) = d.last.filter(|nt| *nt != d.table) {
            if let Some(obj) = self.editor.para_at(d.hit.at).object_at(d.hit.at.offset).map(|o| o.with_table(nt)) {
                self.editor.replace_object(d.hit.at, Arc::new(obj));
            }
        }
        self.dirty = true;
    }

    fn line_in_story(&self, id: StoryId, first: bool, goal: f32) -> Pos {
        let count = self.editor.doc.story(id).paras.len();
        let base = Pos::in_story(id, if first { 0 } else { count - 1 }, 0);
        let g = self.geom(base);
        let l = if first { 0 } else { g.layout.lines.len() - 1 };
        Pos { offset: g.layout.offset_at_x(l, goal - g.xs[l]).0, ..base }
    }

    fn column_at(t: &Table, rel: f32) -> usize {
        let cb = t.col_bounds();
        cb.windows(2).position(|w| rel < w[1] as f32).unwrap_or(t.cols as usize - 1)
    }

    fn table_on_line(&self, base: Pos, g: &Geom, l: usize, goal: f32, dir: i32) -> Option<Pos> {
        let para = self.editor.para_at(base);
        let line = &g.layout.lines[l];
        for (off, o) in para.objects_with_offsets() {
            let Some(t) = o.table.as_deref().filter(|t| t.place.inline) else { continue };
            if off < line.start || off >= line.end {
                continue;
            }
            let x0 = g.xs[l] + g.layout.x_of(l, off) + t.out_margin.left as f32;
            let rel = goal - x0;
            if rel < 0.0 || rel >= t.width() as f32 {
                continue;
            }
            let row = if dir > 0 { 0 } else { t.rows as usize - 1 };
            let k = t.cell_at(row, Self::column_at(t, rel))?;
            return Some(self.line_in_story(t.cells[k].story, dir > 0, goal));
        }
        None
    }

    fn vertical_cell(&self, id: StoryId, goal: f32, dir: i32) -> Option<Pos> {
        let (at, ci) = self.editor.cell_owner(id)?;
        let t = self.editor.table_at(at)?;
        let c = &t.cells[ci];
        let n = OBJECT_CHAR.len_utf8();
        let rect = self.story_block(id)?.1.cell?;
        let origin = rect.x - t.col_bounds()[c.col as usize] as f32;
        let col = Self::column_at(t, goal - origin);
        let leave = |edge: Pos| {
            let li = self.geom(at).layout.line_of(at.offset, false);
            self.line_target(at, li, goal, dir, false).map_or(edge, |(p, _)| p)
        };
        let row = if dir > 0 {
            let r = (c.row + c.row_span) as usize;
            if r >= t.rows as usize {
                return Some(leave(Pos { offset: at.offset + n, ..at }));
            }
            r
        } else {
            match (c.row as usize).checked_sub(1) {
                Some(r) => r,
                None => return Some(leave(at)),
            }
        };
        let k = t.cell_at(row, col)?;
        Some(self.line_in_story(t.cells[k].story, dir > 0, goal))
    }

    fn format_state(&self) -> FormatState {
        let doc = &self.editor.doc;
        let cs = doc.char_shape(self.editor.typing_shape());
        let ps = doc.para_shape(self.editor.current_para_shape());
        let font = doc.font_name(Lang::Hangul, cs.fonts[Lang::Hangul.idx()]);
        FormatState {
            font: if font.is_empty() { "(기본 글꼴)".into() } else { font.to_string() },
            size: cs.height as f32 / 100.0,
            bold: cs.bold,
            italic: cs.italic,
            underline: cs.underline.is_some(),
            strike: cs.strikeout.is_some(),
            sup: cs.script == Script::Super,
            sub: cs.script == Script::Sub,
            color: cs.text_color.0,
            align: ps.align,
            spacing: match ps.line_spacing {
                LineSpacing::Percent(p) => Some(p),
                _ => None,
            },
            can_undo: self.editor.can_undo(),
            can_redo: self.editor.can_redo(),
        }
    }

    fn format_char(&mut self, f: impl Fn(&mut CharShape)) {
        if !self.each_selected_cell(|ed| ed.apply_char_shape(&f)) {
            self.editor.apply_char_shape(f);
        }
        self.dirty = true;
        self.caret_on = true;
    }

    fn format_para(&mut self, f: impl Fn(&mut firefly_model::ParaShape)) {
        if !self.each_selected_cell(|ed| ed.apply_para_shape(&f)) {
            self.editor.apply_para_shape(f);
        }
        self.dirty = true;
        self.caret_on = true;
        self.scroll_to_caret();
    }

    fn each_selected_cell(&mut self, f: impl Fn(&mut Editor)) -> bool {
        let stories = self.cell_selection_stories();
        if stories.is_empty() {
            return false;
        }
        let keep = self.editor.selection();
        self.editor.group(|ed| {
            for id in stories {
                let start = Pos::in_story(id, 0, 0);
                ed.set_selection(Selection { anchor: start, focus: ed.flow_end(start) });
                f(ed);
            }
        });
        let sel = self.cell_sel;
        self.editor.set_selection(keep);
        self.cell_sel = sel;
        true
    }

    pub fn set_font(&mut self, name: &str) {
        let ids = Lang::ALL.map(|l| self.editor.doc.intern_font(l, name));
        self.format_char(|c| c.fonts = ids);
    }

    pub fn step_size(&mut self, dir: i32) {
        self.format_char(|c| {
            let pt = c.height as f32 / 100.0;
            let next = if dir > 0 {
                SIZES.iter().copied().find(|&s| s > pt + 0.01).unwrap_or(pt + 4.0)
            } else {
                SIZES.iter().rev().copied().find(|&s| s < pt - 0.01).unwrap_or((pt - 1.0).max(1.0))
            };
            c.height = (next * 100.0).round() as i32;
        });
    }

    pub fn set_align(&mut self, a: Align) {
        self.format_para(|p| p.align = a);
    }

    pub fn exec(&mut self, cmd: Cmd) -> Option<FileCmd> {
        let st = self.format_state();
        match cmd {
            Cmd::New => return Some(FileCmd::New),
            Cmd::Open => return Some(FileCmd::Open),
            Cmd::Save => return Some(FileCmd::Save),
            Cmd::Font | Cmd::Size | Cmd::Spacing | Cmd::Color | Cmd::Table | Cmd::More | Cmd::Style => self.toggle_popup(cmd),
            Cmd::SizeDown => self.step_size(-1),
            Cmd::SizeUp => self.step_size(1),
            Cmd::Bold => self.format_char(|c| c.bold = !st.bold),
            Cmd::Italic => self.format_char(|c| c.italic = !st.italic),
            Cmd::Underline => self.format_char(|c| {
                c.underline = (!st.underline).then_some(Underline {
                    pos: UnderlinePos::Bottom,
                    shape: LineShape::Solid,
                    color: c.text_color,
                })
            }),
            Cmd::Strike => self.format_char(|c| {
                c.strikeout = (!st.strike).then_some(Strikeout { shape: LineShape::Solid, color: c.text_color })
            }),
            Cmd::Super => self.format_char(|c| c.script = if st.sup { Script::Normal } else { Script::Super }),
            Cmd::Sub => self.format_char(|c| c.script = if st.sub { Script::Normal } else { Script::Sub }),
            Cmd::Align(a) => self.set_align(a),
            Cmd::Page => self.toggle_panel(),
            Cmd::Footnote => self.insert_footnote(),
            Cmd::Picture if self.selected_frame().is_some() => self.toggle_popup(cmd),
            Cmd::Picture => return Some(FileCmd::Picture),
            Cmd::Undo => self.undo(),
            Cmd::Redo => self.redo(),
        }
        None
    }

    fn panel_state(&self) -> PanelState {
        let sec = self.current_section();
        let has = |footer: bool| {
            self.editor
                .find_objects(|k| matches!(k, ObjectKind::HeaderFooter { footer: f, .. } if *f == footer))
                .iter()
                .any(|p| p.section == sec)
        };
        let sides = |footer: bool| {
            let mut out = [false; 3];
            for p in self.editor.find_objects(|k| matches!(k, ObjectKind::HeaderFooter { footer: f, .. } if *f == footer)) {
                if p.section != sec {
                    continue;
                }
                if let Some(ObjectKind::HeaderFooter { pages, .. }) = self.editor.para_at(p).object_at(p.offset).map(|o| o.kind) {
                    out[side_index(pages)] = true;
                }
            }
            out
        };
        PanelState {
            page: self.editor.doc.sections[sec].page,
            header: has(false),
            footer: has(true),
            header_sides: sides(false),
            footer_sides: sides(true),
            page_num: self.page_number().map(|p| p.1),
        }
    }

    pub fn panel_open(&self) -> bool {
        self.panel.is_some() || self.sheet.is_some()
    }

    pub fn panel_editing(&self) -> bool {
        self.panel.as_ref().is_some_and(|p| p.editing.is_some()) || self.sheet.as_ref().is_some_and(|s| s.editing.is_some())
    }

    fn toggle_panel(&mut self) {
        if self.panel.is_some() {
            self.close_panel();
            return;
        }
        self.popup = None;
        self.close_sheet();
        self.layout_toolbar();
        let Some(r) = self.toolbar.anchor(Cmd::Page) else { return };
        self.panel = Some(PagePanel::new(r.x0, r.y1 + 2.0 * self.scale));
    }

    pub fn close_panel(&mut self) {
        self.close_page_panel();
        self.close_sheet();
    }

    fn close_page_panel(&mut self) {
        self.commit_margin();
        if self.panel.take().is_some() {
            self.editor.seal();
        }
    }

    fn commit_margin(&mut self) {
        let Some(p) = self.panel.as_mut() else { return };
        let value = p.edited_value();
        p.editing = None;
        if let Some((i, v)) = value {
            self.change_page(|pg| panel::set_margin(pg, i, v));
        }
    }

    fn panel_click(&mut self, x: f32, y: f32) -> bool {
        let st = self.panel_state();
        let (sc, w) = (self.scale, self.width as f32);
        let Some(p) = self.panel.as_ref() else { return false };
        if !p.frame(&st, sc, w).contains(x, y) {
            self.close_panel();
            return false;
        }
        let item = p.item_at(&st, sc, w, x, y);
        if !matches!(item, Some(PanelItem::Margin(_))) {
            self.commit_margin();
        }
        match item {
            Some(PanelItem::Paper(i)) => {
                let (_, pw, ph) = panel::PAPERS[i];
                self.change_page(|pg| {
                    pg.width = mm(pw);
                    pg.height = mm(ph);
                });
            }
            Some(PanelItem::Landscape(l)) => self.change_page(|pg| pg.landscape = l),
            Some(PanelItem::Margin(i)) => {
                if !self.panel.as_ref().is_some_and(|p| p.editing.as_ref().is_some_and(|e| e.0 == i)) {
                    self.commit_margin();
                    if let Some(p) = self.panel.as_mut() {
                        p.editing = Some((i, String::new(), true));
                    }
                }
            }
            Some(PanelItem::Header(a)) | Some(PanelItem::Footer(a)) => {
                let footer = matches!(item, Some(PanelItem::Footer(_)));
                match a {
                    Act::Edit => {
                        self.close_panel();
                        self.edit_header_footer(footer, None, None, None);
                    }
                    Act::Remove => self.remove_header_footer(footer),
                    Act::Side(k) => {
                        self.close_panel();
                        self.edit_header_footer_side(footer, SIDE_OF[k as usize]);
                    }
                }
            }
            Some(PanelItem::NumPos(i)) => {
                let pos = panel::NUM_POS[i].0;
                self.set_page_number(|cur| {
                    let base = cur.unwrap_or(PageNumber { side: Some('-'), ..Default::default() });
                    Some(PageNumber { pos, ..base })
                });
            }
            Some(PanelItem::NumStyle(i)) => {
                let (_, format, side) = panel::NUM_STYLES[i];
                self.set_page_number(|cur| {
                    let pos = cur.map(|c| c.pos).filter(|&p| p != PageNumPos::None).unwrap_or_default();
                    Some(PageNumber { pos, format, side })
                });
            }
            None => {}
        }
        true
    }

    fn panel_wheel(&mut self, x: f32, y: f32, lines: i32, fine: bool) -> bool {
        let st = self.panel_state();
        let (sc, w) = (self.scale, self.width as f32);
        let Some(p) = self.panel.as_ref() else { return false };
        if !p.frame(&st, sc, w).contains(x, y) {
            return false;
        }
        if let Some(PanelItem::Margin(i)) = p.item_at(&st, sc, w, x, y) {
            self.commit_margin();
            let step = if fine { mm(0.1) } else { mm(1.0) };
            let cur = panel::margin_value(&st.page, i);
            let v = (cur - lines.signum() * step).max(0);
            self.change_page(|pg| panel::set_margin(pg, i, v));
        }
        true
    }

    pub fn panel_type(&mut self, text: &str) {
        if self.sheet.is_some() {
            return self.sheet_type(text);
        }
        let Some((_, buf, fresh)) = self.panel.as_mut().and_then(|p| p.editing.as_mut()) else { return };
        let digits: String = text.chars().filter(|c| c.is_ascii_digit() || *c == '.' || *c == ',').collect();
        if digits.is_empty() {
            return;
        }
        if *fresh {
            buf.clear();
            *fresh = false;
        }
        if buf.len() < 8 {
            buf.push_str(&digits);
        }
    }

    pub fn panel_backspace(&mut self) {
        if self.sheet.is_some() {
            return self.sheet_backspace();
        }
        if let Some((_, buf, fresh)) = self.panel.as_mut().and_then(|p| p.editing.as_mut()) {
            if *fresh {
                buf.clear();
                *fresh = false;
            } else {
                buf.pop();
            }
        }
    }

    pub fn panel_commit(&mut self, step: Option<i32>) {
        if self.sheet.is_some() {
            return self.sheet_commit(step);
        }
        let Some(i) = self.panel.as_ref().and_then(|p| p.editing.as_ref()).map(|e| e.0) else { return };
        self.commit_margin();
        if let (Some(d), Some(p)) = (step, self.panel.as_mut()) {
            let n = panel::MARGINS.len() as i32;
            let next = ((i as i32 + d) % n + n) % n;
            p.editing = Some((next as usize, String::new(), true));
        }
    }

    pub fn panel_escape(&mut self) {
        if self.sheet.is_some() {
            return self.sheet_escape();
        }
        match self.panel.as_mut() {
            Some(p) if p.editing.is_some() => p.editing = None,
            _ => self.close_panel(),
        }
    }

    pub fn open_dropdown(&self) -> Option<Cmd> {
        self.popup.as_ref().map(|p| p.kind.cmd()).or(self.panel.as_ref().map(|_| Cmd::Page))
    }

    pub fn dropdown_click(&mut self, x: f32, y: f32) -> bool {
        if self.sheet.is_some() {
            return self.sheet_click(x, y);
        }
        if self.panel.is_some() { self.panel_click(x, y) } else { self.popup_click(x, y) }
    }

    pub fn dropdown_wheel(&mut self, x: f32, y: f32, lines: i32, fine: bool) -> bool {
        if self.sheet.is_some() {
            return self.sheet_wheel(x, y, lines, fine);
        }
        if self.panel.is_some() { self.panel_wheel(x, y, lines, fine) } else { self.popup_wheel(x, y, lines) }
    }

    fn painter(&mut self) -> Painter<'_> {
        Painter { glyphs: &mut self.glyphs, fonts: &mut self.engine.fonts }
    }

    fn layout_toolbar(&mut self) {
        let (scale, width) = (self.scale, self.width as f32);
        self.toolbar.top = self.menu_h();
        let Ui { toolbar, glyphs, engine, .. } = self;
        toolbar.layout(&mut Painter { glyphs, fonts: &mut engine.fonts }, scale, width);
    }

    pub fn toolbar_hit(&mut self, x: f32, y: f32) -> Option<Cmd> {
        self.layout_toolbar();
        if !self.in_toolbar(y) || x > self.width as f32 {
            return None;
        }
        self.toolbar.hit(x, y)
    }

    pub fn toolbar_press(&mut self, cmd: Cmd) {
        self.eq_settle();
        if Toolbar::is_popup(cmd) {
            self.exec(cmd);
        } else {
            self.toolbar.pressed = Some(cmd);
        }
    }

    pub fn toolbar_release(&mut self, x: f32, y: f32) -> Option<Cmd> {
        let pressed = self.toolbar.pressed.take()?;
        (self.toolbar_hit(x, y) == Some(pressed)).then_some(pressed)
    }

    pub fn toolbar_pressed(&self) -> bool {
        self.toolbar.pressed.is_some()
    }

    pub fn hover(&mut self, x: f32, y: f32) -> bool {
        let t = self.toolbar_hit(x, y);
        let mut changed = t != self.toolbar.hover;
        self.toolbar.hover = t;
        changed |= self.find_hover(x, y);
        changed |= self.eq_hover(x, y);
        changed |= self.menu_hover(x, y);
        changed |= self.sheet_hover(x, y);
        if let Some(d) = self.dialog.as_mut() {
            let (w, h, sc) = (self.width as f32, self.height as f32, self.scale);
            let mut p = Painter { glyphs: &mut self.glyphs, fonts: &mut self.engine.fonts };
            let hv = d.button_at(&mut p, w, h, sc, x, y);
            changed |= hv != d.hover;
            d.hover = hv;
        }
        if self.popup.is_some() {
            let rows = self.popup_rows();
            let (sc, wh) = (self.scale, self.height as f32);
            let p = self.popup.as_mut().unwrap();
            let g = p.geom(rows.len(), p.kind == PopupKind::Fonts, sc, wh);
            let hv = p.item_at(&g, x, y, rows.len());
            changed |= hv != p.hover;
            p.hover = hv;
        }
        if self.panel.is_some() {
            let st = self.panel_state();
            let (sc, w) = (self.scale, self.width as f32);
            let p = self.panel.as_mut().unwrap();
            let hv = p.item_at(&st, sc, w, x, y);
            changed |= hv != p.hover;
            p.hover = hv;
        }
        changed
    }

    pub fn over_dropdown(&self, x: f32, y: f32) -> bool {
        if self.over_sheet(x, y) {
            return true;
        }
        if let Some(p) = &self.panel {
            return p.frame(&self.panel_state(), self.scale, self.width as f32).contains(x, y);
        }
        self.popup.as_ref().is_some_and(|p| {
            let rows = self.rows_for(p);
            p.geom(rows.len(), p.kind == PopupKind::Fonts, self.scale, self.height as f32).frame.contains(x, y)
        })
    }

    pub fn popup_kind(&self) -> Option<PopupKind> {
        self.popup.as_ref().map(|p| p.kind)
    }

    pub fn close_popup(&mut self) {
        self.popup = None;
    }

    fn toggle_popup(&mut self, cmd: Cmd) {
        let Some(kind) = PopupKind::for_cmd(cmd) else { return };
        if self.popup_kind().map(PopupKind::cmd) == Some(cmd) {
            self.popup = None;
            return;
        }
        let kind = match kind {
            PopupKind::TableGrid if self.table_ctx().is_some() => PopupKind::TableMenu,
            PopupKind::PictureMenu if self.selected_drawing().is_some() => PopupKind::DrawingMenu,
            k => k,
        };
        self.open_popup(kind);
    }

    fn open_popup(&mut self, kind: PopupKind) {
        let cmd = kind.cmd();
        self.close_panel();
        self.layout_toolbar();
        let r = if kind == PopupKind::Styles {
            crate::widgets::R::new(6.0 * self.scale, 0.0, 6.0 * self.scale, self.chrome_h() - 2.0 * self.scale)
        } else {
            let Some(r) = self.toolbar.anchor(cmd) else { return };
            r
        };
        if kind == PopupKind::Fonts && self.families.is_empty() {
            self.families = self.engine.fonts.families();
        }
        let mut p = Popup::new(kind, r.x0, r.y1 + 2.0 * self.scale);
        let st = self.format_state();
        let rows = self.rows_for(&p);
        let current = match kind {
            PopupKind::Fonts => rows.iter().position(|n| *n == st.font),
            PopupKind::Sizes => SIZES.iter().position(|&s| (s - st.size).abs() < 0.05),
            PopupKind::Spacing => st.spacing.and_then(|v| SPACINGS.iter().position(|&s| s == v)),
            PopupKind::Styles => Some(self.editor.para_at(self.editor.caret()).style as usize),
            PopupKind::Colors
            | PopupKind::CellColors
            | PopupKind::LineColors
            | PopupKind::FillColors
            | PopupKind::TableGrid
            | PopupKind::TableMenu
            | PopupKind::More
            | PopupKind::PictureMenu
            | PopupKind::DrawingMenu => None,
        };
        let g = p.geom(rows.len(), kind == PopupKind::Fonts, self.scale, self.height as f32);
        if let Some(c) = current {
            p.scroll = c.saturating_sub(g.visible / 2).min(rows.len().saturating_sub(g.visible));
        }
        let over = g.frame.x1 - (self.width as f32 - 4.0 * self.scale);
        if over > 0.0 {
            p.x = (p.x - over).max(0.0);
        }
        self.popup = Some(p);
    }

    fn rows_for(&self, p: &Popup) -> Vec<String> {
        match p.kind {
            PopupKind::Fonts => {
                let q = format!("{}{}", p.filter, p.preedit).to_lowercase();
                self.families.iter().filter(|n| q.is_empty() || n.to_lowercase().contains(&q)).cloned().collect()
            }
            PopupKind::Sizes => SIZES.iter().map(|&s| crate::widgets::fmt_size(s)).collect(),
            PopupKind::Spacing => SPACINGS.iter().map(|s| format!("{s}%")).collect(),
            PopupKind::TableMenu => TableOp::MENU.iter().map(|(_, t)| t.to_string()).collect(),
            PopupKind::PictureMenu => PicOp::MENU.iter().map(|(_, t)| t.to_string()).collect(),
            PopupKind::DrawingMenu => DrawOp::MENU.iter().map(|(_, t)| t.to_string()).collect(),
            PopupKind::Styles => self.editor.doc.styles.iter().map(|s| s.name.clone()).collect(),
            PopupKind::More => self.toolbar.hidden.iter().map(|c| c.tip().split(" — ").next().unwrap_or("").to_string()).collect(),
            PopupKind::Colors | PopupKind::CellColors | PopupKind::LineColors | PopupKind::FillColors | PopupKind::TableGrid => {
                Vec::new()
            }
        }
    }

    fn popup_rows(&self) -> Vec<String> {
        self.popup.as_ref().map_or_else(Vec::new, |p| self.rows_for(p))
    }

    pub fn popup_click(&mut self, x: f32, y: f32) -> bool {
        let Some(p) = self.popup.as_ref() else { return false };
        let rows = self.rows_for(p);
        let g = p.geom(rows.len(), p.kind == PopupKind::Fonts, self.scale, self.height as f32);
        if !g.frame.contains(x, y) {
            self.popup = None;
            return false;
        }
        if let Some(i) = p.item_at(&g, x, y, rows.len()) {
            self.choose(i, &rows);
        }
        true
    }

    fn choose(&mut self, i: usize, rows: &[String]) {
        let Some(kind) = self.popup_kind() else { return };
        self.popup = None;
        match kind {
            PopupKind::Fonts => {
                if let Some(name) = rows.get(i) {
                    let name = name.clone();
                    self.set_font(&name);
                }
            }
            PopupKind::Sizes => self.format_char(|c| c.height = (SIZES[i] * 100.0).round() as i32),
            PopupKind::Spacing => self.format_para(|p| p.line_spacing = LineSpacing::Percent(SPACINGS[i])),
            PopupKind::Colors => {
                let c = Color(PALETTE[i]);
                self.format_char(|cs| {
                    cs.text_color = c;
                    if let Some(u) = cs.underline.as_mut() {
                        u.color = c;
                    }
                });
            }
            PopupKind::CellColors => self.fill_cells(Some(Color(PALETTE[i]))),
            PopupKind::Styles => {
                self.editor.apply_style(i as u16);
                self.after_edit();
            }
            PopupKind::PictureMenu => {
                if let Some(&(op, _)) = PicOp::MENU.get(i) {
                    self.picture_op(op);
                }
            }
            PopupKind::DrawingMenu => {
                if let Some(&(op, _)) = DrawOp::MENU.get(i) {
                    self.drawing_op(op);
                }
            }
            PopupKind::LineColors => self.drawing_op(DrawOp::SetLineColor(Color(PALETTE[i]))),
            PopupKind::FillColors => self.drawing_op(DrawOp::SetFillColor(Color(PALETTE[i]))),
            PopupKind::More => {
                if let Some(&cmd) = self.toolbar.hidden.get(i) {
                    self.pending_file = self.exec(cmd);
                }
            }
            PopupKind::TableGrid => {
                let (rows, cols) = (i / TABLE_COLS + 1, i % TABLE_COLS + 1);
                self.insert_table(rows as u16, cols as u16);
            }
            PopupKind::TableMenu => {
                if let Some(&(op, _)) = TableOp::MENU.get(i) {
                    self.table_op(op);
                }
            }
        }
    }

    pub fn popup_wheel(&mut self, x: f32, y: f32, lines: i32) -> bool {
        let Some(p) = self.popup.as_ref() else { return false };
        let rows = self.rows_for(p);
        let g = p.geom(rows.len(), p.kind == PopupKind::Fonts, self.scale, self.height as f32);
        if !g.frame.contains(x, y) {
            return false;
        }
        self.popup.as_mut().unwrap().scroll_by(lines, rows.len(), g.visible);
        true
    }

    pub fn popup_type(&mut self, text: &str) -> bool {
        match self.popup.as_mut() {
            Some(p) if p.kind == PopupKind::Fonts => {
                p.filter.push_str(text);
                p.preedit.clear();
                p.scroll = 0;
                p.hover = None;
                true
            }
            _ => false,
        }
    }

    pub fn popup_backspace(&mut self) {
        if let Some(p) = self.popup.as_mut() {
            p.filter.pop();
            p.scroll = 0;
        }
    }

    pub fn popup_enter(&mut self) {
        let Some(p) = self.popup.as_ref() else { return };
        let rows = self.rows_for(p);
        let i = p.hover.unwrap_or(p.scroll);
        if i < rows.len() || (p.kind.is_grid() && i < p.kind.grid().1) {
            self.choose(i, &rows);
        } else {
            self.popup = None;
        }
    }

    pub fn popup_move(&mut self, dir: i32) {
        let Some(p) = self.popup.as_ref() else { return };
        let rows = self.rows_for(p);
        let g = p.geom(rows.len(), p.kind == PopupKind::Fonts, self.scale, self.height as f32);
        let n = if p.kind.is_grid() { p.kind.grid().1 } else { rows.len() };
        if n == 0 {
            return;
        }
        let p = self.popup.as_mut().unwrap();
        let cur = p.hover.map_or(if dir > 0 { -1 } else { n as i32 }, |h| h as i32);
        let next = (cur + dir).clamp(0, n as i32 - 1) as usize;
        p.hover = Some(next);
        if !p.kind.is_grid() {
            if next < p.scroll {
                p.scroll = next;
            } else if next >= p.scroll + g.visible {
                p.scroll = next + 1 - g.visible;
            }
        }
    }

    pub fn dialog_button_at(&mut self, x: f32, y: f32) -> Option<usize> {
        let (w, h, sc) = (self.width as f32, self.height as f32, self.scale);
        let d = self.dialog.as_ref()?;
        let mut p = Painter { glyphs: &mut self.glyphs, fonts: &mut self.engine.fonts };
        d.button_at(&mut p, w, h, sc, x, y)
    }

    fn set_focus(&mut self, p: Pos, extend: bool, upstream: bool) {
        let anchor = self.editor.selection().anchor;
        self.editor.set_selection(if extend { Selection { anchor, focus: p } } else { Selection::caret(p) });
        self.upstream = upstream;
        self.caret_on = true;
        self.cell_sel = None;
        self.scroll_to_caret();
    }

    pub fn move_horiz(&mut self, dir: i32, word: bool, extend: bool) {
        self.goal_x = None;
        let sel = self.editor.selection();
        let target = if !extend && !sel.is_collapsed() {
            let (a, b) = sel.ordered();
            if dir < 0 { a } else { b }
        } else {
            let f = sel.focus;
            let step = match (dir < 0, word) {
                (true, false) => self.editor.prev_grapheme(f),
                (true, true) => self.editor.prev_word(f),
                (false, false) => self.editor.next_grapheme(f),
                (false, true) => self.editor.next_word(f),
            };
            if extend { step } else { self.cross_table(f, dir).unwrap_or(step) }
        };
        self.set_focus(target, extend, false);
    }

    fn adjacent_line(&self, s: usize, p: usize, l: usize, dir: i32) -> Option<(usize, usize, usize)> {
        let secs = &self.layout.sections;
        if dir < 0 {
            if l > 0 {
                return Some((s, p, l - 1));
            }
            let (s2, p2) = if p > 0 {
                (s, p - 1)
            } else if s > 0 {
                (s - 1, secs[s - 1].len() - 1)
            } else {
                return None;
            };
            Some((s2, p2, secs[s2][p2].layout.lines.len() - 1))
        } else {
            if l + 1 < secs[s][p].layout.lines.len() {
                return Some((s, p, l + 1));
            }
            let (s2, p2) = if p + 1 < secs[s].len() {
                (s, p + 1)
            } else if s + 1 < secs.len() {
                (s + 1, 0)
            } else {
                return None;
            };
            Some((s2, p2, 0))
        }
    }

    fn adjacent_story_line(&self, id: StoryId, p: usize, l: usize, dir: i32) -> Option<(usize, usize)> {
        let (_, b) = self.story_block(id)?;
        let paras = &b.layout.paras;
        if dir < 0 {
            if l > 0 {
                Some((p, l - 1))
            } else if p > 0 {
                Some((p - 1, paras[p - 1].lines.len() - 1))
            } else {
                None
            }
        } else if l + 1 < paras[p].lines.len() {
            Some((p, l + 1))
        } else if p + 1 < paras.len() {
            Some((p + 1, 0))
        } else {
            None
        }
    }

    pub fn move_vert(&mut self, dir: i32, extend: bool) {
        self.ensure_layout();
        let c = self.editor.caret();
        let g = self.geom(c);
        let li = g.layout.line_of(c.offset, self.upstream);
        let goal = self.goal_x.unwrap_or_else(|| g.xs[li] + g.layout.x_of(li, c.offset));
        let (pos, up) = match self.line_target(c, li, goal, dir, extend) {
            Some(t) => t,
            None => match c.story.filter(|_| !extend).and_then(|id| self.vertical_cell(id, goal, dir)) {
                Some(p) => (p, false),
                None => (if dir < 0 { self.editor.flow_start(c) } else { self.editor.flow_end(c) }, false),
            },
        };
        self.set_focus(pos, extend, up);
        let shift = if pos.story == c.story {
            let g3 = self.geom(pos);
            g3.xs[g3.layout.line_of(pos.offset, up)] - g.xs[li]
        } else {
            0.0
        };
        self.goal_x = Some(goal + shift);
    }

    fn line_target(&self, from: Pos, li: usize, goal: f32, dir: i32, extend: bool) -> Option<(Pos, bool)> {
        let (base, l) = match from.story {
            None => self.adjacent_line(from.section, from.para, li, dir).map(|(s, p, l)| (Pos::new(s, p, 0), l)),
            Some(id) => self.adjacent_story_line(id, from.para, li, dir).map(|(p, l)| (Pos::in_story(id, p, 0), l)),
        }?;
        let g2 = self.geom(base);
        let from_x = {
            let gf = self.geom(from);
            gf.xs[li.min(gf.xs.len() - 1)]
        };
        let goal = goal + g2.xs[l] - from_x;
        if let Some(p) = self.table_on_line(base, &g2, l, goal, dir).filter(|_| !extend) {
            return Some((p, false));
        }
        let (off, up) = g2.layout.offset_at_x(l, goal - g2.xs[l]);
        Some((Pos { offset: off, ..base }, up))
    }

    pub fn home(&mut self, doc: bool, extend: bool) {
        self.goal_x = None;
        let c = self.editor.caret();
        let p = if doc {
            self.editor.flow_start(c)
        } else {
            self.ensure_layout();
            let pl = self.geom(c).layout;
            Pos { offset: pl.lines[pl.line_of(c.offset, self.upstream)].start, ..c }
        };
        self.set_focus(p, extend, false);
    }

    pub fn end(&mut self, doc: bool, extend: bool) {
        self.goal_x = None;
        let c = self.editor.caret();
        if doc {
            let p = self.editor.flow_end(c);
            self.set_focus(p, extend, false);
            return;
        }
        self.ensure_layout();
        let pl = self.geom(c).layout;
        let (off, up) = pl.line_end(pl.line_of(c.offset, self.upstream));
        self.set_focus(Pos { offset: off, ..c }, extend, up);
    }

    pub fn page_move(&mut self, dir: i32, extend: bool) {
        if self.editor.caret().story.is_some() {
            self.scroll_by_px(self.view_h() * 0.9 * dir as f32);
            return;
        }
        let (x, y, _) = self.caret_screen_rect();
        let before = self.scroll_y;
        let dy = self.view_h() * 0.9 * dir as f32;
        self.scroll_by_px(dy);
        let moved = (self.scroll_y - before) * self.hu();
        let top = self.doc_top();
        let ty = (y + 1.0 + dy - moved).clamp(top, top + self.view_h() - 1.0);
        let (p, up) = self.hit_test(x, ty);
        let anchor = self.editor.selection().anchor;
        self.editor.set_selection(if extend { Selection { anchor, focus: p } } else { Selection::caret(p) });
        self.upstream = up;
        self.caret_on = true;
    }

    fn select_by_clicks(&mut self, p: Pos, up: bool, count: u32, extend: bool) {
        let sel = match count {
            1 if extend => Selection { anchor: self.editor.selection().anchor, focus: p },
            1 => Selection::caret(p),
            2 => {
                let (a, b) = self.editor.word_at(p);
                Selection { anchor: a, focus: b }
            }
            _ => {
                let (a, b) = self.editor.para_bounds(p);
                Selection { anchor: a, focus: b }
            }
        };
        self.editor.set_selection(sel);
        self.upstream = up && count == 1;
        self.caret_on = true;
    }

    pub fn click(&mut self, x: f32, y: f32, count: u32, extend: bool) {
        self.multi.clear();
        self.click_at(x, y, count, extend);
        if count == 2 && self.eq.is_none() {
            if let Some(at) = self.selected_equation().or_else(|| self.equation_in_selection()) {
                self.eq_edit_at(at);
            }
        }
    }

    fn click_at(&mut self, x: f32, y: f32, count: u32, extend: bool) {
        let (pi, px, py) = self.page_point(x, y);
        self.goal_x = None;
        self.cell_sel = None;
        let current = self.editor.caret().story;
        if count == 1 {
            self.press_origin = Some(self.body_return());
        }
        let (body, in_current, in_note, in_cell) = {
            let page = &self.layout.pages[pi];
            let in_current = current
                .and_then(|id| page.blocks().find(|b| b.story == id))
                .filter(|b| match b.cell {
                    Some(r) => r.contains(px, py),
                    None => grow(b.rect(), 300.0).contains(px, py),
                })
                .map(|b| Self::story_hit(b, px, py));
            let in_note = page
                .footnotes
                .iter()
                .chain(&page.endnotes)
                .find(|b| grow(b.rect(), 100.0).contains(px, py))
                .map(|b| Self::story_hit(b, px, py));
            let in_cell = page
                .boxes
                .iter()
                .rev()
                .chain(page.cells.iter().rev())
                .find(|b| b.hit_rect().contains(px, py))
                .map(|b| (b.story, Self::story_hit(b, px, py)));
            (page.body, in_current, in_note, in_cell)
        };
        if let Some((id, (p, up))) = in_cell {
            let here = current.and_then(|c| self.story_context(c));
            if self.story_context(id) == here {
                self.story_page = pi;
                self.select_by_clicks(p, up, count, extend && current == Some(id));
                return;
            }
        }
        if let Some((p, up)) = in_current {
            self.story_page = pi;
            self.select_by_clicks(p, up, count, extend);
            return;
        }
        if count == 2 && (py < body.y || py > body.y + body.h) {
            let back = self.press_origin.take();
            self.edit_header_footer(py > body.y, Some(pi), Some((px, py)), back);
            return;
        }
        if let Some((p, up)) = in_note {
            if current.is_some() {
                self.leave_story(self.body_return());
            }
            self.story_return = None;
            self.story_page = pi;
            self.select_by_clicks(p, up, count, false);
            return;
        }
        let (p, up) = self.body_hit(pi, px, py);
        if current.is_some() {
            self.leave_story(p);
            let (p, up) = match in_cell.filter(|(id, _)| self.story_context(*id).is_none()) {
                Some((_, hit)) => hit,
                None => (self.editor.caret(), up),
            };
            self.story_page = pi;
            self.select_by_clicks(p, up, count, false);
            return;
        }
        self.select_by_clicks(p, up, count, extend);
    }

    pub fn drag(&mut self, x: f32, y: f32) {
        let (top, vh) = (self.doc_top(), self.view_h());
        let step = 40.0 * self.scale;
        if y < top {
            self.scroll_by_px((y - top).max(-step));
        } else if y > top + vh {
            self.scroll_by_px((y - top - vh).min(step));
        }
        let (pi, px, py) = self.page_point(x, y.clamp(top, top + vh - 1.0));
        let anchor = self.editor.selection().anchor;
        if let Some((at, ci)) = anchor.story.and_then(|id| self.editor.cell_owner(id)) {
            let under = self.layout.pages[pi].cells.iter().rev().find(|b| b.hit_rect().contains(px, py)).map(|b| b.story);
            let other = under.and_then(|s| self.editor.table_at(at)?.cell_of(s)).filter(|&cj| cj != ci);
            if let Some(cj) = other {
                self.cell_sel = Some(CellSel { at, anchor: ci, focus: cj, extend: false });
                self.editor.set_selection(Selection::caret(anchor));
                self.caret_on = true;
                return;
            }
            self.cell_sel = None;
        }
        let (p, up) = match anchor.story {
            None => self.body_hit(pi, px, py),
            Some(id) => match self.layout.pages[pi].blocks().find(|b| b.story == id) {
                Some(b) => Self::story_hit(b, px, py),
                None => return,
            },
        };
        self.editor.set_selection(Selection { anchor, focus: p });
        self.upstream = up;
        self.caret_on = true;
    }

    pub fn render(&mut self, cv: &mut Canvas) {
        self.ensure_layout();
        self.clamp_scroll();
        self.layout_toolbar();
        self.find_refresh();
        self.draw_document(cv);
        self.draw_toolbar(cv);
        self.draw_find_bar(cv);
        self.draw_eq_bar(cv);
        self.draw_status(cv);
        self.draw_menu(cv);
        let (w, h, sc) = (self.width as f32, self.height as f32, self.scale);
        let rows = self.popup_rows();
        let header = self.popup.as_ref().filter(|p| p.kind == PopupKind::Fonts).map(|p| {
            if p.filter.is_empty() && p.preedit.is_empty() {
                "입력해서 찾기".to_string()
            } else {
                format!("찾기: {}{}", p.filter, p.preedit)
            }
        });
        let st = self.format_state();
        let selected = match self.popup_kind() {
            Some(PopupKind::Fonts) => rows.iter().position(|n| *n == st.font),
            Some(PopupKind::Sizes) => SIZES.iter().position(|&s| (s - st.size).abs() < 0.05),
            Some(PopupKind::Spacing) => st.spacing.and_then(|v| SPACINGS.iter().position(|&s| s == v)),
            _ => None,
        };
        let current_color = match self.popup_kind() {
            Some(PopupKind::CellColors) => self.cell_fill().map_or(u32::MAX, |c| c.0),
            Some(PopupKind::LineColors) => self
                .selected_drawing()
                .and_then(|(_, d)| d.shapes.iter().find_map(|s| s.stroke).map(|s| s.color.0))
                .unwrap_or(u32::MAX),
            Some(PopupKind::FillColors) => self
                .selected_drawing()
                .and_then(|(_, d)| {
                    d.shapes.iter().find_map(|s| if let firefly_model::Fill::Solid(c) = s.fill { Some(c.0) } else { None })
                })
                .unwrap_or(u32::MAX),
            _ => st.color,
        };
        self.draw_sheet(cv);
        let panel_state = self.panel.as_ref().map(|_| self.panel_state());
        let Ui { popup, panel, dialog, glyphs, engine, .. } = self;
        let mut p = Painter { glyphs, fonts: &mut engine.fonts };
        if let Some(pp) = popup.as_ref() {
            pp.draw(cv, &mut p, &ListView { rows: &rows, selected, header }, current_color, sc, h);
        }
        if let (Some(pn), Some(ps)) = (panel.as_ref(), panel_state.as_ref()) {
            pn.draw(cv, &mut p, ps, sc, w);
        }
        if let Some(d) = dialog.as_ref() {
            d.draw(cv, &mut p, w, h, sc);
        }
    }

    fn draw_toolbar(&mut self, cv: &mut Canvas) {
        cv.reset_clip();
        let st = self.format_state();
        let (w, sc) = (self.width as f32, self.scale);
        let open = self.open_dropdown();
        let Ui { toolbar, glyphs, engine, .. } = self;
        toolbar.draw(cv, &mut Painter { glyphs, fonts: &mut engine.fonts }, &st, w, sc, open);
    }

    fn draw_document(&mut self, cv: &mut Canvas) {
        let s = self.hu();
        let top0 = self.doc_top();
        let vh = self.view_h();
        let bottom = top0 + vh;
        cv.set_clip(0, top0 as i32, self.width as i32, bottom as i32);
        cv.fill(0.0, top0, self.width as f32, bottom, color::DESK);

        let visible: Vec<(usize, f32, f32)> = (0..self.layout.pages.len())
            .filter_map(|i| {
                let p = &self.layout.pages[i];
                let top = self.page_top(i);
                (top < bottom && top + p.height * s > top0).then(|| (i, self.page_left(p.width), top))
            })
            .collect();
        let caret = (self.caret_on && self.focused && self.dialog.is_none() && self.eq.is_none() && self.cell_sel.is_none())
            .then(|| self.caret_doc_rect());
        let (sa, sb) = self.editor.selection().ordered();
        let preedit = self.preedit.as_ref().map(|p| {
            let c = self.editor.caret();
            (c, c.offset + p.text.len())
        });
        let scale = self.scale;
        let view_w = self.width as f32;
        let editing = self.editor.caret().story.and_then(|id| self.story_context(id));
        let story_page = editing.and_then(|id| self.story_block(id)).map_or(0, |(p, _)| p);
        let story_label = editing.map(|id| self.story_label(id));
        let cell_sel = self.cell_selection_stories();
        let sel_pic = self
            .selected_frame()
            .and_then(|(at, _)| self.editor.para_at(at).object_at(at.offset).map(|o| Arc::as_ptr(o) as usize));
        let multi: Vec<usize> = self.multi_ptrs();
        let vertices = self.vertex_handles();
        let rubber = self.rubber_rect();

        let Ui { layout, glyphs, engine, editor, images, find, shape_cache, .. } = self;
        let marks: Option<&Marks> = find.as_ref().filter(|f| f.visible && !f.found.is_empty()).map(|f| &f.marks);
        let doc = &editor.doc;
        let clip = (top0, bottom);
        images.begin_frame();
        shape_cache.begin_frame();
        for (pi, left, top) in visible {
            let page = &layout.pages[pi];
            let (w, h) = (page.width * s, page.height * s);
            cv.fill_alpha(left + 1.0, top + 2.0, left + w + 2.0, top + h + 3.0, color::SHADOW, 28);
            cv.fill(left, top, left + w, top + h, color::PAGE);
            draw_margin_marks(cv, page, left, top, s, scale);
            draw_cell_boxes(cv, doc, page, (left, top), s, clip);
            draw_pictures(cv, doc, images, page, (left, top), s, clip);
            for cb in page.cell_boxes.iter().filter(|cb| cell_sel.contains(&cb.story)) {
                let r = cb.rect;
                cv.fill_alpha(left + r.x * s, top + r.y * s, left + (r.x + r.w) * s, top + (r.y + r.h) * s, color::SELECTION, 60);
            }
            let mut painter = Painter { glyphs, fonts: &mut engine.fonts };
            let bm = BoxMarks { sel: (sa != sb && sel_pic.is_none()).then_some((sa, sb)), preedit, marks, scale };
            draw_drawings(cv, &mut painter, doc, shape_cache, page, (left, top), s, clip, false, bm);
            for b in page.flow_blocks() {
                let sel = (sa != sb && sa.story == Some(b.story) && sel_pic.is_none()).then_some((sa, sb));
                let pre = preedit.filter(|(pc, _)| pc.story == Some(b.story));
                draw_block(cv, &mut painter, doc, b, (left, top), s, sel, pre, marks, clip, scale);
            }
            for r in &page.rules {
                let y = (top + r.y * s).round();
                let t = (r.thickness * s).max(1.0).round();
                cv.fill(left + r.x * s, y, left + (r.x + r.w) * s, y + t, color::NOTE_RULE);
            }
            for v in &page.vrules {
                let x = (left + v.x * s).round();
                cv.fill(x, top + v.y0 * s, x + (12.0 * s).max(1.0).round(), top + v.y1 * s, color::NOTE_RULE);
            }
            if let Some(m) = &page.page_num {
                let lay = &m.layout;
                let ox = left + (m.x - lay.lines[0].xs[0]) * s;
                draw_line(cv, &mut painter, doc, &m.para, lay, 0, ox, top + m.y * s, s);
            }
            for pl in &page.lines {
                let place = &layout.sections[page.section][pl.para];
                let lay = &place.layout;
                let line = &lay.lines[pl.line];
                let ox = left + pl.x * s;
                let oy = top + pl.y * s;
                if oy > bottom || oy + line.advance * s < top0 {
                    continue;
                }
                if let Some(m) = marks {
                    let base = Pos::new(page.section, pl.para, 0);
                    for &(a, z) in m.in_para(None, page.section, pl.para) {
                        let (a, z) = (Pos { offset: a, ..base }, Pos { offset: z, ..base });
                        for (x0, x1) in selection_spans(lay, pl.line, base, a, z) {
                            cv.fill_alpha(ox + x0 * s, oy, ox + x1 * s, oy + line.advance * s, color::FOUND, 120);
                        }
                    }
                }
                if sa != sb && sa.story.is_none() && sel_pic.is_none() {
                    for (x0, x1) in selection_spans(lay, pl.line, Pos::new(page.section, pl.para, 0), sa, sb) {
                        cv.fill_alpha(ox + x0 * s, oy, ox + x1 * s, oy + line.advance * s, color::SELECTION, 60);
                    }
                }
                let para = &doc.sections[page.section].paras[pl.para];
                draw_line(cv, &mut painter, doc, para, lay, pl.line, ox, oy, s);
                if let Some((pc, pend)) = preedit {
                    if pc.story.is_none() && pc.section == page.section && pc.para == pl.para {
                        draw_preedit_line(cv, lay, pl.line, pc.offset, pend, ox, oy, s, scale);
                    }
                }
            }
            draw_drawings(cv, &mut painter, doc, shape_cache, page, (left, top), s, clip, true, bm);
            if let Some(id) = editing {
                let is_header = page.header.as_ref().is_some_and(|x| x.story == id);
                let area = page.blocks().find(|b| b.story == id).map(|b| {
                    let r = b.rect();
                    let m = 250.0;
                    let (body_top, body_bottom) = (page.body.y, page.body.y + page.body.h);
                    let (y0, y1) = if is_header {
                        (r.y - m, (r.y + r.h).max(body_top))
                    } else if page.footer.as_ref().is_some_and(|x| x.story == id) {
                        (body_bottom.min(r.y), r.y + r.h + m)
                    } else {
                        (r.y - m, r.y + r.h + m)
                    };
                    (left + (r.x - m) * s, top + y0 * s, left + (r.x + r.w + m) * s, top + y1 * s)
                });
                let (x0, y0, x1, y1) = area.unwrap_or((left, top, left, top));
                let (pr, pb) = (left + w, top + h);
                for (a, b, c, d) in [(left, top, pr, y0), (left, y1, pr, pb), (left, y0, x0, y1), (x1, y0, pr, y1)] {
                    if c > a && d > b {
                        cv.fill_alpha(a, b, c, d, color::PAGE, 150);
                    }
                }
                if area.is_some() {
                    let line = scale.max(1.0).round();
                    cv.stroke(x0, y0, x1, y1, line, color::STORY_FRAME);
                    if let Some(label) = story_label.as_ref().filter(|_| pi == story_page) {
                        let fs = (11.0 * scale).round();
                        let (tw, th, gap) = (painter.measure(label, fs) + 10.0 * scale, (fs * 1.6).round(), 6.0 * scale);
                        let (tx, ty) = if pr + gap + tw <= view_w - gap {
                            (pr + gap, y0)
                        } else if is_header {
                            (x0, y0 - th)
                        } else {
                            (x0, y1)
                        };
                        cv.fill(tx, ty, tx + tw, ty + th, color::STORY_FRAME);
                        painter.text(cv, label, tx + 5.0 * scale, ty + fs * 1.15, fs, 0xFFFFFF, HAlign::Left);
                    }
                }
            }
            let sel_rect = sel_pic.and_then(|o| {
                page.pictures
                    .iter()
                    .find(|pp| pp.pic.obj == o)
                    .map(|pp| pp.rect)
                    .or_else(|| page.drawings.iter().find(|pd| pd.draw.obj == o).map(|pd| pd.rect))
            });
            if let Some(r) = sel_rect {
                draw_picture_handles(cv, r, (left, top), s, scale);
            }
            for pd in page.drawings.iter().filter(|pd| multi.contains(&pd.draw.obj)) {
                let r = pd.rect;
                let line = scale.max(1.0).round();
                let (x0, y0) = ((left + r.x * s).round(), (top + r.y * s).round());
                let (x1, y1) = ((left + (r.x + r.w) * s).round(), (top + (r.y + r.h) * s).round());
                cv.stroke(x0 - 2.0 * line, y0 - 2.0 * line, x1 + 2.0 * line, y1 + 2.0 * line, line, color::SELECTION);
            }
            if let Some((vp, pts)) = vertices.as_ref().filter(|(vp, _)| *vp == pi) {
                let _ = vp;
                let k = (3.0 * scale).round();
                let line = scale.max(1.0).round();
                for &(hx, hy) in pts {
                    let (x, y) = ((left + hx * s).round(), (top + hy * s).round());
                    cv.fill(x - k, y - k, x + k, y + k, color::SELECTION);
                    cv.stroke(x - k, y - k, x + k, y + k, line, 0xFFFFFF);
                }
            }
            if let Some((_, r)) = rubber.filter(|(rp, _)| *rp == pi) {
                let line = scale.max(1.0).round();
                let (x0, y0) = ((left + r.x * s).round(), (top + r.y * s).round());
                let (x1, y1) = ((left + (r.x + r.w) * s).round(), (top + (r.y + r.h) * s).round());
                cv.fill_alpha(x0, y0, x1.max(x0 + 1.0), y1.max(y0 + 1.0), color::SELECTION, 30);
                cv.stroke(x0, y0, x1.max(x0 + 1.0), y1.max(y0 + 1.0), line, color::SELECTION);
            }
            if let Some((cp, cx, cy, ch)) = caret.filter(|_| sel_pic.is_none()) {
                if cp == pi {
                    let x = (left + cx * s).round();
                    let wpx = (1.5 * scale).round().max(1.0);
                    cv.fill(x, top + cy * s, x + wpx, top + (cy + ch) * s, color::CARET);
                }
            }
        }
        cv.reset_clip();
    }

    fn story_label(&self, id: StoryId) -> String {
        let kind = self.editor.story_anchor(id).and_then(|p| self.editor.para_at(p).object_at(p.offset).map(|o| o.kind));
        let what = match kind {
            Some(ObjectKind::HeaderFooter { footer: false, .. }) => "머리말",
            Some(ObjectKind::HeaderFooter { footer: true, .. }) => "꼬리말",
            Some(ObjectKind::Note { endnote: true, .. }) => "미주",
            _ => "각주",
        };
        format!("{what} · Esc: 본문으로")
    }

    fn status_text(&mut self) -> (String, String) {
        let (page, ..) = self.caret_doc_rect();
        let c = self.editor.caret();
        let g = self.geom(c);
        let li = g.layout.line_of(c.offset, self.upstream);
        let pg = &self.layout.pages[page];
        let start = g.layout.lines[li].start.min(c.offset);
        let para = self.editor.para_at(c);
        let hidden = para.objects_with_offsets().filter(|(i, o)| (start..c.offset).contains(i) && !o.visible()).count();
        let col = para.text()[start..c.offset].chars().count() - hidden + 1;
        let total = self.layout.pages.len();
        let cell = self
            .table_ctx()
            .and_then(|(at, ci)| {
                let c = &self.editor.table_at(at)?.cells[ci];
                Some(format!("표 {}{}", col_name(c.col), c.row + 1))
            })
            .or_else(|| self.text_box_owner().map(|_| "글상자 · Esc: 상자 고르기".to_string()));
        let left = match (c.story, c.story.and_then(|id| self.story_context(id))) {
            (None, _) => {
                let line_in_page =
                    pg.lines.iter().position(|pl| pl.para == c.para && pl.line == li).map_or(1, |i| i + 1);
                format!("{} / {total}쪽    {line_in_page}줄  {col}칸", page + 1)
            }
            (Some(_), None) => format!("{} / {total}쪽    {}    {col}칸", page + 1, cell.unwrap_or_default()),
            (Some(_), Some(id)) => {
                let cell = cell.map(|c| format!(" · {c}")).unwrap_or_default();
                format!("{}{cell}    {} / {total}쪽    {col}칸", self.story_label(id), page + 1)
            }
        };
        let zoom = format!("{}%", (self.zoom * 100.0).round());
        let right = if self.editor.is_modified() { format!("수정됨    {zoom}") } else { zoom };
        (left, right)
    }

    fn draw_status(&mut self, cv: &mut Canvas) {
        let h = self.status_h();
        let y0 = self.height as f32 - h;
        let w = self.width as f32;
        cv.reset_clip();
        cv.fill(0.0, y0, w, self.height as f32, color::STATUS_BG);
        cv.fill(0.0, y0, w, y0 + 1.0, color::STATUS_LINE);
        let (pos, right) = self.status_text();
        let (left, fg) = match (self.toolbar.hover, &self.message) {
            (Some(cmd), _) => (cmd.tip().to_string(), color::STATUS_TEXT),
            (None, Some((m, err))) => (m.clone(), if *err { color::ERROR_TEXT } else { color::STATUS_TEXT }),
            _ => (pos, color::STATUS_TEXT),
        };
        let size = (12.0 * self.scale).round();
        let base = (y0 + h * 0.5 + size * 0.36).round();
        let pad = 14.0 * self.scale;
        let mut p = self.painter();
        let rw = p.measure(&right, size);
        let shown = p.fit(&left, size, w - 3.0 * pad - rw);
        p.text(cv, &shown, pad, base, size, fg, HAlign::Left);
        p.text(cv, &right, w - pad, base, size, color::STATUS_TEXT, HAlign::Right);
    }
}

fn selection_spans(lay: &ParaLayout, li: usize, para: Pos, a: Pos, b: Pos) -> Vec<(f32, f32)> {
    selection_span(lay, li, para, a, b).map_or_else(Vec::new, |(x0, x1)| lay.lines[li].spans(x0, x1))
}

fn selection_span(lay: &ParaLayout, li: usize, para: Pos, a: Pos, b: Pos) -> Option<(f32, f32)> {
    let line = &lay.lines[li];
    let ls = Pos { offset: line.start, ..para };
    let le = Pos { offset: line.end, ..para };
    if a > le || b < ls {
        return None;
    }
    let x0 = if a > ls { lay.x_of(li, a.offset) } else { line.xs[0] };
    let mut x1 = if b < le { lay.x_of(li, b.offset) } else { *line.xs.last().unwrap() };
    if li + 1 == lay.lines.len() && b > le {
        x1 += line.height * 0.4;
    }
    (x1 > x0).then_some((x0, x1))
}

fn draw_margin_marks(cv: &mut Canvas, page: &Page, left: f32, top: f32, s: f32, scale: f32) {
    let len = 12.0 * scale;
    let t = scale.max(1.0);
    let b = page.body;
    let (x0, y0) = (left + b.x * s, top + b.y * s);
    let (x1, y1) = (left + (b.x + b.w) * s, top + (b.y + b.h) * s);
    for (x, y, dx, dy) in [(x0, y0, -1.0, -1.0), (x1, y0, 1.0, -1.0), (x0, y1, -1.0, 1.0), (x1, y1, 1.0, 1.0)] {
        let (hx0, hx1) = if dx < 0.0 { (x - len, x) } else { (x, x + len) };
        cv.fill(hx0, y, hx1, y + t, color::MARGIN_MARK);
        let (vy0, vy1) = if dy < 0.0 { (y - len, y) } else { (y, y + len) };
        cv.fill(x, vy0, x + t, vy1, color::MARGIN_MARK);
    }
}

fn col_name(col: u16) -> String {
    let mut n = col as u32 + 1;
    let mut s = Vec::new();
    while n > 0 {
        n -= 1;
        s.push(char::from(b'A' + (n % 26) as u8));
        n /= 26;
    }
    s.iter().rev().collect()
}

fn set_lines(sides: &[Option<bool>; 4], bf: &mut BorderFill, inner: Option<Border>, outer: Option<Border>) {
    for (k, side) in sides.iter().enumerate() {
        if let Some(b) = side.and_then(|outside| if outside { outer } else { inner }) {
            *bf.side_mut(k) = b;
        }
    }
}

fn set_fill(sides: &[Option<bool>; 4], bf: &mut BorderFill, fill: Option<Color>) {
    if sides.iter().all(Option::is_some) {
        bf.fill = fill;
    }
}

fn object_label(kind: ObjectKind) -> &'static str {
    match kind {
        ObjectKind::Table => "표",
        ObjectKind::Picture => "그림",
        ObjectKind::Drawing => "그리기 개체",
        ObjectKind::Equation => "수식",
        _ => "개체",
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_preedit_line(cv: &mut Canvas, lay: &ParaLayout, li: usize, from: usize, to: usize, ox: f32, oy: f32, s: f32, scale: f32) {
    let line = &lay.lines[li];
    let (a, b) = (from.max(line.start), to.min(line.end));
    if a < b {
        let (x0, x1) = (lay.x_of(li, a), lay.x_of(li, b));
        let uy = oy + line.height * s + scale;
        cv.fill(ox + x0 * s, uy, ox + x1 * s, uy + (1.5 * scale).max(1.0), color::PREEDIT);
    }
}

fn picture_handles(r: Rect) -> [(f32, f32); 8] {
    let (x0, y0, x1, y1) = (r.x, r.y, r.x + r.w, r.y + r.h);
    let (cx, cy) = ((x0 + x1) * 0.5, (y0 + y1) * 0.5);
    [(x0, y0), (cx, y0), (x1, y0), (x1, cy), (x1, y1), (cx, y1), (x0, y1), (x0, cy)]
}

fn draw_picture_handles(cv: &mut Canvas, r: Rect, (left, top): (f32, f32), s: f32, scale: f32) {
    use crate::widgets::color::{FIELD, PRIMARY};
    let line = scale.max(1.0).round();
    let (x0, y0) = ((left + r.x * s).round(), (top + r.y * s).round());
    let (x1, y1) = ((left + (r.x + r.w) * s).round(), (top + (r.y + r.h) * s).round());
    cv.stroke(x0 - line, y0 - line, x1 + line, y1 + line, line, PRIMARY);
    let k = (3.5 * scale).round();
    for (hx, hy) in picture_handles(r) {
        let (x, y) = ((left + hx * s).round(), (top + hy * s).round());
        cv.fill(x - k, y - k, x + k, y + k, FIELD);
        cv.stroke(x - k, y - k, x + k, y + k, line, PRIMARY);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_drawings(
    cv: &mut Canvas,
    p: &mut Painter,
    doc: &Document,
    cache: &mut ShapeCache,
    page: &Page,
    (left, top): (f32, f32),
    s: f32,
    clip: (f32, f32),
    front: bool,
    bm: BoxMarks,
) {
    let mut order: Vec<&firefly_layout::PlacedDrawing> = page.drawings.iter().filter(|d| d.draw.front == front).collect();
    order.sort_by_key(|d| d.draw.z_order);
    for pd in order {
        let r = pd.rect;
        let (x0, y0) = (left + r.x * s, top + r.y * s);
        if y0 > clip.1 || y0 + r.h * s < clip.0 {
            continue;
        }
        if let Some((px, w, h)) = cache.get(&pd.draw, r.w, r.h, s) {
            let pad = crate::shapes::PAD as f32;
            cv.blit_premul((x0 - pad).round() as i32, (y0 - pad).round() as i32, w as usize, h as usize, px);
        }
        for b in page.boxes.get(pd.boxes.clone()).unwrap_or(&[]) {
            let sel = bm.sel.filter(|(a, _)| a.story == Some(b.story));
            let pre = bm.preedit.filter(|(pc, _)| pc.story == Some(b.story));
            draw_block(cv, p, doc, b, (left, top), s, sel, pre, bm.marks, clip, bm.scale);
        }
    }
}

#[derive(Clone, Copy)]
struct BoxMarks<'a> {
    sel: Option<(Pos, Pos)>,
    preedit: Option<(Pos, usize)>,
    marks: Option<&'a Marks>,
    scale: f32,
}

impl BoxMarks<'_> {
    const NONE: BoxMarks<'static> = BoxMarks { sel: None, preedit: None, marks: None, scale: 1.0 };
}

fn draw_pictures(cv: &mut Canvas, doc: &Document, images: &mut ImageCache, page: &Page, (left, top): (f32, f32), s: f32, clip: (f32, f32)) {
    for pp in &page.pictures {
        let r = pp.rect;
        let (x0, y0, x1, y1) = (left + r.x * s, top + r.y * s, left + (r.x + r.w) * s, top + (r.y + r.h) * s);
        if y0 > clip.1 || y1 < clip.0 {
            continue;
        }
        let (ix, iy) = (x0.round() as i32, y0.round() as i32);
        let (tw, th) = (((x1.round() as i32) - ix).max(1) as usize, ((y1.round() as i32) - iy).max(1) as usize);
        match doc.bin(&pp.pic.bin).and_then(|b| images.get_look(&b.data, pp.pic.clip, tw, th, pp.pic.look)) {
            Some(img) => crate::image::blit(cv, &img, ix + (tw as i32 - img.w as i32) / 2, iy + (th as i32 - img.h as i32) / 2),
            None => {
                cv.fill(x0, y0, x1, y1, color::OBJECT_FILL);
                cv.stroke(x0, y0, x1, y1, 1.0, color::OBJECT_LINE);
            }
        }
    }
}

fn draw_cell_boxes(cv: &mut Canvas, doc: &Document, page: &Page, (left, top): (f32, f32), s: f32, clip: (f32, f32)) {
    for cb in &page.cell_boxes {
        let r = cb.rect;
        let (x0, y0, x1, y1) = (left + r.x * s, top + r.y * s, left + (r.x + r.w) * s, top + (r.y + r.h) * s);
        if y0 > clip.1 || y1 < clip.0 {
            continue;
        }
        let Some(bf) = doc.border_fill(cb.border_fill) else { continue };
        if let Some(c) = bf.fill {
            cv.fill(x0, y0, x1, y1, c.0);
        }
        let sides = [(bf.top, true, y0, x0, x1), (bf.bottom, true, y1, x0, x1), (bf.left, false, x0, y0, y1), (bf.right, false, x1, y0, y1)];
        for (b, horiz, at, a, z) in sides {
            let Some(shape) = b.shape else { continue };
            let t = (b.width as f32 * s).max(1.0);
            draw_border_line(cv, shape, horiz, at, a, z, t, b.color.0);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_border_line(cv: &mut Canvas, shape: LineShape, horiz: bool, at: f32, a: f32, z: f32, t: f32, color: u32) {
    let mut seg = |at: f32, a: f32, z: f32, t: f32| {
        let (p0, p1) = ((at - t / 2.0).round(), (at - t / 2.0).round() + t.round().max(1.0));
        if horiz { cv.fill(a, p0, z, p1, color) } else { cv.fill(p0, a, p1, z, color) }
    };
    match shape {
        LineShape::Dash | LineShape::Dot | LineShape::DashDot | LineShape::DashDotDot | LineShape::LongDash | LineShape::Circle => {
            let (on, off) = match shape {
                LineShape::Dot | LineShape::Circle => (t.max(1.0), t.max(1.0) * 2.0),
                LineShape::LongDash => (t * 8.0 + 4.0, t * 3.0 + 2.0),
                _ => (t * 4.0 + 2.0, t * 2.0 + 2.0),
            };
            let mut p = a;
            while p < z {
                seg(at, p, (p + on).min(z), t);
                p += on + off;
            }
        }
        LineShape::DoubleSlim | LineShape::SlimThick | LineShape::ThickSlim | LineShape::SlimThickSlim => {
            let t = t.max(3.0);
            let w = (t / 3.0).max(1.0);
            seg(at - t / 2.0 + w / 2.0, a, z, w);
            seg(at + t / 2.0 - w / 2.0, a, z, w);
        }
        _ => seg(at, a, z, t),
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_block(
    cv: &mut Canvas,
    p: &mut Painter,
    doc: &Document,
    b: &Block,
    (left, top): (f32, f32),
    s: f32,
    sel: Option<(Pos, Pos)>,
    preedit: Option<(Pos, usize)>,
    marks: Option<&Marks>,
    clip: (f32, f32),
    scale: f32,
) {
    let sl = &b.layout;
    let paras = &doc.story(b.story).paras;
    let ox = left + b.x * s;
    let saved = cv.clip_box();
    if let Some(c) = b.clip {
        cv.narrow_clip(
            (left + c.x * s).floor() as i32,
            (top + c.y * s).floor() as i32,
            (left + (c.x + c.w) * s).ceil() as i32,
            (top + (c.y + c.h) * s).ceil() as i32,
        );
    }
    for (i, lay) in sl.paras.iter().enumerate() {
        let Some(para) = paras.get(i) else { break };
        for li in 0..lay.lines.len() {
            let line = &lay.lines[li];
            let oy = top + (b.y + sl.line_y(i, li)) * s;
            if oy > clip.1 || oy + line.advance * s < clip.0 {
                continue;
            }
            if let Some(m) = marks {
                let base = Pos::in_story(b.story, i, 0);
                for &(a, z) in m.in_para(Some(b.story), 0, i) {
                    let (a, z) = (Pos { offset: a, ..base }, Pos { offset: z, ..base });
                    for (x0, x1) in selection_spans(lay, li, base, a, z) {
                        cv.fill_alpha(ox + x0 * s, oy, ox + x1 * s, oy + line.advance * s, color::FOUND, 120);
                    }
                }
            }
            if let Some((a, z)) = sel {
                for (x0, x1) in selection_spans(lay, li, Pos::in_story(b.story, i, 0), a, z) {
                    cv.fill_alpha(ox + x0 * s, oy, ox + x1 * s, oy + line.advance * s, color::SELECTION, 60);
                }
            }
            draw_line(cv, p, doc, para, lay, li, ox, oy, s);
            if let Some((pc, pend)) = preedit.filter(|(pc, _)| pc.para == i) {
                draw_preedit_line(cv, lay, li, pc.offset, pend, ox, oy, s, scale);
            }
        }
    }
    cv.restore_clip(saved);
}

#[allow(clippy::too_many_arguments)]
fn put_glyph(
    cv: &mut Canvas,
    p: &mut Painter,
    font: firefly_layout::Resolved,
    glyph: u16,
    size: f32,
    scale_x: f32,
    x: f32,
    y: f32,
    color: u32,
    text: &str,
) {
    if p.glyphs.capture.is_some() && crate::pdf::can_embed(p.fonts.face(font.id)) {
        let clip = cv.clip_box();
        if let Some(out) = p.glyphs.capture.as_mut() {
            out.push(crate::glyphs::CapturedGlyph { font, glyph, size_px: size, scale_x, x, y, color, text: text.to_string(), clip });
        }
        return;
    }
    if let Some((ix, img)) = p.glyphs.get(p.fonts, font, glyph, size, scale_x, x) {
        let top = y.round() as i32 + img.top;
        cv.blit_mask(ix + img.left, top, img.w, img.h, &img.alpha, color);
    }
}

pub(crate) fn draw_equation(cv: &mut Canvas, p: &mut Painter, eq: &firefly_model::Equation, x: f32, base_y: f32, s: f32) {
    let key = (eq.script.clone(), eq.font_size);
    let lay = match p.glyphs.equations.get(&key) {
        Some(l) => l.clone(),
        None => {
            let l = std::rc::Rc::new(firefly_layout::layout_equation(p.fonts, &eq.script, eq.font_size as f32));
            if p.glyphs.equations.len() > 2000 {
                p.glyphs.equations.clear();
            }
            p.glyphs.equations.insert(key, l.clone());
            l
        }
    };
    let fit = |want: i32, have: f32| if want > 0 && have > 1.0 { (want as f32 / have).clamp(0.6, 1.6) } else { 1.0 };
    let (sx, sy) = (fit(eq.width, lay.width) * s, fit(eq.height, lay.height()) * s);
    let color = eq.color.0;
    let mut paths: Vec<(&firefly_layout::EqItem, bool)> = Vec::new();
    for item in &lay.items {
        match item {
            firefly_layout::EqItem::Glyph { font, id, x: gx, y: gy, size, text } => {
                put_glyph(cv, p, *font, *id, size * sy, sx / sy, x + gx * sx, base_y + gy * sy, color, text);
            }
            firefly_layout::EqItem::Rect { x0, y0, x1, y1 } => {
                let (mut a, mut b) = (base_y + y0 * sy, base_y + y1 * sy);
                if b - a < 1.0 {
                    let m = (a + b) / 2.0;
                    (a, b) = (m - 0.5, m + 0.5);
                }
                cv.fill(x + x0 * sx, a, x + x1 * sx, b, color);
            }
            firefly_layout::EqItem::Line { .. } => paths.push((item, false)),
            firefly_layout::EqItem::Fill { .. } => paths.push((item, true)),
        }
    }
    if paths.is_empty() {
        return;
    }
    let to_px = |(px, py): (f32, f32)| (x + px * sx, base_y + py * sy);
    let (mut l, mut t, mut r, mut b) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (item, _) in &paths {
        let pts = match item {
            firefly_layout::EqItem::Line { pts, .. } | firefly_layout::EqItem::Fill { pts } => pts,
            _ => continue,
        };
        for &pt in pts {
            let (px, py) = to_px(pt);
            (l, t, r, b) = (l.min(px), t.min(py), r.max(px), b.max(py));
        }
    }
    let pad = 3.0 + 0.1 * eq.font_size as f32 * s;
    let (ox, oy) = ((l - pad).floor(), (t - pad).floor());
    let (w, h) = (((r + pad).ceil() - ox) as u32, ((b + pad).ceil() - oy) as u32);
    if w == 0 || h == 0 || w > 8000 || h > 8000 {
        return;
    }
    let Some(mut pm) = tiny_skia::Pixmap::new(w, h) else { return };
    let mut paint = tiny_skia::Paint::default();
    paint.set_color_rgba8(0, 0, 0, 255);
    paint.anti_alias = true;
    for (item, fill) in &paths {
        let (pts, width) = match item {
            firefly_layout::EqItem::Line { pts, width } => (pts, *width),
            firefly_layout::EqItem::Fill { pts } => (pts, 0.0),
            _ => continue,
        };
        let mut pb = tiny_skia::PathBuilder::new();
        for (k, &pt) in pts.iter().enumerate() {
            let (px, py) = to_px(pt);
            let (px, py) = (px - ox, py - oy);
            if k == 0 { pb.move_to(px, py) } else { pb.line_to(px, py) }
        }
        if *fill {
            pb.close();
        }
        let Some(path) = pb.finish() else { continue };
        if *fill {
            pm.fill_path(&path, &paint, tiny_skia::FillRule::Winding, tiny_skia::Transform::identity(), None);
        } else {
            let st = tiny_skia::Stroke {
                width: (width * sy).max(0.9),
                line_join: tiny_skia::LineJoin::Round,
                ..Default::default()
            };
            pm.stroke_path(&path, &paint, &st, tiny_skia::Transform::identity(), None);
        }
    }
    let alpha: Vec<u8> = pm.data().chunks_exact(4).map(|c| c[3]).collect();
    cv.blit_mask(ox as i32, oy as i32, w as usize, h as usize, &alpha, color);
}

#[allow(clippy::too_many_arguments)]
fn draw_line(
    cv: &mut Canvas,
    p: &mut Painter,
    doc: &Document,
    para: &Paragraph,
    lay: &ParaLayout,
    li: usize,
    ox: f32,
    oy: f32,
    s: f32,
) {
    let line = &lay.lines[li];
    let base_y = oy + line.baseline * s;
    if let Some(head) = lay.head.as_ref().filter(|_| li == 0) {
        for (j, c) in head.clusters.iter().enumerate() {
            let it = &head.items[c.item];
            let cs = doc.char_shape(it.shape);
            let x = ox + head.xs[j] * s;
            let size = it.size * s;
            let y = base_y - it.rise * s;
            let text = head.text.get(c.start..c.end).unwrap_or("");
            for (k, g) in head.glyphs[c.glyphs.clone()].iter().enumerate() {
                let shown = if k == 0 { text } else { "" };
                put_glyph(cv, p, it.font, g.id, size, it.scale_x, x + g.x * s, y - g.y * s, cs.text_color.0, shown);
            }
        }
    }
    for (j, ci) in line.clusters.clone().enumerate() {
        let c = &lay.clusters[ci];
        let it = &lay.items[c.item];
        let (x, x_end) = (ox + line.xs[j] * s, ox + line.cluster_right(j) * s);
        if it.kind == ItemKind::Object {
            let boxed = it.object.is_some_and(|o| para.objects().get(o.index).is_some_and(|x| x.placement().is_some()));
            let eq = it.object.and_then(|o| para.objects().get(o.index)).and_then(|o| o.equation.as_deref());
            if let Some(eq) = eq {
                draw_equation(cv, p, eq, x + eq.out_margin.left as f32 * s, base_y, s);
                continue;
            }
            if let Some(ob) = it.object.filter(|o| o.width > 0.0 && o.height > 0.0 && !boxed) {
                let top = base_y - ob.height * 0.85 * s;
                let bot = top + ob.height * s;
                cv.fill(x + 1.0, top + 1.0, x_end - 1.0, bot - 1.0, color::OBJECT_FILL);
                cv.stroke(x + 1.0, top + 1.0, x_end - 1.0, bot - 1.0, 1.0, color::OBJECT_LINE);
                let kind = para.objects().get(ob.index).map_or(ObjectKind::Control, |o| o.kind);
                let fs = (1000.0 * s).clamp(9.0, 15.0).round();
                if bot - top > fs * 1.6 && x_end - x > fs * 3.0 {
                    let label = format!("{} (다음 단계에서 지원)", object_label(kind));
                    let shown = p.fit(&label, fs, x_end - x - fs);
                    let mid = ((top + bot) * 0.5 + fs * 0.36).round();
                    p.text(cv, &shown, (x + x_end) * 0.5, mid, fs, color::OBJECT_TEXT, HAlign::Center);
                }
            }
            continue;
        }
        if !matches!(it.kind, ItemKind::Text | ItemKind::Label) {
            continue;
        }
        let cs = doc.char_shape(it.shape);
        let y = base_y - it.rise * s;
        if let Some(shade) = cs.shade_color {
            cv.fill(x, oy, x_end, oy + line.height * s, shade.0);
        }
        let size = it.size * s;
        if cs.shadow.kind != ShadowKind::None {
            let (dx, dy) = (size * cs.shadow.x as f32 / 100.0, size * cs.shadow.y as f32 / 100.0);
            for g in &lay.glyphs[c.glyphs.clone()] {
                put_glyph(cv, p, it.font, g.id, size, it.scale_x, x + g.x * s + dx, y - g.y * s + dy, cs.shadow.color.0, "");
            }
        }
        let text = match &it.label {
            Some(l) => l.as_str(),
            None => para.text().get(c.start..c.end).unwrap_or(""),
        };
        for (k, g) in lay.glyphs[c.glyphs.clone()].iter().enumerate() {
            let shown = if k == 0 { text } else { "" };
            put_glyph(cv, p, it.font, g.id, size, it.scale_x, x + g.x * s, y - g.y * s, cs.text_color.0, shown);
        }
        let thick = (size * 0.06).max(1.0);
        if let Some(u) = cs.underline {
            let uy = match u.pos {
                UnderlinePos::Bottom => y + size * 0.12,
                UnderlinePos::Center => y - size * 0.3,
                UnderlinePos::Top => y - size * 0.88,
            };
            cv.fill(x, uy, x_end, uy + thick, u.color.0);
        }
        if let Some(st) = cs.strikeout {
            let sy = y - size * 0.3;
            cv.fill(x, sy, x_end, sy + thick, st.color.0);
        }
    }
    for l in &line.leaders {
        let it = &lay.items[l.item];
        let size = it.size * s;
        let color = doc.char_shape(it.shape).text_color.0;
        let y = (base_y - size * 0.12).round();
        let (a, z) = (ox + l.x0 * s + size * 0.2, ox + l.x1 * s - size * 0.2);
        if z > a {
            draw_border_line(cv, l.shape, true, y, a, z, (size * 0.07).max(1.0), color);
        }
    }
}

#[cfg(test)]
mod tests {
    use firefly_layout::FontSystem;
    use firefly_model::Document;

    use super::*;

    #[test]
    fn odd_and_even_headers_with_page_number_codes() {
        let mut ui = Ui::new(Document::new(), FontSystem::new());
        ui.set_viewport(900, 600, 1.0);
        ui.type_text(&vec!["가나다라마바사 아자차카타파하"; 120].join("\n"));
        ui.edit_header_footer_side(false, PageSide::Odd);
        ui.type_text("홀수 ");
        ui.insert_num_code(firefly_model::NumKind::Page);
        ui.escape();
        ui.edit_header_footer_side(false, PageSide::Even);
        ui.type_text("짝수 ");
        ui.insert_num_code(firefly_model::NumKind::Page);
        ui.escape();
        ui.ensure_layout();
        assert!(ui.layout.pages.len() >= 3);
        let header_text = |i: usize| {
            let b = ui.layout.pages[i].header.as_ref().expect("머리말");
            ui.editor.doc.story(b.story).paras[0].text().replace(firefly_model::OBJECT_CHAR, "#")
        };
        assert_eq!(header_text(0), "홀수 #");
        assert_eq!(header_text(1), "짝수 #");
        assert_eq!(header_text(2), "홀수 #");
        let label = |i: usize| {
            let b = ui.layout.pages[i].header.as_ref().unwrap();
            b.layout.paras[0].items.iter().find_map(|it| it.label.clone())
        };
        assert_eq!(label(0).as_deref(), Some("1"));
        assert_eq!(label(1).as_deref(), Some("2"));
        let st = ui.panel_state();
        assert_eq!(st.header_sides, [false, true, true]);
    }

    #[test]
    fn caret_stands_after_the_composing_syllable() {
        let mut ui = Ui::new(Document::new(), FontSystem::new());
        ui.set_viewport(900, 600, 1.0);
        ui.type_text("무야");
        let before = ui.caret_screen_rect().0;
        ui.set_preedit("호".into(), Some((0, 0)));
        let composing = ui.caret_screen_rect().0;
        ui.take_preedit();
        ui.type_text("호");
        let committed = ui.caret_screen_rect().0;
        assert!(composing > before + 1.0, "조합 중 커서 {composing}가 조합 글자 앞 {before}에 있다");
        assert!((composing - committed).abs() < 0.5, "조합 중 {composing}, 확정 뒤 {committed}");
        assert_eq!(caret_in_preedit(6, Some((0, 3))), 3);
        assert_eq!(caret_in_preedit(6, Some((3, 3))), 3);
        assert_eq!(caret_in_preedit(6, Some((0, 0))), 6);
        assert_eq!(caret_in_preedit(6, None), 6);
        assert_eq!(caret_in_preedit(3, Some((0, 9))), 3);
    }
}

const SIDE_OF: [PageSide; 3] = [PageSide::Both, PageSide::Odd, PageSide::Even];

fn side_index(s: PageSide) -> usize {
    match s {
        PageSide::Both => 0,
        PageSide::Odd => 1,
        PageSide::Even => 2,
    }
}
