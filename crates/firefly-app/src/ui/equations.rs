use std::sync::Arc;

use firefly_model::{Equation, OBJECT_CHAR, Object, Paragraph, Pos, Selection};

use super::{Canvas, Painter, Ui};
use crate::eqbar::{EqBar, EqHit};
use crate::find::FindKey;

pub(crate) struct EqEdit {
    pub bar: EqBar,
    at: Pos,
    orig: Paragraph,
    old: Option<Arc<Object>>,
    base: Equation,
}

impl Ui {
    pub(super) fn eq_h(&self) -> f32 {
        if self.eq.is_some() { EqBar::height(self.scale) } else { 0.0 }
    }

    fn eq_top(&self) -> f32 {
        self.chrome_h() + self.find_h()
    }

    pub fn in_eq_bar(&self, y: f32) -> bool {
        self.eq.is_some() && y >= self.eq_top() && y < self.eq_top() + self.eq_h()
    }

    pub fn eq_active(&self) -> bool {
        self.eq.as_ref().is_some_and(|e| e.bar.active)
    }

    pub fn eq_open_now(&self) -> bool {
        self.eq.is_some()
    }

    pub(super) fn selected_equation(&self) -> Option<Pos> {
        let (a, b) = self.editor.selection().ordered();
        if a.story != b.story || a.para != b.para || a.section != b.section || b.offset != a.offset + OBJECT_CHAR.len_utf8() {
            return None;
        }
        self.editor.para_at(a).object_at(a.offset).filter(|o| o.equation.is_some()).map(|_| a)
    }

    pub(super) fn equation_in_selection(&self) -> Option<Pos> {
        let (a, b) = self.editor.selection().ordered();
        if a.story != b.story || a.para != b.para || a.section != b.section {
            return None;
        }
        let p = self.editor.para_at(a);
        let mut found = p
            .objects_with_offsets()
            .filter(|(off, o)| *off >= a.offset && *off < b.offset && o.equation.is_some())
            .map(|(off, _)| Pos { offset: off, ..a });
        let first = found.next()?;
        found.next().is_none().then_some(first)
    }

    pub fn eq_open(&mut self) {
        if self.eq.is_some() {
            if let Some(e) = self.eq.as_mut() {
                e.bar.active = true;
            }
            return;
        }
        self.find_blur();
        if let Some(at) = self.selected_equation() {
            self.eq_edit_at(at);
            return;
        }
        let (a, _) = self.editor.selection().ordered();
        self.editor.set_selection(Selection::caret(a));
        let size = self.editor.doc.char_shape(self.editor.typing_shape()).height.max(100);
        let orig = self.editor.para_at(a).clone();
        self.eq = Some(EqEdit { bar: EqBar::new(""), at: a, orig, old: None, base: Equation::new("", size) });
        self.clamp_scroll();
        self.caret_on = true;
        self.dirty = true;
    }

    pub(super) fn eq_edit_at(&mut self, at: Pos) {
        let Some(obj) = self.editor.para_at(at).object_at(at.offset).cloned() else { return };
        let Some(eq) = obj.equation.as_deref().cloned() else { return };
        let orig = self.editor.para_at(at).clone();
        self.editor.set_selection(Selection { anchor: at, focus: Pos { offset: at.offset + OBJECT_CHAR.len_utf8(), ..at } });
        self.eq = Some(EqEdit { bar: EqBar::new(&eq.script), at, orig, old: Some(obj), base: eq });
        self.clamp_scroll();
        self.caret_on = true;
        self.dirty = true;
    }

    fn eq_object(&mut self, base: &Equation, script: &str, old: Option<&Arc<Object>>) -> Object {
        let mut eq = base.clone();
        eq.script = script.to_string();
        let lay = firefly_layout::layout_equation(&mut self.engine.fonts, script, eq.font_size as f32);
        let size = eq.font_size as f32;
        let (w, h) = (lay.width.max(size * 0.5), lay.height().max(size));
        let asc = if lay.height() >= size { lay.ascent } else { size * 0.85 };
        eq.width = w.round() as i32;
        eq.height = h.round() as i32;
        eq.baseline = ((asc / h) * 100.0).round().clamp(1.0, 100.0) as i32;
        match old {
            Some(o) => o.with_equation(eq),
            None => Object::new_equation(eq),
        }
    }

