use firefly_model::{FindOpts, Pos, Selection};

use super::{Canvas, Painter, Ui};
use crate::find::{FindBar, FindKey, Hit, Slot, order_key};

impl Ui {
    pub(super) fn find_h(&self) -> f32 {
        self.find.as_ref().filter(|f| f.visible).map_or(0.0, |f| f.height(self.scale))
    }

    pub fn in_find_bar(&self, y: f32) -> bool {
        self.find_h() > 0.0 && y >= self.chrome_h() && y < self.chrome_h() + self.find_h()
    }

    pub fn find_active(&self) -> bool {
        self.find.as_ref().is_some_and(|f| f.visible && f.active)
    }

    pub fn find_in_replace_field(&self) -> bool {
        self.find.as_ref().is_some_and(|f| f.visible && f.active && f.focus == Slot::With)
    }

    pub fn find_blur(&mut self) {
        if let Some(f) = self.find.as_mut() {
            f.active = false;
            f.query.preedit.clear();
            f.with.preedit.clear();
        }
    }

    pub fn find_open(&mut self, replace: bool) {
        let sel = self.editor.selection();
        let seed = (!sel.is_collapsed())
            .then(|| self.editor.selected_text())
            .filter(|t| !t.contains('\n') && !t.is_empty() && t.chars().count() <= 80);
        let f = self.find.get_or_insert_with(|| FindBar::new(replace));
        f.visible = true;
        f.active = true;
        f.replace_mode |= replace;
        f.focus = Slot::Query;
        if let Some(t) = seed {
            f.query.set(&t);
            f.stale = true;
        }
        f.query.select_all();
        f.origin = sel.ordered().0;
        self.clamp_scroll();
        self.caret_on = true;
    }

    pub(super) fn find_owns_selection(&self) -> bool {
        let sel = self.editor.selection();
        !sel.is_collapsed() && self.find.as_ref().is_some_and(|f| f.visible && f.found.contains(&sel.ordered()))
    }

    pub fn find_close(&mut self) {
        if let Some(f) = self.find.as_mut() {
            f.visible = false;
            f.active = false;
        }
        self.clamp_scroll();
    }

    pub(super) fn find_refresh(&mut self) {
        let Some(f) = self.find.as_ref() else { return };
        let sel = self.editor.selection().ordered();
        if f.stale {
            let (q, opts) = (f.query.effective(), f.opts);
            let found = self.editor.find_all(&q, opts);
            if let Some(f) = self.find.as_mut() {
                f.set_found(found);
            }
        }
        if let Some(f) = self.find.as_mut() {
            f.current = f.found.iter().position(|m| *m == sel);
        }
    }

    fn find_toggle_case(&mut self) {
        if let Some(f) = self.find.as_mut() {
            f.opts = FindOpts { case: !f.opts.case };
            f.stale = true;
        }
        self.find_from_origin();
    }

    fn find_goto(&mut self, i: usize) {
        let Some(f) = self.find.as_mut() else { return };
        let (a, b) = f.found[i];
        f.current = Some(i);
        f.origin = a;
        self.editor.set_selection(Selection { anchor: a, focus: b });
        self.upstream = false;
        self.goal_x = None;
        self.caret_on = true;
        self.cell_sel = None;
        self.scroll_to_caret();
    }

    fn find_from_origin(&mut self) {
        self.find_refresh();
        let Some(f) = self.find.as_ref() else { return };
        if f.found.is_empty() {
            return;
        }
        let key = |p: Pos| order_key(p, |id| self.editor.story_anchor(id));
        let k = key(f.origin);
        let i = f.found.iter().position(|m| key(m.0) >= k).unwrap_or(0);
        self.find_goto(i);
    }

