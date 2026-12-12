use std::sync::Arc;

use firefly_layout::{Page, PlacedDrawing, Rect};
use firefly_model::{
    Arrow, Color, Drawing, Fill, LineShape, Margins, OBJECT_CHAR, Object, Paragraph, Picture, Placement, Pos, RelTo, Selection,
    ShapeKind, ShapeText, Stroke, StoryId, Wrap,
};

use super::Ui;
use crate::widgets::PopupKind;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Frame {
    Pic(Picture),
    Draw(Drawing),
}

impl Frame {
    pub(super) fn of(o: &Object) -> Option<Frame> {
        o.picture.as_deref().cloned().map(Frame::Pic).or_else(|| o.drawing.as_deref().cloned().map(Frame::Draw))
    }

    pub(super) fn place(&self) -> &Placement {
        match self {
            Frame::Pic(p) => &p.place,
            Frame::Draw(d) => &d.place,
        }
    }

    pub(super) fn place_mut(&mut self) -> &mut Placement {
        match self {
            Frame::Pic(p) => &mut p.place,
            Frame::Draw(d) => &mut d.place,
        }
    }

    pub(super) fn set_size(&mut self, w: i32, h: i32) {
        match self {
            Frame::Pic(p) => (p.width, p.height) = (w, h),
            Frame::Draw(d) => *d = d.resized(w, h),
        }
    }

    pub(super) fn keeps_ratio(&self) -> bool {
        matches!(self, Frame::Pic(_))
    }