    fn eq_preview(&mut self) {
        let Some(e) = self.eq.as_ref() else { return };
        let (script, at, base, old) = (e.bar.field.effective(), e.at, e.base.clone(), e.old.clone());
        let mut p = e.orig.clone();
        if old.is_some() {
            let obj = self.eq_object(&base, &script, old.as_ref());
            let k = p.object_index(at.offset);
            p.replace_object(k, Arc::new(obj));
        } else if !script.trim().is_empty() {
            let obj = self.eq_object(&base, &script, None);
            let shape = p.shape_at(at.offset);
            p.insert_object(at.offset, Arc::new(obj), shape);
        }
        self.editor.swap_para_unrecorded(at, p);
        self.dirty = true;
        self.caret_on = true;
    }

    pub fn eq_commit(&mut self) {
        let Some(e) = self.eq.take() else { return };
        let script = e.bar.field.effective();
        self.editor.swap_para_unrecorded(e.at, e.orig.clone());
        let blank = script.trim().is_empty();
        match (&e.old, blank) {
            (Some(old), false) => {
                let same = old.equation.as_deref().is_some_and(|q| q.script == script);
                if !same {
                    let obj = self.eq_object(&e.base, &script, Some(old));
                    self.editor.replace_object(e.at, Arc::new(obj));
                }
                self.editor.set_selection(Selection::caret(Pos { offset: e.at.offset + OBJECT_CHAR.len_utf8(), ..e.at }));
            }
            (Some(_), true) => {
                self.editor.remove_object_at(e.at);
                self.editor.set_selection(Selection::caret(e.at));
            }
            (None, false) => {
                let obj = self.eq_object(&e.base, &script, None);
                self.editor.set_selection(Selection::caret(e.at));
                self.editor.insert_object(Arc::new(obj));
            }
            (None, true) => {}
        }
        self.clamp_scroll();
        self.after_edit();
    }

    pub fn eq_settle(&mut self) {
        if self.eq.is_some() {
            self.eq_commit();
        }
    }

    pub fn eq_cancel(&mut self) {
        let Some(e) = self.eq.take() else { return };
        self.editor.swap_para_unrecorded(e.at, e.orig);
        self.clamp_scroll();
        self.dirty = true;
        self.caret_on = true;
    }

    pub fn eq_type(&mut self, text: &str) {
        let Some(e) = self.eq.as_mut() else { return };
        e.bar.field.insert(text);
        self.eq_preview();
    }

    pub fn eq_set_preedit(&mut self, text: String) {
        let Some(e) = self.eq.as_mut() else { return };
        let f = &mut e.bar.field;
        if f.selection().is_some() && !text.is_empty() {
            f.delete_selection();
        }
        f.preedit = text;
        self.eq_preview();
    }

    pub fn eq_key(&mut self, key: FindKey, shift: bool) {
        let Some(e) = self.eq.as_mut() else { return };
        let f = &mut e.bar.field;
        let before = f.text.clone();
        match key {
            FindKey::Left => f.left(shift),
            FindKey::Right => f.right(shift),
            FindKey::Home => f.home(shift),
            FindKey::End => f.end(shift),
            FindKey::Backspace => f.backspace(),
            FindKey::Delete => f.delete(),
            FindKey::SelectAll => f.select_all(),
        }
        self.caret_on = true;
        if self.eq.as_ref().is_some_and(|e| e.bar.field.text != before) {
            self.eq_preview();
        }
    }

    pub fn eq_selected_text(&self) -> Option<String> {
        let e = self.eq.as_ref().filter(|e| e.bar.active)?;
        let s = e.bar.field.selected();
        (!s.is_empty()).then(|| s.to_string())
    }

    pub fn eq_cut_text(&mut self) -> Option<String> {
        let t = self.eq_selected_text()?;
        self.eq_key(FindKey::Delete, false);
        Some(t)
    }

    fn eq_hit(&mut self, x: f32, y: f32) -> Option<EqHit> {
        let (scale, width, top) = (self.scale, self.width as f32, self.eq_top());
        let Ui { eq, glyphs, engine, .. } = self;
        eq.as_ref()?.bar.hit(&mut Painter { glyphs, fonts: &mut engine.fonts }, scale, width, top, x, y)
    }

    pub(super) fn eq_hover(&mut self, x: f32, y: f32) -> bool {
        let hit = if self.in_eq_bar(y) { self.eq_hit(x, y) } else { None };
        match self.eq.as_mut() {
            Some(e) if e.bar.hover != hit => {
                e.bar.hover = hit;
                true
            }
            _ => false,
        }
    }