    pub fn find_next(&mut self, dir: i32) {
        self.find_refresh();
        let Some(f) = self.find.as_ref() else { return };
        if f.query.effective().is_empty() {
            return;
        }
        let n = f.found.len();
        if n == 0 {
            self.message = Some(("찾을 수 없습니다".into(), true));
            return;
        }
        let sel = self.editor.selection().ordered();
        let key = |p: Pos| order_key(p, |id| self.editor.story_anchor(id));
        let (i, wrapped) = match f.found.iter().position(|m| *m == sel) {
            Some(c) if dir > 0 => if c + 1 < n { (c + 1, false) } else { (0, true) },
            Some(c) => if c > 0 { (c - 1, false) } else { (n - 1, true) },
            None if dir > 0 => {
                let k = key(sel.1);
                f.found.iter().position(|m| key(m.0) >= k).map_or((0, true), |i| (i, false))
            }
            None => {
                let k = key(sel.0);
                f.found.iter().rposition(|m| key(m.1) <= k).map_or((n - 1, true), |i| (i, false))
            }
        };
        self.find_goto(i);
        if wrapped {
            let text = if dir > 0 { "끝까지 찾았습니다. 처음부터 다시 찾습니다" } else { "처음까지 찾았습니다. 끝에서부터 다시 찾습니다" };
            self.message = Some((text.into(), false));
        }
    }

    pub fn find_replace_current(&mut self) {
        self.find_refresh();
        let Some(f) = self.find.as_ref() else { return };
        let with = f.with.effective();
        let sel = self.editor.selection().ordered();
        if f.found.contains(&sel) {
            self.editor.replace_range(sel.0, sel.1, &with);
            self.after_edit();
        }
        self.find_next(1);
    }

    pub fn find_replace_all(&mut self) {
        self.find_refresh();
        let Some(f) = self.find.as_ref() else { return };
        let (q, with, opts) = (f.query.effective(), f.with.effective(), f.opts);
        if q.is_empty() {
            return;
        }
        let n = self.editor.replace_all(&q, &with, opts);
        self.after_edit();
        self.message = Some(if n == 0 { ("찾을 수 없습니다".into(), true) } else { (format!("{n}개를 바꿨습니다"), false) });
    }

    fn find_changed(&mut self) {
        let Some(f) = self.find.as_mut() else { return };
        self.caret_on = true;
        if f.focus == Slot::Query {
            f.stale = true;
            self.find_from_origin();
        }
    }

    pub fn find_type(&mut self, text: &str) {
        let Some(f) = self.find.as_mut() else { return };
        let slot = f.focus;
        f.field_mut(slot).insert(text);
        self.find_changed();
    }

    pub fn find_set_preedit(&mut self, text: String) {
        let Some(f) = self.find.as_mut() else { return };
        let slot = f.focus;
        let fld = f.field_mut(slot);
        if fld.selection().is_some() && !text.is_empty() {
            fld.delete_selection();
        }
        fld.preedit = text;
        self.find_changed();
    }

    pub fn find_key(&mut self, key: FindKey, shift: bool) {
        let Some(f) = self.find.as_mut() else { return };
        let slot = f.focus;
        let fld = f.field_mut(slot);
        let before = fld.text.clone();
        match key {
            FindKey::Left => fld.left(shift),
            FindKey::Right => fld.right(shift),
            FindKey::Home => fld.home(shift),
            FindKey::End => fld.end(shift),
            FindKey::Backspace => fld.backspace(),
            FindKey::Delete => fld.delete(),
            FindKey::SelectAll => fld.select_all(),
        }
        self.caret_on = true;
        if fld.text != before {
            self.find_changed();
        }
    }

    pub fn find_selected_text(&self) -> Option<String> {
        let f = self.find.as_ref().filter(|f| f.visible && f.active)?;
        let s = f.field(f.focus).selected();
        (!s.is_empty()).then(|| s.to_string())
    }

    pub fn find_cut_text(&mut self) -> Option<String> {
        let t = self.find_selected_text()?;
        self.find_key(FindKey::Delete, false);
        Some(t)
    }

    pub fn find_switch_field(&mut self) {
        if let Some(f) = self.find.as_mut() {
            if f.replace_mode {
                f.focus = if f.focus == Slot::Query { Slot::With } else { Slot::Query };
                let slot = f.focus;
                f.field_mut(slot).select_all();
            }
        }
    }

