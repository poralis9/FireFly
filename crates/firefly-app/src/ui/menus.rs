use std::sync::Arc;

use firefly_model::{Bullet, ColumnDef, Heading, HeadingKind, NumFormat, Numbering, Object, ObjectKind, ParaHead, Pos};

use super::{Canvas, Cmd, FileCmd, Painter, TableOp, Ui};
use crate::menu::{self, Act, MENUS};
use crate::sheet::SheetKind;

fn with_count(old: ColumnDef, n: u8) -> ColumnDef {
    if n <= 1 {
        ColumnDef::default()
    } else {
        ColumnDef::even(n, if old.count > 1 { old.gap } else { firefly_model::mm(8.0) }, old.line)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuKey {
    Up,
    Down,
    Left,
    Right,
}

impl Ui {
    pub(super) fn menu_h(&self) -> f32 {
        menu::bar_height(self.scale)
    }

    pub(super) fn chrome_h(&self) -> f32 {
        self.menu_h() + super::toolbar_height(self.scale)
    }

    pub fn menu_is_open(&self) -> bool {
        self.menu.open.is_some()
    }

    pub fn menu_close(&mut self) {
        self.menu.open = None;
        self.menu.hover_item = None;
    }

    fn menu_painter_args(&self) -> (f32, f32) {
        (self.scale, self.width as f32)
    }

    pub fn menu_press(&mut self, x: f32, y: f32) -> (bool, Option<FileCmd>) {
        let (sc, w) = self.menu_painter_args();
        let (title, item, inside) = {
            let Ui { menu, glyphs, engine, .. } = self;
            let mut p = Painter { glyphs, fonts: &mut engine.fonts };
            (menu.title_at(&mut p, sc, w, x, y), menu.item_at(&mut p, sc, w, x, y), menu.in_dropdown(&mut p, sc, w, x, y))
        };
        if let Some(t) = title {
            self.popup = None;
            self.close_panel();
            self.close_sheet();
            self.menu.open = if self.menu.open == Some(t) { None } else { Some(t) };
            self.menu.hover_item = None;
            return (true, None);
        }
        if let Some((_, act)) = item {
            if self.act_enabled(act) {
                return (true, self.run_act(act));
            }
            return (true, None);
        }
        if inside {
            return (true, None);
        }
        let was_open = self.menu.open.is_some();
        self.menu_close();
        (was_open, None)
    }

    pub(super) fn menu_hover(&mut self, x: f32, y: f32) -> bool {
        let (sc, w) = self.menu_painter_args();
        let (title, item) = {
            let Ui { menu, glyphs, engine, .. } = self;
            let mut p = Painter { glyphs, fonts: &mut engine.fonts };
            (menu.title_at(&mut p, sc, w, x, y), menu.item_at(&mut p, sc, w, x, y))
        };
        let mut changed = title != self.menu.hover_title;
        self.menu.hover_title = title;
        if let (Some(t), Some(open)) = (title, self.menu.open) {
            if t != open {
                self.menu.open = Some(t);
                self.menu.hover_item = None;
                changed = true;
            }
        }
        let k = item.map(|(k, _)| k);
        if self.menu.open.is_some() && k != self.menu.hover_item && (k.is_some() || title.is_none()) {
            self.menu.hover_item = k;
            changed = true;
        }
        changed
    }

    pub fn menu_key(&mut self, key: MenuKey) {
        match key {
            MenuKey::Down | MenuKey::Up => {
                self.menu.hover_item = self.menu.step(if key == MenuKey::Down { 1 } else { -1 });
            }
            MenuKey::Left | MenuKey::Right => {
                if let Some(i) = self.menu.open {
                    let n = MENUS.len();
                    self.menu.open = Some(if key == MenuKey::Right { (i + 1) % n } else { (i + n - 1) % n });
                    self.menu.hover_item = None;
                }
            }
        }
    }

    pub fn menu_enter(&mut self) -> Option<FileCmd> {
        let act = self.menu.hover_item.and_then(|k| self.menu.act_of(k))?;
        if self.act_enabled(act) { self.run_act(act) } else { None }
    }

    pub fn menu_open_first(&mut self) {
        self.popup = None;
        self.close_panel();
        self.close_sheet();
        self.menu.open = Some(0);
        self.menu.hover_item = self.menu.step(1);
    }

    pub(super) fn draw_menu(&mut self, cv: &mut Canvas) {
        let (sc, w) = self.menu_painter_args();
        let enabled: Vec<(Act, bool)> = MENUS
            .iter()
            .flat_map(|m| m.entries.iter())
            .filter_map(|e| if let menu::Entry::Item(a, ..) = e { Some((*a, self.act_enabled(*a))) } else { None })
            .collect();
        let Ui { menu, glyphs, engine, .. } = self;
        let ok = |a: Act| enabled.iter().find(|(x, _)| *x == a).is_none_or(|(_, e)| *e);
        menu.draw(cv, &mut Painter { glyphs, fonts: &mut engine.fonts }, sc, w, &ok);
    }

    fn act_enabled(&self, act: Act) -> bool {
        match act {
            Act::Undo => self.editor.can_undo(),
            Act::Redo => self.editor.can_redo(),
            Act::Cut | Act::Copy => !self.editor.selection().is_collapsed(),
            Act::TableRowAbove
            | Act::TableRowBelow
            | Act::TableColLeft
            | Act::TableColRight
            | Act::TableDeleteRow
            | Act::TableDeleteCol
            | Act::TableMerge
            | Act::TableSplit
            | Act::TableDelete => self.table_ctx().is_some(),
            Act::FindNext | Act::FindPrev => self.find.as_ref().is_some_and(|f| !f.query.text.is_empty()),
            Act::ListOff | Act::LevelDown | Act::LevelUp => self.list_kind() != HeadingKind::None,
            Act::ColumnLine => self.columns_here().count > 1,
            Act::Sheet(crate::sheet::SheetKind::Border) => self.table_ctx().is_some(),
            Act::CellBlock => self.table_ctx().is_some() || self.cell_sel.is_some(),
            Act::Caption(super::CaptionOp::Insert) => self.caption_target().is_some(),
            Act::Caption(_) => self.caption_target().is_some_and(|at| self.editor.para_at(at).object_at(at.offset).is_some_and(|o| o.caption.is_some())),
            Act::DrawingMenu => self.selected_drawing().is_some(),
            _ => true,
        }
    }

    fn zoom_fit(&mut self, whole_page: bool) {
        self.ensure_layout();
        let Some(page) = self.layout.pages.first() else { return };
        let unit = self.scale * 96.0 / 7200.0;
        let by_width = (self.width as f32 - 2.0 * self.side_margin()) / (self.max_page_w.max(page.width) * unit);
        let zoom = if whole_page {
            by_width.min((self.view_h() - 2.0 * self.side_margin()) / (page.height * unit))
        } else {
            by_width
        };
        self.set_zoom(zoom, None);
        self.scroll_x = 0.0;
    }

    fn indent(&mut self, dir: i32) {
        self.format_para(move |p| p.margin_left = (p.margin_left + dir * 1000).max(0));
    }

    pub fn list_kind(&self) -> HeadingKind {
        self.editor.doc.para_shape(self.editor.current_para_shape()).heading.kind
    }

    pub fn toggle_list(&mut self, kind: HeadingKind) {
        let off = self.list_kind() == kind;
        let doc = &mut self.editor.doc;
        match kind {
            HeadingKind::Number if doc.numberings.is_empty() => doc.numberings.push(Numbering::outline()),
            HeadingKind::Bullet if doc.bullets.is_empty() => {
                doc.bullets.push(Bullet { head: ParaHead::new(NumFormat::Symbol, "●"), checked: None })
            }
            _ => {}
        }
        self.format_para(move |p| {
            p.heading = if off {
                Heading::default()
            } else {
                Heading { kind, id: 1, level: if p.heading.kind == HeadingKind::None { 0 } else { p.heading.level } }
            };
        });
    }

    pub fn set_columns(&mut self, n: u8) {
        self.edit_columns(false, |old| with_count(old, n));
    }

    pub fn set_section_columns(&mut self, n: u8) {
        self.edit_columns(true, |old| with_count(old, n));
    }

    pub fn toggle_column_line(&mut self) {
        if self.columns_here().count > 1 {
            self.edit_columns(false, |old| ColumnDef { line: !old.line, ..old });
        }
    }

    pub fn columns_here(&self) -> ColumnDef {
        let c = self.editor.caret();
        let sec = &self.editor.doc.sections[self.current_section()];
        let upto = if c.story.is_some() { 0 } else { c.para + 1 };
        let mut cols = sec.page.columns;
        for p in sec.paras.iter().take(upto) {
            for o in p.objects() {
                if let ObjectKind::Columns(def) = o.kind {
                    cols = def;
                }
            }
        }
        cols
    }

    pub(super) fn edit_columns(&mut self, whole: bool, f: impl FnOnce(ColumnDef) -> ColumnDef) {
        let c = self.editor.caret();
        let si = self.current_section();
        let old = if whole { self.editor.doc.sections[si].page.columns } else { self.columns_here() };
        let new = f(old);
        if new == old {
            return;
        }
        let here = (!whole && c.story.is_none()).then(|| Pos::new(si, c.para, 0));
        let own = here.and_then(|p| {
            self.editor
                .para_at(p)
                .objects_with_offsets()
                .find(|(_, o)| matches!(o.kind, ObjectKind::Columns(_)))
                .map(|(offset, _)| Pos { offset, ..p })
        });
        self.editor.seal();
        match (here, own) {
            (_, Some(at)) => self.editor.replace_object(at, Arc::new(Object::new(ObjectKind::Columns(new)))),
            (Some(p), None) if p.para > 0 => {
                self.editor.insert_object_at(p, Arc::new(Object::new(ObjectKind::Columns(new))));
            }
            _ => {
                let mut page = self.editor.doc.sections[si].page;
                page.columns = new;
                self.editor.set_page(si, page);
            }
        }
        self.editor.seal();
        self.after_edit();
    }

    pub fn clear_list(&mut self) {
        self.format_para(|p| p.heading = Heading::default());
    }

    pub fn change_level(&mut self, down: bool) {
        if self.list_kind() == HeadingKind::None {
            return;
        }
        self.format_para(move |p| {
            if p.heading.kind != HeadingKind::None {
                p.heading.level = if down { (p.heading.level + 1).min(6) } else { p.heading.level.saturating_sub(1) };
            }
        });
    }

    pub fn run_act(&mut self, act: Act) -> Option<FileCmd> {
        self.menu_close();
        if act != Act::InsertEquation {
            self.eq_settle();
        }
        match act {
            Act::New => return Some(FileCmd::New),
            Act::Open => return Some(FileCmd::Open),
            Act::Save => return Some(FileCmd::Save),
            Act::SaveAs => return Some(FileCmd::SaveAs),
            Act::Print => return Some(FileCmd::Print),
            Act::ExportPdf => return Some(FileCmd::ExportPdf),
            Act::Quit => return Some(FileCmd::Quit),
            Act::Cut => return Some(FileCmd::Cut),
            Act::Copy => return Some(FileCmd::Copy),
            Act::Paste => return Some(FileCmd::Paste),
            Act::InsertPicture => return Some(FileCmd::Picture),
            Act::Undo => self.undo(),
            Act::Redo => self.redo(),
            Act::SelectAll => self.select_all(),
            Act::Find => self.find_open(false),
            Act::Replace => self.find_open(true),
            Act::FindNext => self.find_next(1),
            Act::FindPrev => self.find_next(-1),
            Act::ZoomIn => self.set_zoom(self.zoom * 1.1, None),
            Act::ZoomOut => self.set_zoom(self.zoom / 1.1, None),
            Act::Zoom100 => self.set_zoom(1.0, None),
            Act::ZoomWidth => self.zoom_fit(false),
            Act::ZoomPage => self.zoom_fit(true),
            Act::InsertTable => self.exec(Cmd::Table).map_or((), |_| ()),
            Act::InsertShape(kind) => self.start_shape_tool(kind),
            Act::DrawingMenu => {
                if self.selected_drawing().is_some() {
                    self.open_popup(crate::widgets::PopupKind::DrawingMenu);
                }
            }
            Act::InsertFootnote => self.insert_footnote(),
            Act::InsertEquation => self.eq_open(),
            Act::InsertPageNumCode => self.insert_num_code(firefly_model::NumKind::Page),
            Act::InsertTotalPagesCode => self.insert_num_code(firefly_model::NumKind::TotalPages),
            Act::PageBreak => self.page_break(),
            Act::ColumnBreak => self.column_break(),
            Act::CharFormat => self.toggle_sheet(SheetKind::Char),
            Act::ParaFormat => self.toggle_sheet(SheetKind::Para),
            Act::Styles => self.exec(Cmd::Style).map_or((), |_| ()),
            Act::PageSetup => self.exec(Cmd::Page).map_or((), |_| ()),
            Act::IndentMore => self.indent(1),
            Act::IndentLess => self.indent(-1),
            Act::ListNumber => self.toggle_list(HeadingKind::Number),
            Act::ListBullet => self.toggle_list(HeadingKind::Bullet),
            Act::ListOff => self.clear_list(),
            Act::LevelDown => self.change_level(true),
            Act::LevelUp => self.change_level(false),
            Act::Columns(n) => self.set_columns(n),
            Act::ColumnLine => self.toggle_column_line(),
            Act::Sheet(kind) => self.toggle_sheet(kind),
            Act::Caption(op) => self.caption_op(op),
            Act::WordCount => self.show_word_count(),
            Act::TableRowAbove => self.table_op(TableOp::RowAbove),
            Act::TableRowBelow => self.table_op(TableOp::RowBelow),
            Act::TableColLeft => self.table_op(TableOp::ColLeft),
            Act::TableColRight => self.table_op(TableOp::ColRight),
            Act::TableDeleteRow => self.table_op(TableOp::DeleteRow),
            Act::TableDeleteCol => self.table_op(TableOp::DeleteCol),
            Act::TableMerge => self.table_op(TableOp::Merge),
            Act::CellBlock => {
                self.cell_block();
            }
            Act::TableSplit => self.table_op(TableOp::Split),
            Act::TableDelete => self.table_op(TableOp::DeleteTable),
        }
        self.caret_on = true;
        None
    }

    fn show_word_count(&mut self) {
        let c = self.editor.count_text();
        let group = |n: usize| {
            let s = n.to_string();
            let mut out = String::new();
            for (i, ch) in s.chars().enumerate() {
                if i > 0 && (s.len() - i) % 3 == 0 {
                    out.push(',');
                }
                out.push(ch);
            }
            out
        };
        self.dialog = Some(super::Dialog {
            message: "글자 수".into(),
            detail: format!(
                "공백 포함 {} · 공백 제외 {} · 낱말 {} · 문단 {}",
                group(c.chars),
                group(c.chars_no_space),
                group(c.words),
                group(c.paragraphs)
            ),
            buttons: vec!["확인"],
            hover: None,
        });
    }
}

#[cfg(test)]
mod tests {
    use firefly_layout::FontSystem;
    use firefly_model::Document;

    use super::*;

    fn ui() -> Ui {
        let mut ui = Ui::new(Document::new(), FontSystem::new());
        ui.set_viewport(1000, 700, 1.0);
        ui.type_text("가나다 라마바");
        ui
    }

    #[test]
    fn menu_opens_switches_and_runs_an_act() {
        let mut ui = ui();
        assert!(!ui.menu_is_open());
        ui.menu_open_first();
        assert!(ui.menu_is_open());
        ui.menu_key(MenuKey::Right);
        assert_eq!(ui.menu.open, Some(1));
        ui.menu_key(MenuKey::Down);
        assert_eq!(ui.menu.act_of(ui.menu.hover_item.unwrap()), Some(Act::Undo));
        let before = ui.editor.doc.sections[0].paras[0].text().to_string();
        ui.menu_enter();
        assert!(!ui.menu_is_open());
        assert_ne!(ui.editor.doc.sections[0].paras[0].text(), before);
    }

    #[test]
    fn acts_open_the_panels_and_the_find_bar() {
        let mut ui = ui();
        ui.run_act(Act::CharFormat);
        assert!(ui.sheet_open());
        ui.run_act(Act::ParaFormat);
        assert!(ui.sheet_open());
        ui.close_sheet();
        ui.run_act(Act::Replace);
        assert!(ui.find_active());
        assert!(ui.find_h() > 0.0);
        ui.run_act(Act::IndentMore);
        assert_eq!(ui.editor.doc.para_shape(ui.editor.current_para_shape()).margin_left, 1000);
        ui.run_act(Act::IndentLess);
        ui.run_act(Act::IndentLess);
        assert_eq!(ui.editor.doc.para_shape(ui.editor.current_para_shape()).margin_left, 0);
    }

    #[test]
    fn the_style_list_applies_a_document_style_to_the_paragraph() {
        let mut ui = ui();
        ui.run_act(Act::Styles);
        assert_eq!(ui.popup_kind(), Some(crate::widgets::PopupKind::Styles));
        let rows = ui.popup_rows();
        assert!(rows.len() >= 2, "{rows:?}");
        ui.choose(1, &rows);
        assert_eq!(ui.editor.para_at(ui.editor.caret()).style, 1);
        assert!(ui.popup_kind().is_none());
    }

    fn head_texts(ui: &mut Ui) -> Vec<Option<String>> {
        ui.ensure_layout();
        (0..ui.editor.doc.sections[0].paras.len())
            .map(|p| ui.layout.place(0, p).layout.head.as_ref().map(|h| h.text.clone()))
            .collect()
    }

    #[test]
    fn number_and_bullet_lists_toggle_and_change_level() {
        let mut ui = ui();
        ui.type_text("\n둘째\n셋째");
        ui.editor.set_selection(firefly_model::Selection {
            anchor: firefly_model::Pos::new(0, 1, 0),
            focus: firefly_model::Pos::new(0, 2, 0),
        });
        assert!(ui.act_enabled(Act::ListNumber) && !ui.act_enabled(Act::LevelDown));
        ui.run_act(Act::ListNumber);
        let s = |t: &str| Some(t.to_string());
        assert_eq!(head_texts(&mut ui), [None, s("1."), s("2.")]);
        ui.editor.set_selection(firefly_model::Selection::caret(firefly_model::Pos::new(0, 2, 0)));
        assert!(ui.act_enabled(Act::LevelDown));
        ui.tab(false);
        assert_eq!(head_texts(&mut ui), [None, s("1."), s("가.")]);
        ui.tab(true);
        assert_eq!(head_texts(&mut ui), [None, s("1."), s("2.")]);
        ui.run_act(Act::ListNumber);
        assert_eq!(head_texts(&mut ui), [None, s("1."), None]);
        ui.run_act(Act::ListBullet);
        assert_eq!(head_texts(&mut ui), [None, s("1."), s("●")]);
        ui.run_act(Act::ListOff);
        assert_eq!(head_texts(&mut ui), [None, s("1."), None]);
        ui.undo();
        assert_eq!(head_texts(&mut ui), [None, s("1."), s("●")]);
        ui.editor.set_selection(firefly_model::Selection::caret(firefly_model::Pos::new(0, 0, 0)));
        ui.tab(false);
        assert!(ui.editor.doc.sections[0].paras[0].text().starts_with('\t'));
    }

    #[test]
    fn zoom_fit_makes_the_page_fit_the_window() {
        let mut ui = ui();
        ui.run_act(Act::ZoomWidth);
        let w = ui.zoom();
        ui.run_act(Act::ZoomPage);
        assert!(ui.zoom() <= w);
        ui.run_act(Act::Zoom100);
        assert_eq!(ui.zoom(), 1.0);
    }

    #[test]
    fn table_acts_need_the_cursor_in_a_table() {
        let mut ui = ui();
        assert!(!ui.act_enabled(Act::TableRowAbove));
        ui.insert_table(2, 2);
        assert!(ui.act_enabled(Act::TableRowAbove));
        ui.run_act(Act::TableRowBelow);
        let t = ui.editor.table_at(ui.table_ctx().unwrap().0).unwrap();
        assert_eq!(t.rows, 3);
    }

    #[test]
    fn word_count_dialog_shows_counts() {
        let mut ui = ui();
        ui.run_act(Act::WordCount);
        let d = ui.dialog.as_ref().unwrap();
        assert!(d.detail.contains("공백 포함 7"), "{}", d.detail);
        assert!(d.detail.contains("공백 제외 6"), "{}", d.detail);
        assert!(d.detail.contains("낱말 2"), "{}", d.detail);
    }
}
