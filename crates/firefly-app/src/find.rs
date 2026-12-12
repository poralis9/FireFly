use std::collections::HashMap;

use firefly_model::{FindOpts, Found, Pos, StoryId};

use crate::canvas::Canvas;
use crate::widgets::{HAlign, Painter, R, color};

#[derive(Clone, Debug, Default)]
pub struct Field {
    pub text: String,
    pub caret: usize,
    pub anchor: usize,
    pub preedit: String,
}

fn one_line(s: &str) -> String {
    s.chars().filter_map(|c| if c == '\n' || c == '\r' { Some(' ') } else if c.is_control() { None } else { Some(c) }).collect()
}

impl Field {
    pub fn set(&mut self, s: &str) {
        self.text = one_line(s);
        self.caret = self.text.len();
        self.anchor = self.caret;
        self.preedit.clear();
    }

    pub fn selection(&self) -> Option<(usize, usize)> {
        (self.caret != self.anchor).then(|| (self.caret.min(self.anchor), self.caret.max(self.anchor)))
    }

    pub fn selected(&self) -> &str {
        self.selection().map_or("", |(a, b)| &self.text[a..b])
    }

    pub fn effective(&self) -> String {
        if self.preedit.is_empty() {
            return self.text.clone();
        }
        format!("{}{}{}", &self.text[..self.caret], self.preedit, &self.text[self.caret..])
    }

    pub fn delete_selection(&mut self) -> bool {
        let Some((a, b)) = self.selection() else { return false };
        self.text.replace_range(a..b, "");
        self.caret = a;
        self.anchor = a;
        true
    }

    pub fn insert(&mut self, s: &str) {
        let s = one_line(s);
        self.preedit.clear();
        self.delete_selection();
        self.text.insert_str(self.caret, &s);
        self.caret += s.len();
        self.anchor = self.caret;
    }

    fn prev(&self, i: usize) -> usize {
        self.text[..i].char_indices().next_back().map_or(0, |(k, _)| k)
    }

    fn next(&self, i: usize) -> usize {
        self.text[i..].chars().next().map_or(i, |c| i + c.len_utf8())
    }

    pub fn backspace(&mut self) {
        if !self.delete_selection() && self.caret > 0 {
            let p = self.prev(self.caret);
            self.text.replace_range(p..self.caret, "");
            self.caret = p;
            self.anchor = p;
        }
    }

    pub fn delete(&mut self) {
        if !self.delete_selection() && self.caret < self.text.len() {
            let n = self.next(self.caret);
            self.text.replace_range(self.caret..n, "");
        }
    }

    fn go(&mut self, to: usize, extend: bool) {
        self.caret = to;
        if !extend {
            self.anchor = to;
        }
    }

    pub fn left(&mut self, extend: bool) {
        match self.selection() {
            Some((a, _)) if !extend => self.go(a, false),
            _ => self.go(self.prev(self.caret), extend),
        }
    }

    pub fn right(&mut self, extend: bool) {
        match self.selection() {
            Some((_, b)) if !extend => self.go(b, false),
            _ => self.go(self.next(self.caret), extend),
        }
    }

    pub fn home(&mut self, extend: bool) {
        self.go(0, extend);
    }