    fn find_hit(&mut self, x: f32, y: f32) -> Option<Hit> {
        let (scale, width) = (self.scale, self.width as f32);
        let top = self.chrome_h();
        let Ui { find, glyphs, engine, .. } = self;
        let f = find.as_ref().filter(|f| f.visible)?;
        f.hit(&mut Painter { glyphs, fonts: &mut engine.fonts }, scale, width, top, x, y)
    }

    pub(super) fn find_hover(&mut self, x: f32, y: f32) -> bool {
        let hit = if self.in_find_bar(y) { self.find_hit(x, y) } else { None };
        match self.find.as_mut() {
            Some(f) if f.hover != hit => {
                f.hover = hit;
                true
            }
            _ => false,
        }
    }

    pub fn find_press(&mut self, x: f32, y: f32, extend: bool) {
        let Some(hit) = self.find_hit(x, y) else {
            if let Some(f) = self.find.as_mut() {
                f.active = true;
            }
            return;
        };
        match hit {
            Hit::Field(slot) => {
                let (scale, width) = (self.scale, self.width as f32);
                let top = self.chrome_h();
                let Ui { find, glyphs, engine, .. } = self;
                if let Some(f) = find.as_mut() {
                    f.click_field(&mut Painter { glyphs, fonts: &mut engine.fonts }, scale, width, top, slot, x, extend);
                }
                self.caret_on = true;
            }
            Hit::Prev => self.find_next(-1),
            Hit::Next => self.find_next(1),
            Hit::Case => self.find_toggle_case(),
            Hit::Mode => {
                if let Some(f) = self.find.as_mut() {
                    f.replace_mode = !f.replace_mode;
                    if !f.replace_mode {
                        f.focus = Slot::Query;
                    }
                }
                self.clamp_scroll();
            }
            Hit::Close => self.find_close(),
            Hit::Replace => self.find_replace_current(),
            Hit::ReplaceAll => self.find_replace_all(),
        }
    }

    pub(super) fn draw_find_bar(&mut self, cv: &mut Canvas) {
        let (scale, width) = (self.scale, self.width as f32);
        let top = self.chrome_h();
        let caret_on = self.caret_on && self.focused;
        let Ui { find, glyphs, engine, .. } = self;
        if let Some(f) = find.as_ref().filter(|f| f.visible) {
            f.draw(cv, &mut Painter { glyphs, fonts: &mut engine.fonts }, scale, width, top, caret_on);
        }
    }

    #[cfg(test)]
    pub(super) fn find_state(&self) -> Option<&FindBar> {
        self.find.as_ref()
    }

    pub(super) fn find_caret_rect(&mut self) -> Option<(f32, f32, f32)> {
        if !self.find_active() {
            return None;
        }
        let (scale, width) = (self.scale, self.width as f32);
        let top = self.chrome_h();
        let Ui { find, glyphs, engine, .. } = self;
        find.as_ref()?.caret_rect(&mut Painter { glyphs, fonts: &mut engine.fonts }, scale, width, top)
    }
}

#[cfg(test)]
mod tests {
    use firefly_layout::FontSystem;
    use firefly_model::{Document, Pos};

    use super::*;

    fn ui_with(text: &str) -> Ui {
        let mut ui = Ui::new(Document::new(), FontSystem::new());
        ui.set_viewport(900, 600, 1.0);
        ui.type_text(text);
        ui
    }

    fn selected(ui: &Ui) -> String {
        ui.editor.selected_text()
    }