    pub fn eq_press(&mut self, x: f32, y: f32, extend: bool) {
        let hit = self.eq_hit(x, y);
        if let Some(e) = self.eq.as_mut() {
            e.bar.active = true;
        }
        match hit {
            Some(EqHit::Field) => {
                let (scale, width, top) = (self.scale, self.width as f32, self.eq_top());
                let Ui { eq, glyphs, engine, .. } = self;
                if let Some(e) = eq.as_mut() {
                    e.bar.click_field(&mut Painter { glyphs, fonts: &mut engine.fonts }, scale, width, top, x, extend);
                }
                self.caret_on = true;
            }
            Some(EqHit::Template(k)) => {
                if let Some(e) = self.eq.as_mut() {
                    e.bar.insert_template(k);
                }
                self.eq_preview();
            }
            Some(EqHit::Ok) => self.eq_commit(),
            Some(EqHit::Cancel) => self.eq_cancel(),
            None => {}
        }
    }

    pub(super) fn draw_eq_bar(&mut self, cv: &mut Canvas) {
        let (scale, width, top) = (self.scale, self.width as f32, self.eq_top());
        let caret_on = self.caret_on && self.focused;
        let Ui { eq, glyphs, engine, .. } = self;
        if let Some(e) = eq.as_ref() {
            e.bar.draw(cv, &mut Painter { glyphs, fonts: &mut engine.fonts }, scale, width, top, caret_on);
        }
    }

    pub(super) fn eq_caret_rect(&mut self) -> Option<(f32, f32, f32)> {
        if !self.eq_active() {
            return None;
        }
        let (scale, width, top) = (self.scale, self.width as f32, self.eq_top());
        let Ui { eq, glyphs, engine, .. } = self;
        eq.as_ref()?.bar.caret_rect(&mut Painter { glyphs, fonts: &mut engine.fonts }, scale, width, top)
    }
}

#[cfg(test)]
mod tests {
    use firefly_layout::FontSystem;
    use firefly_model::Document;

    use super::*;

    fn equations(ui: &Ui) -> Vec<String> {
        ui.editor
            .doc
            .sections
            .iter()
            .flat_map(|s| &s.paras)
            .flat_map(|p| p.objects())
            .filter_map(|o| o.equation.as_ref().map(|e| e.script.clone()))
            .collect()
    }

    #[test]
    fn equation_bar_previews_live_and_commits_once() {
        let mut ui = Ui::new(Document::new(), FontSystem::new());
        ui.set_viewport(1100, 700, 1.0);
        ui.type_text("값: ");
        ui.eq_open();
        assert!(ui.eq_active());
        ui.eq_type("a over b");
        assert_eq!(equations(&ui), ["a over b"], "미리 보기가 문서에 들어가야 한다");
        ui.eq_commit();
        assert!(ui.eq.is_none());
        assert_eq!(equations(&ui), ["a over b"]);
        let eq = ui.editor.doc.sections[0].paras[0].objects()[0].equation.clone().unwrap();
        assert!(eq.width > 500 && eq.height > 1500, "{eq:?}");
        assert!((55..80).contains(&eq.baseline), "{}", eq.baseline);
        ui.editor.undo();
        assert!(equations(&ui).is_empty());
        assert_eq!(ui.editor.doc.sections[0].paras[0].text(), "값: ");
        ui.editor.redo();
        assert_eq!(equations(&ui), ["a over b"]);
        ui.editor.set_selection(Selection { anchor: Pos::new(0, 0, "값: ".len()), focus: Pos::new(0, 0, "값: ".len() + 3) });
        ui.eq_open();
        assert_eq!(ui.eq.as_ref().unwrap().bar.field.text, "a over b");
        ui.eq_key(FindKey::SelectAll, false);
        ui.eq_type("sqrt x");
        assert_eq!(equations(&ui), ["sqrt x"]);
        ui.eq_cancel();
        assert_eq!(equations(&ui), ["a over b"]);
        ui.editor.set_selection(Selection { anchor: Pos::new(0, 0, "값: ".len()), focus: Pos::new(0, 0, "값: ".len() + 3) });
        ui.eq_open();
        ui.eq_key(FindKey::End, false);
        ui.eq_type(" + 1");
        ui.eq_commit();
        assert_eq!(equations(&ui), ["a over b + 1"]);
        ui.editor.undo();
        assert_eq!(equations(&ui), ["a over b"]);
    }
}