    pub fn end(&mut self, extend: bool) {
        self.go(self.text.len(), extend);
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.text.len();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Query,
    With,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Field(Slot),
    Prev,
    Next,
    Case,
    Mode,
    Close,
    Replace,
    ReplaceAll,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindKey {
    Left,
    Right,
    Home,
    End,
    Backspace,
    Delete,
    SelectAll,
}

#[derive(Default)]
pub struct Marks {
    map: HashMap<(Option<StoryId>, usize, usize), Vec<(usize, usize)>>,
}

impl Marks {
    fn build(found: &[Found]) -> Self {
        let mut map: HashMap<_, Vec<(usize, usize)>> = HashMap::new();
        for (a, b) in found {
            map.entry((a.story, a.section, a.para)).or_default().push((a.offset, b.offset));
        }
        Marks { map }
    }

    pub fn in_para(&self, story: Option<StoryId>, section: usize, para: usize) -> &[(usize, usize)] {
        self.map.get(&(story, section, para)).map_or(&[], Vec::as_slice)
    }
}

pub struct FindBar {
    pub visible: bool,
    pub replace_mode: bool,
    pub query: Field,
    pub with: Field,
    pub focus: Slot,
    pub active: bool,
    pub origin: Pos,
    pub opts: FindOpts,
    pub hover: Option<Hit>,
    pub found: Vec<Found>,
    pub marks: Marks,
    pub stale: bool,
    pub current: Option<usize>,
}

impl FindBar {
    pub fn new(replace_mode: bool) -> Self {
        FindBar {
            visible: true,
            replace_mode,
            query: Field::default(),
            with: Field::default(),
            focus: Slot::Query,
            active: true,
            origin: Pos::default(),
            opts: FindOpts::default(),
            hover: None,
            found: Vec::new(),
            marks: Marks::default(),
            stale: true,
            current: None,
        }
    }

    pub fn field(&self, s: Slot) -> &Field {
        match s {
            Slot::Query => &self.query,
            Slot::With => &self.with,
        }
    }

    pub fn field_mut(&mut self, s: Slot) -> &mut Field {
        match s {
            Slot::Query => &mut self.query,
            Slot::With => &mut self.with,
        }
    }

    pub fn set_found(&mut self, found: Vec<Found>) {
        self.marks = Marks::build(&found);
        self.found = found;
        self.stale = false;
    }

    pub fn height(&self, scale: f32) -> f32 {
        let rows = if self.replace_mode { 2.0 } else { 1.0 };
        ((rows * (ROW + GAP) + GAP) * scale).round()
    }

    fn layout(&self, p: &mut Painter, scale: f32, width: f32, top: f32) -> Laid {
        let s = |v: f32| (v * scale).round();
        let fs = s(12.5);
        let row_h = s(ROW);
        let gap = s(GAP);
        let pad = s(12.0);
        let label_w = s(52.0);
        let field_w = s(300.0);
        let y1 = top + gap;
        let qx = pad + label_w;
        let query = R::new(qx, y1, qx + field_w, y1 + row_h);
        let btn_w = |p: &mut Painter, t: &str| (p.measure(t, fs) + s(22.0)).round();
        let mut x = query.x1 + gap * 2.0;
        let mut put = |w: f32| {
            let r = R::new(x, y1, x + w, y1 + row_h);
            x += w + gap;
            r
        };
        let prev = put(btn_w(p, "이전"));
        let next = put(btn_w(p, "다음"));
        let case_w = s(26.0) + p.measure("대소문자 구분", fs);
        let case = put(case_w);
        let count_x = x + gap;
        let mode_w = btn_w(p, "바꾸기 ▾");
        let close_w = row_h;
        let close = R::new(width - pad - close_w, y1, width - pad, y1 + row_h);
        let mode = R::new(close.x0 - gap - mode_w, y1, close.x0 - gap, y1 + row_h);
        let mut l = Laid {
            frame: R::new(0.0, top, width, top + self.height(scale)),
            query,
            with: None,
            prev,
            next,
            case,
            mode,
            close,
            replace: None,
            replace_all: None,
            count_x,
            label_x: pad,
            fs,
            rows: [y1, y1 + row_h + gap],
            row_h,
        };
        if self.replace_mode {
            let y2 = y1 + row_h + gap;
            l.with = Some(R::new(qx, y2, qx + field_w, y2 + row_h));
            let w1 = btn_w(p, "바꾸기");
            let w2 = btn_w(p, "모두 바꾸기");
            let x1 = qx + field_w + gap * 2.0;
            l.replace = Some(R::new(x1, y2, x1 + w1, y2 + row_h));
            l.replace_all = Some(R::new(x1 + w1 + gap, y2, x1 + w1 + gap + w2, y2 + row_h));
        }
        l
    }

    pub fn hit(&self, p: &mut Painter, scale: f32, width: f32, top: f32, x: f32, y: f32) -> Option<Hit> {
        let l = self.layout(p, scale, width, top);
        let at = |r: &R| r.contains(x, y);
        let rects = [
            (Some(l.query), Hit::Field(Slot::Query)),
            (l.with, Hit::Field(Slot::With)),
            (Some(l.prev), Hit::Prev),
            (Some(l.next), Hit::Next),
            (Some(l.case), Hit::Case),
            (Some(l.mode), Hit::Mode),
            (Some(l.close), Hit::Close),
            (l.replace, Hit::Replace),
            (l.replace_all, Hit::ReplaceAll),
        ];
        rects.into_iter().find_map(|(r, h)| r.filter(at).map(|_| h))
    }

    fn field_scroll(p: &mut Painter, f: &Field, fs: f32, inner_w: f32) -> (String, f32, f32) {
        let shown = f.effective();
        let caret = f.caret + f.preedit.len();
        let cx = p.measure(&shown[..caret], fs);
        let shift = (cx - inner_w).max(0.0);
        (shown, cx, shift)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn click_field(&mut self, p: &mut Painter, scale: f32, width: f32, top: f32, slot: Slot, x: f32, extend: bool) {
        let l = self.layout(p, scale, width, top);
        let Some(r) = (if slot == Slot::Query { Some(l.query) } else { l.with }) else { return };
        let pad = (8.0 * scale).round();
        let fs = l.fs;
        self.focus = slot;
        self.active = true;
        let f = self.field_mut(slot);
        let shown = f.effective();
        let (_, _, shift) = Self::field_scroll(p, f, fs, r.w() - 2.0 * pad);
        let rel = x - (r.x0 + pad) + shift;
        let mut best = (f32::MAX, 0usize);
        let mut at = f.text.char_indices().map(|(i, _)| i).chain([f.text.len()]).collect::<Vec<_>>();
        at.dedup();
        for i in at {
            let shown_i = if i > f.caret && !f.preedit.is_empty() { i + f.preedit.len() } else { i };
            let w = p.measure(&shown[..shown_i.min(shown.len())], fs);
            if (w - rel).abs() < best.0 {
                best = ((w - rel).abs(), i);
            }
        }
        f.preedit.clear();
        f.caret = best.1;
        if !extend {
            f.anchor = best.1;
        }
    }

    pub fn caret_rect(&self, p: &mut Painter, scale: f32, width: f32, top: f32) -> Option<(f32, f32, f32)> {
        if !self.active {
            return None;
        }
        let l = self.layout(p, scale, width, top);
        let r = if self.focus == Slot::Query { l.query } else { l.with? };
        let pad = (8.0 * scale).round();
        let f = self.field(self.focus);
        let (_, cx, shift) = Self::field_scroll(p, f, l.fs, r.w() - 2.0 * pad);
        Some((r.x0 + pad + cx - shift, r.y0, r.h()))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(&self, cv: &mut Canvas, p: &mut Painter, scale: f32, width: f32, top: f32, caret_on: bool) {
        let l = self.layout(p, scale, width, top);
        let line = scale.max(1.0).round();
        let f = l.frame;
        cv.reset_clip();
        cv.fill(f.x0, f.y0, f.x1, f.y1, color::BAR);
        cv.fill(f.x0, f.y1 - line, f.x1, f.y1, color::LINE);
        let base = |r: &R| (r.y0 + r.h() * 0.5 + l.fs * 0.36).round();
        p.text(cv, "찾기", l.label_x, base(&l.query), l.fs, 0x6B727C, HAlign::Left);
        if let Some(w) = l.with {
            p.text(cv, "바꾸기", l.label_x, base(&w), l.fs, 0x6B727C, HAlign::Left);
        }
        for (slot, r) in [(Slot::Query, Some(l.query)), (Slot::With, l.with)] {
            let Some(r) = r else { continue };
            let focused = self.active && self.focus == slot;
            let hovered = self.hover == Some(Hit::Field(slot));
            cv.fill(r.x0, r.y0, r.x1, r.y1, color::FIELD);
            let edge = if focused || hovered { color::PRIMARY } else { color::FIELD_LINE };
            cv.stroke(r.x0, r.y0, r.x1, r.y1, if focused { 2.0 * line } else { line }, edge);
            let pad = (8.0 * scale).round();
            let fld = self.field(slot);
            let (shown, cx, shift) = Self::field_scroll(p, fld, l.fs, r.w() - 2.0 * pad);
            cv.set_clip((r.x0 + line * 2.0) as i32, r.y0 as i32, (r.x1 - line * 2.0) as i32, r.y1 as i32);
            let x0 = r.x0 + pad - shift;
            if let Some((a, b)) = fld.selection().filter(|_| focused) {
                let xa = p.measure(&shown[..a], l.fs);
                let xb = p.measure(&shown[..b], l.fs);
                cv.fill_alpha(x0 + xa, r.y0 + 4.0 * scale, x0 + xb, r.y1 - 4.0 * scale, color::PRIMARY, 60);
            }
            p.text(cv, &shown, x0, base(&r), l.fs, color::TEXT, HAlign::Left);
            if !fld.preedit.is_empty() {
                let xa = p.measure(&shown[..fld.caret], l.fs);
                let xb = p.measure(&shown[..fld.caret + fld.preedit.len()], l.fs);
                cv.fill(x0 + xa, r.y1 - 6.0 * scale, x0 + xb, r.y1 - 6.0 * scale + line, color::PRIMARY);
            }
            if focused && caret_on {
                let x = (x0 + cx).round();
                cv.fill(x, r.y0 + 5.0 * scale, x + line, r.y1 - 5.0 * scale, color::TEXT);
            }
            cv.reset_clip();
        }
        let button = |cv: &mut Canvas, p: &mut Painter, r: R, text: &str, hit: Hit, enabled: bool| {
            let hovered = self.hover == Some(hit) && enabled;
            if hovered {
                cv.fill(r.x0, r.y0, r.x1, r.y1, color::HOVER);
            }
            cv.stroke(r.x0, r.y0, r.x1, r.y1, line, if hovered { color::POPUP_LINE } else { color::FIELD_LINE });
            let fg = if enabled { color::TEXT } else { color::MUTED };
            p.text(cv, text, r.cx(), base(&r), l.fs, fg, HAlign::Center);
        };
        let have = !self.found.is_empty();
        button(cv, p, l.prev, "이전", Hit::Prev, have);
        button(cv, p, l.next, "다음", Hit::Next, have);
        button(cv, p, l.mode, if self.replace_mode { "바꾸기 ▴" } else { "바꾸기 ▾" }, Hit::Mode, true);
        button(cv, p, l.close, "×", Hit::Close, true);
        if let Some(r) = l.replace {
            button(cv, p, r, "바꾸기", Hit::Replace, have);
        }
        if let Some(r) = l.replace_all {
            button(cv, p, r, "모두 바꾸기", Hit::ReplaceAll, have);
        }
        let c = l.case;
        if self.hover == Some(Hit::Case) {
            cv.fill(c.x0, c.y0, c.x1, c.y1, color::HOVER);
        }
        let bx = (13.0 * scale).round();
        let by = (c.y0 + (c.h() - bx) * 0.5).round();
        let bx0 = c.x0 + (6.0 * scale).round();
        cv.fill(bx0, by, bx0 + bx, by + bx, color::FIELD);
        cv.stroke(bx0, by, bx0 + bx, by + bx, line, if self.opts.case { color::PRIMARY } else { color::POPUP_LINE });
        if self.opts.case {
            let m = (3.0 * scale).round();
            cv.fill(bx0 + m, by + m, bx0 + bx - m, by + bx - m, color::PRIMARY);
        }
        p.text(cv, "대소문자 구분", bx0 + bx + (6.0 * scale).round(), base(&c), l.fs, color::TEXT, HAlign::Left);
        let (count, fg) = if self.query.effective().is_empty() {
            (String::new(), color::MUTED)
        } else if self.found.is_empty() {
            ("찾을 수 없음".to_string(), 0xC0262D)
        } else {
            match self.current {
                Some(i) => (format!("{} / {}", i + 1, self.found.len()), 0x6B727C),
                None => (format!("{}개", self.found.len()), 0x6B727C),
            }
        };
        p.text(cv, &count, l.count_x, base(&l.query), l.fs, fg, HAlign::Left);
    }
}

struct Laid {
    frame: R,
    query: R,
    with: Option<R>,
    prev: R,
    next: R,
    case: R,
    mode: R,
    close: R,
    replace: Option<R>,
    replace_all: Option<R>,
    count_x: f32,
    label_x: f32,
    fs: f32,
    #[allow(dead_code)]
    rows: [f32; 2],
    #[allow(dead_code)]
    row_h: f32,
}

const ROW: f32 = 26.0;
const GAP: f32 = 6.0;

pub type OrderKey = (usize, usize, usize, bool, usize, usize);

pub fn order_key(p: Pos, anchor: impl Fn(StoryId) -> Option<Pos>) -> OrderKey {
    if p.story.is_none() {
        return (p.section, p.para, p.offset, false, 0, 0);
    }
    let mut at = p;
    for _ in 0..16 {
        match at.story.and_then(&anchor) {
            Some(a) => at = a,
            None => break,
        }
        if at.story.is_none() {
            return (at.section, at.para, at.offset, true, p.para, p.offset);
        }
    }
    (usize::MAX, 0, 0, true, p.para, p.offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_edits_by_character() {
        let mut f = Field::default();
        f.insert("가나다");
        assert_eq!((f.text.as_str(), f.caret), ("가나다", 9));
        f.left(false);
        f.backspace();
        assert_eq!(f.text, "가다");
        f.end(false);
        f.left(true);
        f.left(true);
        assert_eq!(f.selected(), "가다");
        f.insert("라");
        assert_eq!((f.text.as_str(), f.caret), ("라", 3));
        f.select_all();
        f.delete();
        assert!(f.text.is_empty());
        f.insert("a\nb\u{7}");
        assert_eq!(f.text, "a b");
    }

    #[test]
    fn effective_text_includes_the_composing_syllable() {
        let mut f = Field::default();
        f.insert("서울");
        f.preedit = "시".into();
        assert_eq!(f.effective(), "서울시");
        f.left(false);
        assert_eq!(f.caret, 3);
        f.preedit = "X".into();
        assert_eq!(f.effective(), "서X울");
    }

    #[test]
    fn order_key_puts_story_text_after_its_anchor() {
        let anchor = |id: StoryId| (id.0 == 7).then(|| Pos::new(0, 2, 5));
        let body_before = order_key(Pos::new(0, 2, 4), anchor);
        let cell = order_key(Pos::in_story(StoryId(7), 0, 3), anchor);
        let body_after = order_key(Pos::new(0, 2, 9), anchor);
        assert!(body_before < cell && cell < body_after);
    }
}