    #[test]
    fn typing_in_the_bar_selects_the_first_match_after_the_cursor_and_wraps() {
        let mut ui = ui_with("가나 하나 가나 둘 가나");
        ui.editor.set_selection(Selection::caret(Pos::new(0, 0, "가나 하나 ".len())));
        ui.find_open(false);
        ui.find_type("가나");
        assert_eq!(ui.editor.selection().ordered().0, Pos::new(0, 0, "가나 하나 ".len()));
        assert_eq!(selected(&ui), "가나");
        ui.find_next(1);
        assert_eq!(ui.editor.selection().ordered().0, Pos::new(0, 0, "가나 하나 가나 둘 ".len()));
        ui.find_next(1);
        assert_eq!(ui.editor.selection().ordered().0, Pos::new(0, 0, 0));
        assert!(ui.message.as_ref().is_some_and(|m| !m.1));
        ui.find_next(-1);
        assert_eq!(ui.editor.selection().ordered().0, Pos::new(0, 0, "가나 하나 가나 둘 ".len()));
        assert_eq!(ui.find_state().unwrap().found.len(), 3);
    }

    #[test]
    fn replace_current_then_next_and_replace_all_undo_together() {
        let mut ui = ui_with("가나 하나 가나");
        ui.find_open(true);
        ui.find_type("가나");
        ui.find_switch_field();
        ui.find_type("XY");
        ui.find_replace_current();
        assert_eq!(ui.editor.para(0, 0).text(), "XY 하나 가나");
        assert_eq!(selected(&ui), "가나");
        ui.find_replace_all();
        assert_eq!(ui.editor.para(0, 0).text(), "XY 하나 XY");
        ui.undo();
        assert_eq!(ui.editor.para(0, 0).text(), "XY 하나 가나");
    }

    #[test]
    fn closed_bar_still_finds_with_f3_and_case_toggle_changes_results() {
        let mut ui = ui_with("Abc abc ABC");
        ui.find_open(false);
        ui.find_type("abc");
        assert_eq!(ui.find_state().unwrap().found.len(), 3);
        ui.find_close();
        assert_eq!(ui.find_h(), 0.0);
        ui.find_next(1);
        assert_eq!(selected(&ui), "abc");
        ui.find_open(false);
        ui.find_toggle_case();
        ui.find_refresh();
        let f = ui.find_state().unwrap();
        assert!(f.opts.case);
        assert_eq!(f.found.len(), 1);
        assert_eq!(selected(&ui), "abc");
    }

    #[test]
    fn replace_all_leaves_the_caret_where_it_was() {
        let mut ui = ui_with("가나 하나 가나");
        ui.editor.set_selection(Selection::caret(Pos::new(0, 0, 0)));
        ui.insert_footnote();
        ui.type_text("각주 가나");
        ui.escape();
        assert!(ui.editor.selection().focus.story.is_none());
        let body = |ui: &Ui| ui.editor.para(0, 0).text().to_string();
        let second = body(&ui).rfind("가나").unwrap();
        ui.editor.set_selection(Selection::caret(Pos::new(0, 0, second)));
        ui.find_open(true);
        ui.find_type("가나");
        ui.find_switch_field();
        ui.find_type("XYZ");
        ui.find_replace_all();
        let sel = ui.editor.selection();
        assert!(sel.is_collapsed() && sel.focus.story.is_none());
        assert_eq!(sel.focus.offset, body(&ui).rfind("XYZ").unwrap());
    }

    #[test]
    fn escape_in_the_document_closes_the_bar() {
        let mut ui = ui_with("가나 하나");
        ui.find_open(false);
        ui.find_type("하나");
        ui.find_blur();
        ui.escape();
        assert_eq!(ui.find_h(), 0.0);
        assert_eq!(selected(&ui), "하나");
        ui.escape();
        assert!(ui.editor.selection().is_collapsed());
        ui.find_open(false);
        ui.find_blur();
        ui.escape();
        assert!(ui.editor.selection().is_collapsed());
        assert_eq!(ui.find_h(), 0.0);
    }

    #[test]
    fn selection_seeds_the_query() {
        let mut ui = ui_with("가나 다라");
        ui.editor.set_selection(Selection { anchor: Pos::new(0, 0, 0), focus: Pos::new(0, 0, "가나".len()) });
        ui.find_open(false);
        assert_eq!(ui.find_state().unwrap().query.text, "가나");
        assert!(ui.in_find_bar(80.0));
        assert!(!ui.in_find_bar(10.0) && !ui.in_find_bar(50.0));
    }
}