    pub(super) fn object(&self, old: &Object) -> Object {
        match self {
            Frame::Pic(p) => old.with_picture(p.clone()),
            Frame::Draw(d) => old.with_drawing(d.clone()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DrawOp {
    LineColor,
    FillColor,
    NoFill,
    LineThin,
    LineThick,
    LineDash,
    NoLine,
    ArrowEnd,
    ArrowBoth,
    ArrowNone,
    AddText,
    AsChar,
    InFront,
    Behind,
    TopBottom,
    Square,
    Flow,
    ToFront,
    ToBack,
    Delete,
    SetLineColor(Color),
    SetFillColor(Color),
    Nudge(i32, i32),
    Turn(firefly_model::Turn),
    Shadow,
    Group,
    Ungroup,
}

impl DrawOp {
    pub const MENU: [(DrawOp, &'static str); 27] = [
        (DrawOp::LineColor, "선 색 ▸"),
        (DrawOp::FillColor, "채우기 색 ▸"),
        (DrawOp::NoFill, "채우기 없음"),
        (DrawOp::LineThin, "선: 가는 실선 (0.12mm)"),
        (DrawOp::LineThick, "선: 굵은 실선 (0.5mm)"),
        (DrawOp::LineDash, "선: 점선"),
        (DrawOp::NoLine, "선 없음"),
        (DrawOp::ArrowEnd, "화살표: 끝에"),
        (DrawOp::ArrowBoth, "화살표: 양쪽에"),
        (DrawOp::ArrowNone, "화살표 없음"),
        (DrawOp::AddText, "글 넣기 (글상자로)"),
        (DrawOp::AsChar, "글자처럼 취급 켜기/끄기"),
        (DrawOp::InFront, "배치: 글 앞으로"),
        (DrawOp::Behind, "배치: 글 뒤로"),
        (DrawOp::TopBottom, "배치: 자리 차지 (위아래)"),
        (DrawOp::Square, "배치: 어울림 (글이 옆으로)"),
        (DrawOp::Flow, "어울림 글 자리: 양쪽 → 왼쪽만 → 오른쪽만 → 넓은 쪽만"),
        (DrawOp::ToFront, "맨 앞으로"),
        (DrawOp::ToBack, "맨 뒤로"),
        (DrawOp::Turn(firefly_model::Turn::Right), "오른쪽으로 90° 돌리기"),
        (DrawOp::Turn(firefly_model::Turn::Left), "왼쪽으로 90° 돌리기"),
        (DrawOp::Turn(firefly_model::Turn::FlipH), "좌우 뒤집기"),
        (DrawOp::Turn(firefly_model::Turn::FlipV), "상하 뒤집기"),
        (DrawOp::Shadow, "그림자 켜기/끄기"),
        (DrawOp::Group, "묶기 (Shift+누르기로 함께 고른 도형)"),
        (DrawOp::Ungroup, "묶음 풀기"),
        (DrawOp::Delete, "도형 지우기"),
    ];
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Rubber {
    pub page: usize,
    pub start: (f32, f32),
    pub end: (f32, f32),
}

#[derive(Clone, Debug)]
pub(super) struct DrawingClip {
    drawing: Drawing,
    texts: Vec<Vec<Paragraph>>,
}

const HIT_PX: f32 = 4.0;

impl Ui {
    pub(super) fn selected_frame(&self) -> Option<(Pos, Frame)> {
        let (a, b) = self.editor.selection().ordered();
        let n = OBJECT_CHAR.len_utf8();
        if (a.story, a.section, a.para) != (b.story, b.section, b.para) || b.offset != a.offset + n {
            return None;
        }
        Some((a, Frame::of(self.editor.para_at(a).object_at(a.offset)?)?))
    }

    pub fn selected_drawing(&self) -> Option<(Pos, Drawing)> {
        match self.selected_frame()? {
            (at, Frame::Draw(d)) => Some((at, d)),
            _ => None,
        }
    }

    pub(super) fn frame_rect(&self, at: Pos) -> Option<(usize, Rect)> {
        let ptr = Arc::as_ptr(self.editor.para_at(at).object_at(at.offset)?) as usize;
        self.layout.pages.iter().enumerate().find_map(|(pi, p)| {
            p.pictures
                .iter()
                .find(|pp| pp.pic.obj == ptr)
                .map(|pp| pp.rect)
                .or_else(|| p.drawings.iter().find(|pd| pd.draw.obj == ptr).map(|pd| pd.rect))
                .map(|r| (pi, r))
        })
    }

    pub(super) fn drawing_hit<'p>(&self, page: &'p Page, px: f32, py: f32) -> Option<&'p PlacedDrawing> {
        let tol = HIT_PX * self.scale / self.hu();
        let mut order: Vec<&PlacedDrawing> = page.drawings.iter().collect();
        order.sort_by_key(|d| (d.draw.front, d.draw.z_order));
        order.into_iter().rev().find(|pd| {
            let (x, y) = (px - pd.rect.x, py - pd.rect.y);
            let behind = self
                .editor
                .object_pos(pd.draw.obj)
                .and_then(|at| self.editor.drawing_at(at).map(|d| d.place.wrap == Wrap::Behind && !d.place.inline))
                .unwrap_or(false);
            pd.draw.shapes.iter().any(|s| s.hit((x, y), tol, !behind))
        })
    }

    pub(super) fn in_text_area(page: &Page, pd: &PlacedDrawing, px: f32, py: f32) -> bool {
        page.boxes.get(pd.boxes.clone()).unwrap_or(&[]).iter().any(|b| b.cell.is_some_and(|r| r.contains(px, py)))
    }

    fn change_drawing(&mut self, f: impl Fn(&mut Drawing)) {
        if self.multi.len() > 1 {
            let ps = self.multi.clone();
            self.editor.seal();
            self.editor.group(|ed| {
                for p in &ps {
                    let Some(mut d) = ed.drawing_at(*p).cloned() else { continue };
                    let before = d.clone();
                    f(&mut d);
                    if d != before {
                        if let Some(obj) = ed.para_at(*p).object_at(p.offset).map(|o| o.with_drawing(d)) {
                            ed.replace_object(*p, Arc::new(obj));
                        }
                    }
                }
            });
            self.editor.seal();
            self.after_edit();
            self.multi = ps;
            return;
        }
        let Some((at, mut d)) = self.selected_drawing() else {
            self.message = Some(("도형을 먼저 누르세요".into(), true));
            return;
        };
        let before = d.clone();
        f(&mut d);
        if d == before {
            return;
        }
        let Some(obj) = self.editor.para_at(at).object_at(at.offset).map(|o| o.with_drawing(d)) else { return };
        self.editor.seal();
        self.editor.replace_object(at, Arc::new(obj));
        self.editor.seal();
        self.select_object(at);
        self.after_edit();
    }

    pub(super) fn select_object(&mut self, at: Pos) {
        let n = OBJECT_CHAR.len_utf8();
        self.editor.set_selection(Selection { anchor: at, focus: Pos { offset: at.offset + n, ..at } });
        self.cell_sel = None;
        self.goal_x = None;
        self.dirty = true;
    }

    pub fn drawing_op(&mut self, op: DrawOp) {
        if op == DrawOp::Group {
            self.group_drawings();
            return;
        }
        if op == DrawOp::Delete && self.multi.len() > 1 {
            self.delete_multi();
            return;
        }
        let Some((at, d)) = self.selected_drawing() else {
            self.message = Some(("도형을 먼저 누르세요".into(), true));
            return;
        };
        let stroke_of = |d: &Drawing| d.shapes.iter().find_map(|s| s.stroke).unwrap_or(Stroke::plain(Color::BLACK, 33.0, LineShape::Solid));
        match op {
            DrawOp::LineColor => self.open_popup(PopupKind::LineColors),
            DrawOp::FillColor => self.open_popup(PopupKind::FillColors),
            DrawOp::SetLineColor(c) => {
                let base = stroke_of(&d);
                self.change_drawing(|d| d.for_each_shape(|s| s.stroke = Some(Stroke { color: c, ..s.stroke.unwrap_or(base) })));
            }
            DrawOp::SetFillColor(c) => self.change_drawing(|d| {
                d.for_each_shape(|s| {
                    if s.geom.is_closed() {
                        s.fill = Fill::Solid(c);
                    }
                })
            }),
            DrawOp::NoFill => self.change_drawing(|d| d.for_each_shape(|s| s.fill = Fill::None)),
            DrawOp::LineThin | DrawOp::LineThick | DrawOp::LineDash => {
                let (width, shape) = match op {
                    DrawOp::LineThin => (33.0, LineShape::Solid),
                    DrawOp::LineThick => (142.0, LineShape::Solid),
                    _ => (stroke_of(&d).width, LineShape::Dot),
                };
                let base = stroke_of(&d);
                self.change_drawing(|d| d.for_each_shape(|s| s.stroke = Some(Stroke { width, shape, ..s.stroke.unwrap_or(base) })));
            }
            DrawOp::NoLine => self.change_drawing(|d| d.for_each_shape(|s| s.stroke = None)),
            DrawOp::ArrowEnd | DrawOp::ArrowBoth | DrawOp::ArrowNone => {
                let head = if op == DrawOp::ArrowBoth { Arrow::ARROW } else { Arrow::NONE };
                let tail = if op == DrawOp::ArrowNone { Arrow::NONE } else { Arrow::ARROW };
                let base = stroke_of(&d);
                self.change_drawing(|d| {
                    d.for_each_shape(|s| {
                        if !s.geom.is_closed() {
                            s.stroke = Some(Stroke { head, tail, ..s.stroke.unwrap_or(base) });
                        }
                    })
                });
            }
            DrawOp::AddText => {
                if d.shapes.iter().any(|s| s.text.is_some()) {
                    self.enter_text_box(at);
                    return;
                }
                let Some(k) = d.shapes.iter().position(|s| s.geom.is_closed()) else {
                    self.message = Some(("선에는 글을 넣을 수 없습니다".into(), true));
                    return;
                };
                let p = self.editor.para_at(at);
                let para = Paragraph::new(p.shape_before(at.offset), p.para_shape, p.style);
                let story = self.editor.new_story(vec![para]);
                self.change_drawing(|d| d.shapes[k].text = Some(ShapeText::new(story)));
                self.enter_text_box(at);
            }
            DrawOp::AsChar => {
                let here = self.frame_rect(at).map(|(_, r)| r);
                self.change_drawing(|d| {
                    d.place.inline = !d.place.inline;
                    if !d.place.inline {
                        d.place.wrap = Wrap::TopAndBottom;
                        float_in_place(&mut d.place, here, d.out_margin);
                    }
                })
            }
            DrawOp::InFront | DrawOp::Behind | DrawOp::TopBottom | DrawOp::Square => {
                let wrap = match op {
                    DrawOp::InFront => Wrap::InFront,
                    DrawOp::Behind => Wrap::Behind,
                    DrawOp::TopBottom => Wrap::TopAndBottom,
                    _ => Wrap::Square,
                };
                let here = self.frame_rect(at).map(|(_, r)| r);
                self.change_drawing(|d| {
                    if d.place.inline {
                        d.place.inline = false;
                        float_in_place(&mut d.place, here, d.out_margin);
                    }
                    d.place.wrap = wrap;
                    if wrap == Wrap::Square && d.out_margin == Margins::default() {
                        d.out_margin = Margins::all(283);
                    }
                });
            }
            DrawOp::Flow => {
                let first = self.multi.first().copied().or_else(|| self.selected_drawing().map(|(p, _)| p));
                let Some(cur) = first.and_then(|p| self.editor.drawing_at(p)).map(|d| d.place.flow) else { return };
                let next = cur.next();
                self.change_drawing(|d| d.place.flow = next);
                self.message = Some((format!("글 자리: {}", next.label()), false));
            }
            DrawOp::ToFront | DrawOp::ToBack => {
                let zs: Vec<i32> = self.all_drawing_z();
                let z = if op == DrawOp::ToFront { zs.iter().max().map_or(0, |z| z + 1) } else { zs.iter().min().map_or(0, |z| z - 1) };
                self.change_drawing(|d| d.place.z_order = z);
            }
            DrawOp::Turn(t) => self.change_drawing(|d| d.turn(t)),
            DrawOp::Shadow => self.change_drawing(|d| {
                d.shadow = match d.shadow {
                    Some(_) => None,
                    None => Some(firefly_model::DrawShadow { color: Color(0x00B2_B2B2), dx: 283.0, dy: 283.0 }),
                }
            }),
            DrawOp::Nudge(dx, dy) => self.change_drawing(|d| {
                let pl = &mut d.place;
                if !pl.inline {
                    pl.horz_offset += if pl.horz_align == firefly_model::Side::End { -dx } else { dx };
                    pl.vert_offset += if pl.vert_align == firefly_model::Side::End { -dy } else { dy };
                }
            }),
            DrawOp::Ungroup => self.ungroup_drawing(at, d),
            DrawOp::Group => {}
            DrawOp::Delete => {
                self.editor.remove_object_at(at);
                self.editor.set_selection(Selection::caret(at));
                self.after_edit();
            }
        }
    }

    pub fn toggle_multi_at(&mut self, x: f32, y: f32) -> bool {
        let Some(at) = self.picture_at(x, y) else { return false };
        let floating = |ui: &Ui, p: Pos| ui.editor.drawing_at(p).is_some_and(|d| !d.place.inline);
        if !floating(self, at) {
            return false;
        }
        if self.multi.is_empty() {
            if let Some((cur, _)) = self.selected_drawing().filter(|(p, _)| floating(self, *p)) {
                self.multi.push(cur);
            }
        }
        match self.multi.iter().position(|p| *p == at) {
            Some(k) => {
                self.multi.remove(k);
            }
            None => self.multi.push(at),
        }
        if let Some(&last) = self.multi.last() {
            self.select_object(last);
        }
        self.dirty = true;
        true
    }

    pub(super) fn prune_multi(&mut self) {
        if self.multi.iter().any(|p| self.editor.drawing_at(*p).is_none()) {
            self.multi.clear();
        }
    }

    pub(super) fn multi_ptrs(&self) -> Vec<usize> {
        if self.multi.len() < 2 {
            return Vec::new();
        }
        self.multi.iter().filter_map(|p| self.editor.para_at(*p).object_at(p.offset).map(|o| Arc::as_ptr(o) as usize)).collect()
    }

    pub(super) fn vertex_handles(&self) -> Option<(usize, Vec<(f32, f32)>)> {
        if self.multi.len() > 1 {
            return None;
        }
        let (at, d) = self.selected_drawing()?;
        let [s] = d.shapes.as_slice() else { return None };
        let v = s.geom.vertices();
        if v.is_empty() {
            return None;
        }
        let (page, r) = self.frame_rect(at)?;
        Some((page, v.iter().map(|&(x, y)| (r.x + x, r.y + y)).collect()))
    }

    fn delete_multi(&mut self) {
        let mut ps = std::mem::take(&mut self.multi);
        ps.sort_by_key(|p| std::cmp::Reverse((p.story.map(|s| s.0), p.section, p.para, p.offset)));
        let first = *ps.last().unwrap_or(&self.editor.caret());
        self.editor.seal();
        self.editor.group(|ed| {
            for p in &ps {
                ed.remove_object_at(*p);
            }
        });
        self.editor.seal();
        self.editor.set_selection(Selection::caret(first));
        self.after_edit();
    }

    fn group_drawings(&mut self) {
        self.ensure_layout();
        if self.multi.len() < 2 {
            self.message = Some(("묶을 도형을 Shift를 누른 채 둘 이상 누르세요".into(), true));
            return;
        }
        let mut parts = Vec::new();
        let mut page = None;
        for p in &self.multi {
            let (Some(d), Some((pg, r))) = (self.editor.drawing_at(*p).cloned(), self.frame_rect(*p)) else { return };
            if *page.get_or_insert(pg) != pg {
                self.message = Some(("한 쪽 안의 도형만 묶을 수 있습니다".into(), true));
                return;
            }
            parts.push((d, (r.x, r.y)));
        }
        let Some((g, at)) = Drawing::group(&parts) else { return };
        let page = page.unwrap_or(0);
        let mut ps = std::mem::take(&mut self.multi);
        ps.sort_by_key(|p| std::cmp::Reverse((p.story.map(|s| s.0), p.section, p.para, p.offset)));
        self.editor.seal();
        let start = self.editor.undo_len();
        for p in &ps {
            self.editor.remove_object_at(*p);
        }
        self.after_edit();
        self.ensure_layout();
        let (anchor, _) = self.body_hit(page, at.0, at.1);
        self.editor.insert_object_at(anchor, Arc::new(Object::new_drawing(g)));
        self.editor.merge_undo_from(start);
        self.editor.seal();
        self.after_edit();
        self.select_object(anchor);
    }

    fn ungroup_drawing(&mut self, at: Pos, d: Drawing) {
        if d.shapes.len() < 2 {
            self.message = Some(("묶음이 아닙니다".into(), true));
            return;
        }
        let Some((_, r)) = self.frame_rect(at) else { return };
        self.editor.seal();
        self.editor.group(|ed| {
            ed.remove_object_at(at);
            for (mut part, (x, y)) in d.ungroup().into_iter().rev() {
                let pl = &mut part.place;
                pl.inline = false;
                (pl.horz_rel, pl.vert_rel) = (RelTo::Paper, RelTo::Paper);
                (pl.horz_align, pl.vert_align) = (firefly_model::Side::Start, firefly_model::Side::Start);
                (pl.horz_offset, pl.vert_offset) = ((r.x + x).round() as i32, (r.y + y).round() as i32);
                ed.insert_object_at(at, Arc::new(Object::new_drawing(part)));
            }
        });
        self.editor.seal();
        self.after_edit();
        let n = OBJECT_CHAR.len_utf8();
        self.multi = (0..d.shapes.len()).map(|k| Pos { offset: at.offset + k * n, ..at }).collect();
        self.select_object(at);
    }

    fn all_drawing_z(&self) -> Vec<i32> {
        let doc = &self.editor.doc;
        doc.sections
            .iter()
            .flat_map(|s| &s.paras)
            .chain(doc.stories.iter().flat_map(|s| &s.paras))
            .flat_map(|p| p.objects())
            .filter_map(|o| o.drawing.as_ref().map(|d| d.place.z_order))
            .collect()
    }

    pub fn enter_text_box(&mut self, at: Pos) {
        let Some(id) = self.editor.drawing_at(at).and_then(|d| d.stories().next()) else { return };
        self.ensure_layout();
        let end = self.editor.flow_end(Pos::in_story(id, 0, 0));
        self.story_return = None;
        if let Some((pi, _)) = self.layout.story_blocks(id).next() {
            self.story_page = pi;
        }
        self.editor.set_selection(Selection::caret(end));
        self.goal_x = None;
        self.caret_on = true;
        self.dirty = true;
    }

    pub(super) fn click_into_text_box(&mut self, page: usize, (px, py): (f32, f32)) -> bool {
        self.ensure_layout();
        let Some(pg) = self.layout.pages.get(page) else { return false };
        let Some(b) = pg.boxes.iter().rev().find(|b| b.cell.is_some_and(|r| r.contains(px, py))) else { return false };
        let (p, up) = Self::story_hit(b, px, py);
        self.story_page = page;
        self.story_return = None;
        self.editor.set_selection(Selection::caret(p));
        self.upstream = up;
        self.goal_x = None;
        self.caret_on = true;
        self.dirty = true;
        true
    }

    pub(super) fn redirect_typing(&mut self) {
        let Some((at, d)) = self.selected_drawing() else { return };
        if d.shapes.iter().any(|s| s.text.is_some()) {
            self.enter_text_box(at);
        } else if d.shapes.iter().any(|s| s.geom.is_closed()) {
            self.drawing_op(DrawOp::AddText);
        } else {
            let n = OBJECT_CHAR.len_utf8();
            self.editor.set_selection(Selection::caret(Pos { offset: at.offset + n, ..at }));
        }
    }

    pub fn select_first_drawing(&mut self) {
        let doc = &self.editor.doc;
        let found = doc.sections.iter().enumerate().find_map(|(si, s)| {
            s.paras.iter().enumerate().find_map(|(pi, p)| {
                p.objects_with_offsets().find(|(_, o)| o.drawing.is_some()).map(|(off, _)| Pos::new(si, pi, off))
            })
        });
        if let Some(at) = found {
            self.select_object(at);
        }
    }

    pub(super) fn text_box_owner(&self) -> Option<Pos> {
        self.editor.caret().story.and_then(|id| self.editor.drawing_owner(id)).map(|(at, _)| at)
    }

    pub fn start_shape_tool(&mut self, kind: ShapeKind) {
        self.popup = None;
        self.shape_tool = Some(kind);
        self.rubber = None;
        self.message = Some(("쪽 위를 끌어서 도형을 그리세요 (Esc: 그만두기)".into(), false));
    }

    pub fn shape_tool_active(&self) -> bool {
        self.shape_tool.is_some()
    }

    pub fn cancel_shape_tool(&mut self) {
        self.shape_tool = None;
        self.rubber = None;
        self.message = None;
        self.dirty = true;
    }

    pub fn begin_shape_draw(&mut self, x: f32, y: f32) {
        if self.shape_tool.is_none() || !self.in_document_area(y) {
            return;
        }
        let (page, px, py) = self.page_point(x, y);
        self.rubber = Some(Rubber { page, start: (px, py), end: (px, py) });
        self.dirty = true;
    }

    pub fn shape_drawing(&self) -> bool {
        self.rubber.is_some()
    }

    pub fn shape_draw_to(&mut self, x: f32, y: f32) {
        let Some(r) = self.rubber else { return };
        let s = self.hu();
        let pg = r.page.min(self.layout.pages.len().saturating_sub(1));
        let Some(page) = self.layout.pages.get(pg) else { return };
        let px = ((x - self.page_left(page.width)) / s).clamp(0.0, page.width);
        let py = ((y - self.doc_top()) / s + self.scroll_y - self.page_tops[pg]).clamp(0.0, page.height);
        self.rubber = Some(Rubber { end: (px, py), ..r });
        self.dirty = true;
    }

    pub fn end_shape_draw(&mut self) {
        let Some(r) = self.rubber.take() else { return };
        let Some(kind) = self.shape_tool.take() else { return };
        self.message = None;
        let (x0, y0) = (r.start.0.min(r.end.0), r.start.1.min(r.end.1));
        let (mut w, mut h) = ((r.end.0 - r.start.0).abs(), (r.end.1 - r.start.1).abs());
        let line = matches!(kind, ShapeKind::Line | ShapeKind::Arrow);
        if w.max(h) < 300.0 {
            (w, h) = if line { (firefly_model::mm(40.0) as f32, 0.0) } else { (firefly_model::mm(30.0) as f32, firefly_model::mm(20.0) as f32) };
        } else if !line {
            (w, h) = (w.max(300.0), h.max(300.0));
        }
        let flip = (r.end.0 > r.start.0) != (r.end.1 > r.start.1) && w > 0.0 && h > 0.0;
        self.insert_shape(kind, r.page, Rect { x: x0, y: y0, w, h }, flip);
    }

    pub fn insert_shape(&mut self, kind: ShapeKind, page: usize, r: Rect, flip: bool) {
        self.ensure_layout();
        let Some(pg) = self.layout.pages.get(page) else { return };
        let (pg_w, pg_h) = (pg.width, pg.height);
        let x = r.x.clamp(0.0, (pg_w - r.w).max(0.0));
        let y = r.y.clamp(0.0, (pg_h - r.h).max(0.0));
        let (anchor, _) = self.body_hit(page, x, y);
        let p = self.editor.para_at(anchor);
        let para = Paragraph::new(p.shape_before(anchor.offset), p.para_shape, p.style);
        let story = (kind == ShapeKind::TextBox).then(|| self.editor.new_story(vec![para]));
        let mut d = Drawing::new_shape(kind, r.w.round() as i32, r.h.round() as i32, flip, story);
        d.place.vert_rel = RelTo::Paper;
        d.place.horz_rel = RelTo::Paper;
        d.place.horz_offset = x.round() as i32;
        d.place.vert_offset = y.round() as i32;
        d.place.z_order = self.all_drawing_z().iter().max().map_or(0, |z| z + 1);
        self.editor.seal();
        self.editor.insert_object_at(anchor, Arc::new(Object::new_drawing(d)));
        self.editor.seal();
        self.after_edit();
        self.select_object(anchor);
        if kind == ShapeKind::TextBox {
            self.enter_text_box(anchor);
        }
    }

    pub(super) fn rubber_rect(&self) -> Option<(usize, Rect)> {
        let r = self.rubber?;
        let (x0, y0) = (r.start.0.min(r.end.0), r.start.1.min(r.end.1));
        Some((r.page, Rect { x: x0, y: y0, w: (r.end.0 - r.start.0).abs(), h: (r.end.1 - r.start.1).abs() }))
    }

    pub fn copy_drawing(&mut self) -> bool {
        let Some((_, d)) = self.selected_drawing() else { return false };
        let texts = d.stories().map(|id| self.editor.doc.story(id).paras.clone()).collect();
        self.drawing_clip = Some(DrawingClip { drawing: d, texts });
        true
    }

    pub fn paste_drawing(&mut self) -> bool {
        let Some(clip) = self.drawing_clip.clone() else { return false };
        let mut d = clip.drawing;
        let mut texts = clip.texts.into_iter();
        let ids: Vec<StoryId> = d.stories().map(|_| texts.next().unwrap_or_default()).map(|paras| self.fresh_story(paras)).collect();
        let mut ids = ids.into_iter();
        for s in &mut d.shapes {
            if let Some(t) = s.text.as_mut() {
                t.story = ids.next().unwrap_or(t.story);
            }
        }
        if !d.place.inline {
            d.place.horz_offset += 567;
            d.place.vert_offset += 567;
        }
        if self.selected_frame().is_some() {
            let end = self.editor.selection().ordered().1;
            self.editor.set_selection(Selection::caret(end));
        }
        let at = self.editor.selection().ordered().0;
        self.editor.seal();
        self.editor.insert_object(Arc::new(Object::new_drawing(d)));
        self.editor.seal();
        self.after_edit();
        self.select_object(at);
        true
    }

    fn fresh_story(&mut self, paras: Vec<Paragraph>) -> StoryId {
        let paras: Vec<Paragraph> = paras.iter().map(Paragraph::duplicate).collect();
        let paras = if paras.is_empty() { vec![Paragraph::new(0, 0, 0)] } else { paras };
        self.editor.new_story(paras)
    }
}

fn float_in_place(pl: &mut Placement, here: Option<Rect>, out: Margins) {
    match here {
        Some(r) => {
            (pl.vert_rel, pl.horz_rel) = (RelTo::Paper, RelTo::Paper);
            (pl.vert_align, pl.horz_align) = (firefly_model::Side::Start, firefly_model::Side::Start);
            pl.horz_offset = (r.x - out.left as f32).round() as i32;
            pl.vert_offset = (r.y - out.top as f32).round() as i32;
        }
        None => {
            (pl.vert_rel, pl.horz_rel) = (RelTo::Para, RelTo::Column);
            (pl.vert_offset, pl.horz_offset) = (0, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use firefly_layout::FontSystem;
    use firefly_model::{Document, Fill, Geom, ShapeKind, Wrap};

    use super::*;

    fn ui() -> Ui {
        let mut ui = Ui::new(Document::new(), FontSystem::new());
        ui.set_viewport(1000, 800, 1.0);
        ui.type_text("도형 시험 글입니다. ".repeat(10).as_str());
        ui
    }

    fn screen(ui: &Ui, px: f32, py: f32) -> (f32, f32) {
        let s = ui.hu();
        let left = ui.page_left(ui.layout.pages[0].width);
        let top = ui.doc_top() - ui.scroll_y * s + ui.page_tops[0] * s;
        (left + px * s, top + py * s)
    }

    fn drawing_count(ui: &Ui) -> usize {
        ui.editor.doc.sections[0].paras.iter().flat_map(|p| p.objects()).filter(|o| o.drawing.is_some()).count()
    }

    #[test]
    fn shift_clicking_groups_shapes_and_ungrouping_puts_them_back() {
        let mut ui = ui();
        ui.ensure_layout();
        ui.insert_shape(ShapeKind::Rect, 0, Rect { x: 9000.0, y: 20000.0, w: 4000.0, h: 3000.0 }, false);
        ui.insert_shape(ShapeKind::Ellipse, 0, Rect { x: 15000.0, y: 22000.0, w: 3000.0, h: 3000.0 }, false);
        ui.ensure_layout();
        assert_eq!(drawing_count(&ui), 2);
        let (ax, ay) = screen(&ui, 11000.0, 21500.0);
        let (bx, by) = screen(&ui, 16500.0, 23500.0);
        assert!(ui.select_picture_at(ax, ay));
        assert!(ui.toggle_multi_at(bx, by), "Shift+누르기로 둘째 도형을 함께 고른다");
        assert_eq!(ui.multi.len(), 2);
        ui.drawing_op(DrawOp::NoFill);
        let fills: Vec<bool> = ui.editor.doc.sections[0]
            .paras
            .iter()
            .flat_map(|p| p.objects())
            .filter_map(|o| o.drawing.as_deref())
            .map(|d| d.shapes[0].fill == Fill::None)
            .collect();
        assert_eq!(fills, [true, true]);
        ui.undo();
        assert_eq!(ui.multi.len(), 2, "되돌려도 무리는 그대로 (자리가 같음)");
        ui.drawing_op(DrawOp::Group);
        ui.ensure_layout();
        assert_eq!(drawing_count(&ui), 1, "하나로 묶임");
        let (at, g) = ui.selected_drawing().expect("묶음을 고른 채");
        assert_eq!(g.shapes.len(), 2);
        let (_, r) = ui.frame_rect(at).unwrap();
        assert!((r.x - 9000.0).abs() < 2.0 && (r.y - 20000.0).abs() < 2.0, "{r:?}");
        assert!((r.w - 9000.0).abs() < 2.0 && (r.h - 5000.0).abs() < 2.0, "{r:?}");
        ui.drawing_op(DrawOp::Ungroup);
        ui.ensure_layout();
        assert_eq!(drawing_count(&ui), 2);
        let mut rects: Vec<Rect> = ui.layout.pages[0].drawings.iter().map(|pd| pd.rect).collect();
        rects.sort_by(|a, b| a.x.total_cmp(&b.x));
        assert!((rects[0].x - 9000.0).abs() < 2.0 && (rects[0].y - 20000.0).abs() < 2.0, "{rects:?}");
        assert!((rects[1].x - 15000.0).abs() < 2.0 && (rects[1].y - 22000.0).abs() < 2.0, "{rects:?}");
        assert_eq!(ui.multi.len(), 2, "풀린 도형들은 함께 고른 채");
        ui.undo();
        assert_eq!(drawing_count(&ui), 1);
        ui.undo();
        assert_eq!(drawing_count(&ui), 2);
        ui.ensure_layout();
        assert!(ui.select_picture_at(ax, ay));
        assert!(ui.toggle_multi_at(bx, by));
        ui.delete(false);
        assert_eq!(drawing_count(&ui), 0);
        ui.undo();
        assert_eq!(drawing_count(&ui), 2);
    }

    #[test]
    fn dragging_a_line_end_moves_only_that_point() {
        let mut ui = ui();
        ui.ensure_layout();
        ui.insert_shape(ShapeKind::Line, 0, Rect { x: 10000.0, y: 20000.0, w: 6000.0, h: 3000.0 }, false);
        ui.ensure_layout();
        let (at, _) = ui.selected_drawing().unwrap();
        let (_, pts) = ui.vertex_handles().expect("선 끝 손잡이");
        assert_eq!(pts.len(), 2);
        let (hx, hy) = screen(&ui, pts[1].0, pts[1].1);
        let hit = ui.picture_handle_at(hx, hy).expect("끝점");
        assert_eq!(hit.handle, crate::ui::VERTEX_HANDLE + 1);
        ui.begin_picture_drag(hit, hx, hy);
        let (tx, ty) = screen(&ui, 18000.0, 18000.0);
        ui.picture_drag_to(tx, ty);
        ui.end_picture_drag();
        ui.ensure_layout();
        let (_, pts) = ui.vertex_handles().unwrap();
        assert!((pts[0].0 - 10000.0).abs() < 3.0 && (pts[0].1 - 20000.0).abs() < 3.0, "{pts:?}");
        assert!((pts[1].0 - 18000.0).abs() < 3.0 && (pts[1].1 - 18000.0).abs() < 3.0, "{pts:?}");
        let d = ui.editor.drawing_at(at).unwrap();
        assert_eq!((d.width, d.height), (8000, 2000));
        ui.undo();
        assert_eq!(ui.editor.drawing_at(at).map(|d| (d.width, d.height)), Some((6000, 3000)));
    }
    #[test]
    fn dragging_with_a_shape_tool_draws_a_selected_floating_shape_and_undoes_in_one_step() {
        let mut ui = ui();
        ui.ensure_layout();
        ui.start_shape_tool(ShapeKind::Ellipse);
        assert!(ui.shape_tool_active());
        let (x0, y0) = screen(&ui, 10000.0, 12000.0);
        let (x1, y1) = screen(&ui, 16000.0, 15000.0);
        ui.begin_shape_draw(x0, y0);
        ui.shape_draw_to(x1, y1);
        assert!(ui.rubber_rect().is_some());
        ui.end_shape_draw();
        assert!(!ui.shape_tool_active());
        let (at, d) = ui.selected_drawing().expect("그린 도형을 고른 채");
        assert!(!d.place.inline && d.place.wrap == Wrap::InFront);
        assert!((d.width - 6000).abs() <= 2 && (d.height - 3000).abs() <= 2, "{}x{}", d.width, d.height);
        assert!(matches!(d.shapes[0].geom, Geom::Ellipse { .. }));
        ui.ensure_layout();
        let (_, r) = ui.frame_rect(at).unwrap();
        assert!((r.x - 10000.0).abs() < 2.0 && (r.y - 12000.0).abs() < 2.0, "{r:?}");
        ui.undo();
        assert!(ui.selected_drawing().is_none());
        assert!(ui.editor.doc.sections[0].paras.iter().all(|p| p.objects().is_empty()));
    }

    #[test]
    fn clicking_selects_a_shape_and_the_menu_changes_its_look() {
        let mut ui = ui();
        ui.ensure_layout();
        ui.insert_shape(ShapeKind::Rect, 0, Rect { x: 9000.0, y: 20000.0, w: 8000.0, h: 4000.0 }, false);
        let (bx, by) = screen(&ui, 5000.0, 5000.0);
        ui.click(bx, by, 1, false);
        assert!(ui.selected_drawing().is_none());
        let (cx, cy) = screen(&ui, 13000.0, 22000.0);
        assert!(ui.select_picture_at(cx, cy), "채운 사각형 안을 누르면 고른다");
        ui.drawing_op(DrawOp::SetFillColor(Color(0x2E9E4F)));
        ui.drawing_op(DrawOp::LineThick);
        let (_, d) = ui.selected_drawing().unwrap();
        assert_eq!(d.shapes[0].fill, Fill::Solid(Color(0x2E9E4F)));
        assert_eq!(d.shapes[0].stroke.unwrap().width, 142.0);
        ui.drawing_op(DrawOp::Behind);
        let (_, d) = ui.selected_drawing().unwrap();
        assert_eq!(d.place.wrap, Wrap::Behind);
        ui.click(bx, by, 1, false);
        ui.ensure_layout();
        assert!(!ui.select_picture_at(cx, cy));
        let (ex, ey) = screen(&ui, 9000.0, 22000.0);
        assert!(ui.select_picture_at(ex, ey));
        ui.drawing_op(DrawOp::Delete);
        assert!(ui.selected_drawing().is_none());
        assert!(ui.editor.doc.sections[0].paras.iter().all(|p| p.objects().is_empty()));
    }

    #[test]
    fn a_text_box_takes_typing_and_escape_selects_the_box() {
        let mut ui = ui();
        ui.ensure_layout();
        ui.insert_shape(ShapeKind::TextBox, 0, Rect { x: 9000.0, y: 20000.0, w: 12000.0, h: 5000.0 }, false);
        assert!(ui.text_box_owner().is_some());
        ui.type_text("상자 안 글");
        let (at, d) = {
            let at = ui.text_box_owner().unwrap();
            (at, ui.editor.drawing_at(at).cloned().unwrap())
        };
        let id = d.shapes[0].text.unwrap().story;
        assert_eq!(ui.editor.doc.story(id).paras[0].text(), "상자 안 글");
        ui.ensure_layout();
        assert!(ui.layout.pages[0].boxes.iter().any(|b| b.story == id));
        assert_eq!(ui.editor.find_all("상자 안", firefly_model::FindOpts { case: true }).len(), 1);
        ui.escape();
        assert_eq!(ui.selected_drawing().map(|x| x.0), Some(at));
        ui.ensure_layout();
        let (cx, cy) = screen(&ui, 15000.0, 22500.0);
        let hit = ui.picture_move_at(cx, cy).expect("떠 있는 글상자 몸통");
        ui.begin_picture_drag(hit, cx, cy);
        ui.end_picture_drag();
        assert_eq!(ui.text_box_owner(), Some(at));
    }

    #[test]
    fn turning_off_as_char_keeps_the_shape_in_place_and_it_moves_both_ways() {
        let mut ui = ui();
        ui.ensure_layout();
        ui.insert_shape(ShapeKind::Rect, 0, Rect { x: 9000.0, y: 20000.0, w: 8000.0, h: 4000.0 }, false);
        ui.drawing_op(DrawOp::AsChar);
        ui.ensure_layout();
        let (at, d) = ui.selected_drawing().expect("고른 채");
        assert!(d.place.inline);
        let (_, was) = ui.frame_rect(at).unwrap();
        ui.drawing_op(DrawOp::AsChar);
        ui.ensure_layout();
        let (at, d) = ui.selected_drawing().expect("고른 채");
        assert!(!d.place.inline && d.place.wrap == Wrap::TopAndBottom);
        let (_, r) = ui.frame_rect(at).unwrap();
        assert!((r.x - was.x).abs() < 2.0 && (r.y - was.y).abs() < 2.0, "{was:?} → {r:?}");
        let page = &ui.layout.pages[0];
        assert!(page.lines.iter().all(|pl| pl.y >= r.y + r.h - 1.0 || pl.y + 1000.0 <= r.y + 1.0));
        let (cx, cy) = screen(&ui, r.x + r.w / 2.0, r.y + r.h / 2.0);
        let hit = ui.picture_move_at(cx, cy).expect("떠 있는 도형 몸통");
        ui.begin_picture_drag(hit, cx, cy);
        let (tx, ty) = screen(&ui, r.x + r.w / 2.0 + 3000.0, r.y + r.h / 2.0 + 5000.0);
        ui.picture_drag_to(tx, ty);
        ui.end_picture_drag();
        ui.ensure_layout();
        let (_, moved) = ui.frame_rect(at).unwrap();
        assert!((moved.x - r.x - 3000.0).abs() < 30.0 && (moved.y - r.y - 5000.0).abs() < 30.0, "{r:?} → {moved:?}");
    }

    #[test]
    fn resizing_and_moving_a_drawing_uses_the_picture_handles() {
        let mut ui = ui();
        ui.ensure_layout();
        ui.insert_shape(ShapeKind::Rect, 0, Rect { x: 9000.0, y: 20000.0, w: 8000.0, h: 4000.0 }, false);
        ui.ensure_layout();
        let (at, before) = ui.selected_drawing().unwrap();
        let (_, r) = ui.frame_rect(at).unwrap();
        let (hx, hy) = screen(&ui, r.x + r.w, r.y + r.h);
        let hit = ui.picture_handle_at(hx, hy).expect("손잡이");
        assert_eq!(hit.handle, 4);
        ui.begin_picture_drag(hit, hx, hy);
        let (tx, ty) = screen(&ui, r.x + r.w * 1.5, r.y + r.h * 2.0);
        ui.picture_drag_to(tx, ty);
        ui.end_picture_drag();
        let (_, d) = ui.selected_drawing().unwrap();
        assert!((d.width as f32 - before.width as f32 * 1.5).abs() < 3.0 && (d.height as f32 - before.height as f32 * 2.0).abs() < 3.0);
        assert_eq!(d.shapes[0].geom.bounds(), (0.0, 0.0, d.width as f32, d.height as f32));
        ui.ensure_layout();
        let (_, r) = ui.frame_rect(at).unwrap();
        let (hx, hy) = screen(&ui, r.x, r.y);
        let hit = ui.picture_handle_at(hx, hy).expect("왼쪽 위 손잡이");
        ui.begin_picture_drag(hit, hx, hy);
        let (tx, ty) = screen(&ui, r.x + 1000.0, r.y + 500.0);
        ui.picture_drag_to(tx, ty);
        ui.end_picture_drag();
        ui.ensure_layout();
        let (_, r2) = ui.frame_rect(at).unwrap();
        assert!((r2.x + r2.w - (r.x + r.w)).abs() < 3.0 && (r2.y + r2.h - (r.y + r.h)).abs() < 3.0, "{r:?} {r2:?}");
        let (cx, cy) = screen(&ui, r2.x + r2.w * 0.5, r2.y + r2.h * 0.5);
        let hit = ui.picture_move_at(cx, cy).expect("몸통");
        ui.begin_picture_drag(hit, cx, cy);
        let (tx, ty) = screen(&ui, r2.x + r2.w * 0.5 + 2000.0, r2.y + r2.h * 0.5 + 1000.0);
        ui.picture_drag_to(tx, ty);
        ui.end_picture_drag();
        ui.ensure_layout();
        let (_, r3) = ui.frame_rect(at).unwrap();
        assert!((r3.x - r2.x - 2000.0).abs() < 3.0 && (r3.y - r2.y - 1000.0).abs() < 3.0);
    }

    #[test]
    fn typing_with_a_shape_selected_writes_into_it_instead_of_deleting_it() {
        let mut ui = ui();
        ui.ensure_layout();
        ui.insert_shape(ShapeKind::Ellipse, 0, Rect { x: 9000.0, y: 20000.0, w: 8000.0, h: 4000.0 }, false);
        assert!(ui.selected_drawing().is_some());
        ui.type_text("원 안");
        let at = ui.text_box_owner().expect("타원이 글상자가 되어 그 안에 쓴다");
        let d = ui.editor.drawing_at(at).unwrap().clone();
        assert_eq!(ui.editor.doc.story(d.shapes[0].text.unwrap().story).paras[0].text(), "원 안");
        ui.insert_shape(ShapeKind::Line, 0, Rect { x: 9000.0, y: 30000.0, w: 8000.0, h: 0.0 }, false);
        let (line_at, _) = ui.selected_drawing().unwrap();
        ui.type_text("뒤");
        assert!(ui.editor.drawing_at(line_at).is_some());
        assert!(ui.editor.para_at(line_at).text()[line_at.offset..].starts_with("\u{FFFC}뒤"));
    }

    #[test]
    fn copied_drawings_paste_with_their_own_text() {
        let mut ui = ui();
        ui.ensure_layout();
        ui.insert_shape(ShapeKind::TextBox, 0, Rect { x: 9000.0, y: 20000.0, w: 12000.0, h: 5000.0 }, false);
        ui.type_text("원본");
        ui.escape();
        assert!(ui.copy_drawing());
        let last = ui.editor.doc.sections[0].paras.len() - 1;
        let end = ui.editor.doc.sections[0].paras[last].len();
        ui.editor.set_selection(Selection::caret(Pos::new(0, last, end)));
        assert!(ui.paste_drawing());
        let (_, d) = ui.selected_drawing().unwrap();
        let id = d.shapes[0].text.unwrap().story;
        assert_eq!(ui.editor.doc.story(id).paras[0].text(), "원본");
        ui.enter_text_box(ui.selected_drawing().unwrap().0);
        ui.type_text("+");
        let all: Vec<String> = ui
            .editor
            .doc
            .sections[0]
            .paras
            .iter()
            .flat_map(|p| p.objects())
            .filter_map(|o| o.drawing.as_ref())
            .map(|d| ui.editor.doc.story(d.shapes[0].text.unwrap().story).paras[0].text().to_string())
            .collect();
        assert_eq!(all, vec!["원본".to_string(), "원본+".to_string()]);
    }

    #[test]
    fn pasting_while_the_copied_shape_is_still_selected_keeps_the_original() {
        let mut ui = ui();
        ui.ensure_layout();
        ui.insert_shape(ShapeKind::TextBox, 0, Rect { x: 9000.0, y: 20000.0, w: 12000.0, h: 5000.0 }, false);
        ui.type_text("원본");
        ui.escape();
        assert!(ui.copy_drawing());
        assert!(ui.paste_drawing());
        let count = |ui: &Ui| ui.editor.doc.sections[0].paras.iter().flat_map(|p| p.objects()).filter(|o| o.drawing.is_some()).count();
        assert_eq!(count(&ui), 2);
        let (_, d) = ui.selected_drawing().unwrap();
        assert_eq!(ui.editor.doc.story(d.shapes[0].text.unwrap().story).paras[0].text(), "원본");
        ui.undo();
        assert_eq!(count(&ui), 1);
    }
}
