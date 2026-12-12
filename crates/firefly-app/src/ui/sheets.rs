use firefly_model::{Align, LatinBreak, LineShape, LineSpacing, NonLatinBreak, ParaShape, Script, ShadowKind, Underline, UnderlinePos};
use firefly_model::{CharShape, Strikeout};

use super::{Canvas, Painter, Ui};
use crate::sheet::{self, Item, Sheet, SheetKind, Slot, Val, chr, para};

const ALIGN_ORDER: [Align; 6] =
    [Align::Justify, Align::Left, Align::Right, Align::Center, Align::Distribute, Align::DistributeSpace];

pub fn read_para(ps: &ParaShape, id: u8) -> Option<Val> {
    let pt = |v: i32| Val::Num(v as f32 / 100.0);
    Some(match id {
        para::ALIGN => Val::Pick(ALIGN_ORDER.iter().position(|&a| a == ps.align)?),
        para::LEFT => pt(ps.margin_left),
        para::RIGHT => pt(ps.margin_right),
        para::INDENT => pt(ps.indent),
        para::BEFORE => pt(ps.space_before),
        para::AFTER => pt(ps.space_after),
        para::SPACING_KIND => Val::Pick(match ps.line_spacing {
            LineSpacing::Percent(_) => 0,
            LineSpacing::Fixed(_) => 1,
            LineSpacing::BetweenLines(_) => 2,
            LineSpacing::AtLeast(_) => 3,
        }),
        para::SPACING_VALUE => match ps.line_spacing {
            LineSpacing::Percent(p) => Val::Num(p as f32),
            LineSpacing::Fixed(v) | LineSpacing::BetweenLines(v) | LineSpacing::AtLeast(v) => pt(v),
        },
        para::BREAK_KO => Val::Pick(usize::from(ps.non_latin_break == NonLatinBreak::Char)),
        para::BREAK_EN => Val::Pick(match ps.latin_break {
            LatinBreak::KeepWord => 0,
            LatinBreak::Hyphenation => 1,
            LatinBreak::BreakWord => 2,
        }),
        para::WIDOW => Val::Flag(ps.widow_orphan),
        para::KEEP_NEXT => Val::Flag(ps.keep_with_next),
        para::KEEP_LINES => Val::Flag(ps.keep_lines),
        para::PAGE_BEFORE => Val::Flag(ps.page_break_before),
        _ => return None,
    })
}

pub fn write_para(ps: &mut ParaShape, id: u8, v: Val) {
    let hu = |x: f32| (x * 100.0).round() as i32;
    match (id, v) {
        (para::ALIGN, Val::Pick(i)) => ps.align = ALIGN_ORDER[i.min(5)],
        (para::LEFT, Val::Num(x)) => ps.margin_left = hu(x).max(0),
        (para::RIGHT, Val::Num(x)) => ps.margin_right = hu(x).max(0),
        (para::INDENT, Val::Num(x)) => ps.indent = hu(x),
        (para::BEFORE, Val::Num(x)) => ps.space_before = hu(x).max(0),
        (para::AFTER, Val::Num(x)) => ps.space_after = hu(x).max(0),
        (para::SPACING_KIND, Val::Pick(i)) => {
            let cur = match ps.line_spacing {
                LineSpacing::Percent(p) => p as f32,
                LineSpacing::Fixed(v) | LineSpacing::BetweenLines(v) | LineSpacing::AtLeast(v) => v as f32 / 100.0,
            };
            ps.line_spacing = match i {
                0 => LineSpacing::Percent(if matches!(ps.line_spacing, LineSpacing::Percent(_)) { cur as i32 } else { 160 }),
                1 => LineSpacing::Fixed(if matches!(ps.line_spacing, LineSpacing::Fixed(_)) { hu(cur) } else { 1500 }),
                2 => LineSpacing::BetweenLines(if matches!(ps.line_spacing, LineSpacing::BetweenLines(_)) { hu(cur) } else { 300 }),
                _ => LineSpacing::AtLeast(if matches!(ps.line_spacing, LineSpacing::AtLeast(_)) { hu(cur) } else { 1500 }),
            };
        }
        (para::SPACING_VALUE, Val::Num(x)) => {
            ps.line_spacing = match ps.line_spacing {
                LineSpacing::Percent(_) => LineSpacing::Percent(x.round().clamp(10.0, 500.0) as i32),
                LineSpacing::Fixed(_) => LineSpacing::Fixed(hu(x).max(100)),
                LineSpacing::BetweenLines(_) => LineSpacing::BetweenLines(hu(x).max(0)),
                LineSpacing::AtLeast(_) => LineSpacing::AtLeast(hu(x).max(100)),
            };
        }
        (para::BREAK_KO, Val::Pick(i)) => ps.non_latin_break = if i == 1 { NonLatinBreak::Char } else { NonLatinBreak::Word },
        (para::BREAK_EN, Val::Pick(i)) => {
            ps.latin_break = [LatinBreak::KeepWord, LatinBreak::Hyphenation, LatinBreak::BreakWord][i.min(2)]
        }
        (para::WIDOW, Val::Flag(b)) => ps.widow_orphan = b,
        (para::KEEP_NEXT, Val::Flag(b)) => ps.keep_with_next = b,
        (para::KEEP_LINES, Val::Flag(b)) => ps.keep_lines = b,
        (para::PAGE_BEFORE, Val::Flag(b)) => ps.page_break_before = b,
        _ => {}
    }
}

pub fn read_char(cs: &CharShape, id: u8) -> Option<Val> {
    Some(match id {
        chr::SIZE => Val::Num(cs.height as f32 / 100.0),
        chr::RATIO => Val::Num(cs.ratio[0] as f32),
        chr::SPACING => Val::Num(cs.spacing[0] as f32),
        chr::OFFSET => Val::Num(cs.offset[0] as f32),
        chr::BOLD => Val::Flag(cs.bold),
        chr::ITALIC => Val::Flag(cs.italic),
        chr::UNDERLINE => Val::Flag(cs.underline.is_some()),
        chr::STRIKE => Val::Flag(cs.strikeout.is_some()),
        chr::SUPER => Val::Flag(cs.script == Script::Super),
        chr::SUB => Val::Flag(cs.script == Script::Sub),
        chr::SHADOW => Val::Flag(cs.shadow.kind != ShadowKind::None),
        chr::KERNING => Val::Flag(cs.use_kerning),
        _ => return None,
    })
}

pub fn write_char(cs: &mut CharShape, id: u8, v: Val) {
    match (id, v) {
        (chr::SIZE, Val::Num(x)) => cs.height = (x * 100.0).round().clamp(100.0, 409_600.0) as i32,
        (chr::RATIO, Val::Num(x)) => cs.ratio = [x.round().clamp(50.0, 200.0) as u8; 7],
        (chr::SPACING, Val::Num(x)) => cs.spacing = [x.round().clamp(-50.0, 50.0) as i8; 7],
        (chr::OFFSET, Val::Num(x)) => cs.offset = [x.round().clamp(-100.0, 100.0) as i8; 7],
        (chr::BOLD, Val::Flag(b)) => cs.bold = b,
        (chr::ITALIC, Val::Flag(b)) => cs.italic = b,
        (chr::UNDERLINE, Val::Flag(b)) => {
            cs.underline = b.then_some(Underline { pos: UnderlinePos::Bottom, shape: LineShape::Solid, color: cs.text_color })
        }
        (chr::STRIKE, Val::Flag(b)) => cs.strikeout = b.then_some(Strikeout { shape: LineShape::Solid, color: cs.text_color }),
        (chr::SUPER, Val::Flag(b)) => cs.script = if b { Script::Super } else { Script::Normal },
        (chr::SUB, Val::Flag(b)) => cs.script = if b { Script::Sub } else { Script::Normal },
        (chr::SHADOW, Val::Flag(b)) => cs.shadow.kind = if b { ShadowKind::Drop } else { ShadowKind::None },
        (chr::KERNING, Val::Flag(b)) => cs.use_kerning = b,
        _ => {}
    }
}

impl Ui {
    #[cfg(test)]
    pub fn sheet_open(&self) -> bool {
        self.sheet.is_some()
    }

    pub fn toggle_sheet(&mut self, kind: SheetKind) {
        if self.sheet.as_ref().is_some_and(|s| s.kind == kind) {
            self.close_sheet();
            return;
        }
        self.close_sheet();
        self.close_page_panel();
        self.popup = None;
        let y = self.doc_top() + 2.0 * self.scale;
        self.sheet = Some(Sheet::new(kind, 6.0 * self.scale, y));
    }

    pub fn close_sheet(&mut self) {
        self.commit_sheet_edit();
        if self.sheet.take().is_some() {
            self.editor.seal();
        }
    }

    pub(super) fn sheet_value(&self, kind: SheetKind, id: u8) -> Option<Val> {
        match kind {
            SheetKind::Para => read_para(self.editor.doc.para_shape(self.editor.current_para_shape()), id),
            SheetKind::Char => read_char(self.editor.doc.char_shape(self.editor.typing_shape()), id),
            SheetKind::Border => self.border_value(id),
            SheetKind::Tabs => self.tabs_value(id),
            SheetKind::Numbering => self.numbering_value(id),
            SheetKind::Columns => self.columns_value(id),
        }
    }

    fn sheet_write(&mut self, id: u8, v: Val) {
        let Some(kind) = self.sheet.as_ref().map(|s| s.kind) else { return };
        match kind {
            SheetKind::Para => self.format_para(move |p| write_para(p, id, v)),
            SheetKind::Char => self.format_char(move |c| write_char(c, id, v)),
            SheetKind::Border => self.border_write(id, v),
            SheetKind::Tabs => self.tabs_write(id, v),
            SheetKind::Numbering => self.numbering_write(id, v),
            SheetKind::Columns => self.columns_write(id, v),
        }
        self.dirty = true;
    }

    fn commit_sheet_edit(&mut self) {
        let Some(s) = self.sheet.as_mut() else { return };
        let value = s.edited_value();
        s.editing = None;
        if let Some((id, v)) = value {
            self.sheet_set_num(id, v);
        }
    }

    fn sheet_set_num(&mut self, id: u8, v: f32) {
        let Some(kind) = self.sheet.as_ref().map(|s| s.kind) else { return };
        if let Some(Item::Num { min, max, .. }) = sheet::def(kind, id).map(|d| d.item) {
            self.sheet_write(id, Val::Num(v.clamp(min, max)));
        }
    }

    pub(super) fn sheet_click(&mut self, x: f32, y: f32) -> bool {
        let (sc, w) = (self.scale, self.width as f32);
        let Some(s) = self.sheet.as_ref() else { return false };
        if !s.frame(sc, w).contains(x, y) {
            self.close_sheet();
            return false;
        }
        let slot = s.slot_at(sc, w, x, y);
        let kind = s.kind;
        if !matches!(slot.and_then(|sl| sheet::def(kind, sl.id)).map(|d| d.item), Some(Item::Num { .. })) {
            self.commit_sheet_edit();
        }
        let Some(Slot { id, option }) = slot else { return true };
        match sheet::def(kind, id).map(|d| d.item) {
            Some(Item::Pick(_)) => self.sheet_write(id, Val::Pick(option)),
            Some(Item::Flag) => {
                let on = self.sheet_value(kind, id) == Some(Val::Flag(true));
                self.sheet_write(id, Val::Flag(!on));
            }
            Some(Item::Num { .. }) => {
                if !self.sheet.as_ref().is_some_and(|s| s.editing.as_ref().is_some_and(|e| e.0 == id)) {
                    self.commit_sheet_edit();
                    if let Some(s) = self.sheet.as_mut() {
                        s.editing = Some((id, String::new(), true));
                    }
                }
            }
            None => {}
        }
        true
    }

    pub(super) fn sheet_wheel(&mut self, x: f32, y: f32, lines: i32, fine: bool) -> bool {
        let (sc, w) = (self.scale, self.width as f32);
        let Some(s) = self.sheet.as_ref() else { return false };
        if !s.frame(sc, w).contains(x, y) {
            return false;
        }
        let kind = s.kind;
        if let Some(slot) = s.slot_at(sc, w, x, y) {
            self.sheet_step(kind, slot.id, -lines.signum(), fine);
        }
        true
    }

    fn sheet_step(&mut self, kind: SheetKind, id: u8, dir: i32, fine: bool) {
        self.commit_sheet_edit();
        let Some(Item::Num { step, dec, .. }) = sheet::def(kind, id).map(|d| d.item) else { return };
        let Some(Val::Num(cur)) = self.sheet_value(kind, id) else { return };
        let step = if fine { (step / 10.0).max(10f32.powi(-(dec as i32))) } else { step };
        let scale = 10f32.powi(dec as i32);
        let next = ((cur + dir as f32 * step) * scale).round() / scale;
        self.sheet_set_num(id, next);
    }

    pub fn sheet_type(&mut self, text: &str) {
        let Some((_, buf, fresh)) = self.sheet.as_mut().and_then(|s| s.editing.as_mut()) else { return };
        let ok: String = text.chars().filter(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '-')).collect();
        if ok.is_empty() {
            return;
        }
        if *fresh {
            buf.clear();
            *fresh = false;
        }
        if buf.len() < 8 {
            buf.push_str(&ok);
        }
    }

    pub fn sheet_backspace(&mut self) {
        if let Some((_, buf, fresh)) = self.sheet.as_mut().and_then(|s| s.editing.as_mut()) {
            if *fresh {
                buf.clear();
                *fresh = false;
            } else {
                buf.pop();
            }
        }
    }

    pub fn sheet_commit(&mut self, step: Option<i32>) {
        let Some(s) = self.sheet.as_ref() else { return };
        let Some(id) = s.editing.as_ref().map(|e| e.0) else { return };
        let ids = s.num_ids();
        self.commit_sheet_edit();
        if let (Some(d), Some(s)) = (step, self.sheet.as_mut()) {
            let at = ids.iter().position(|&i| i == id).unwrap_or(0) as i32;
            let n = ids.len() as i32;
            let next = ids[(((at + d) % n + n) % n) as usize];
            s.editing = Some((next, String::new(), true));
        }
    }

    pub fn sheet_arrow(&mut self, dir: i32) {
        let Some(s) = self.sheet.as_ref() else { return };
        let (kind, id) = (s.kind, s.editing.as_ref().map(|e| e.0));
        if let Some(id) = id {
            self.sheet_step(kind, id, dir, false);
            if let Some(s) = self.sheet.as_mut() {
                s.editing = Some((id, String::new(), true));
            }
        }
    }

    pub fn sheet_escape(&mut self) {
        match self.sheet.as_mut() {
            Some(s) if s.editing.is_some() => s.editing = None,
            _ => self.close_sheet(),
        }
    }

    pub(super) fn sheet_hover(&mut self, x: f32, y: f32) -> bool {
        let (sc, w) = (self.scale, self.width as f32);
        let Some(s) = self.sheet.as_mut() else { return false };
        let hv = s.slot_at(sc, w, x, y);
        let changed = hv != s.hover;
        s.hover = hv;
        changed
    }

    pub(super) fn over_sheet(&self, x: f32, y: f32) -> bool {
        self.sheet.as_ref().is_some_and(|s| s.frame(self.scale, self.width as f32).contains(x, y))
    }

    pub(super) fn draw_sheet(&mut self, cv: &mut Canvas) {
        let Some(kind) = self.sheet.as_ref().map(|s| s.kind) else { return };
        let (sc, w) = (self.scale, self.width as f32);
        let ids: Vec<u8> = sheet::rows(kind).iter().flat_map(|r| r.items.iter()).map(|d| d.id).collect();
        let vals: Vec<(u8, Option<Val>)> = ids.iter().map(|&i| (i, self.sheet_value(kind, i))).collect();
        let Ui { sheet, glyphs, engine, .. } = self;
        if let Some(s) = sheet.as_ref() {
            let get = |id: u8| vals.iter().find(|(i, _)| *i == id).and_then(|(_, v)| *v);
            s.draw(cv, &mut Painter { glyphs, fonts: &mut engine.fonts }, &get, sc, w);
        }
    }
}

#[cfg(test)]
mod tests {
    use firefly_layout::FontSystem;
    use firefly_model::Document;

    use super::*;

    fn ui() -> Ui {
        let mut ui = Ui::new(Document::new(), FontSystem::new());
        ui.set_viewport(900, 600, 1.0);
        ui.type_text("가나다 라마바");
        ui
    }

    #[test]
    fn paragraph_values_round_trip_through_the_sheet() {
        let mut ps = ParaShape::default();
        write_para(&mut ps, para::LEFT, Val::Num(12.5));
        write_para(&mut ps, para::INDENT, Val::Num(-10.0));
        write_para(&mut ps, para::BEFORE, Val::Num(6.0));
        write_para(&mut ps, para::ALIGN, Val::Pick(3));
        assert_eq!((ps.margin_left, ps.indent, ps.space_before, ps.align), (1250, -1000, 600, Align::Center));
        assert_eq!(read_para(&ps, para::LEFT), Some(Val::Num(12.5)));
        assert_eq!(read_para(&ps, para::INDENT), Some(Val::Num(-10.0)));
        assert_eq!(read_para(&ps, para::ALIGN), Some(Val::Pick(3)));
        write_para(&mut ps, para::SPACING_KIND, Val::Pick(1));
        assert_eq!(ps.line_spacing, LineSpacing::Fixed(1500));
        write_para(&mut ps, para::SPACING_VALUE, Val::Num(18.0));
        assert_eq!(ps.line_spacing, LineSpacing::Fixed(1800));
        write_para(&mut ps, para::SPACING_KIND, Val::Pick(0));
        assert_eq!(ps.line_spacing, LineSpacing::Percent(160));
        write_para(&mut ps, para::SPACING_VALUE, Val::Num(130.0));
        assert_eq!(read_para(&ps, para::SPACING_VALUE), Some(Val::Num(130.0)));
        write_para(&mut ps, para::BREAK_KO, Val::Pick(0));
        assert_eq!(ps.non_latin_break, NonLatinBreak::Word);
    }

    #[test]
    fn char_values_round_trip_and_flags_toggle() {
        let mut cs = CharShape::default();
        write_char(&mut cs, chr::SIZE, Val::Num(11.5));
        write_char(&mut cs, chr::RATIO, Val::Num(90.0));
        write_char(&mut cs, chr::SPACING, Val::Num(-5.0));
        write_char(&mut cs, chr::UNDERLINE, Val::Flag(true));
        write_char(&mut cs, chr::SUPER, Val::Flag(true));
        assert_eq!((cs.height, cs.ratio[0], cs.spacing[6]), (1150, 90, -5));
        assert_eq!(read_char(&cs, chr::UNDERLINE), Some(Val::Flag(true)));
        assert_eq!(read_char(&cs, chr::SUPER), Some(Val::Flag(true)));
        write_char(&mut cs, chr::SUB, Val::Flag(true));
        assert_eq!(read_char(&cs, chr::SUPER), Some(Val::Flag(false)));
    }

    #[test]
    fn typing_a_value_in_the_sheet_changes_the_paragraph_and_undoes() {
        let mut ui = ui();
        ui.toggle_sheet(SheetKind::Para);
        assert!(ui.sheet_open());
        ui.sheet.as_mut().unwrap().editing = Some((para::LEFT, String::new(), true));
        ui.sheet_type("20");
        ui.sheet_commit(None);
        let ps = ui.editor.doc.para_shape(ui.editor.current_para_shape()).clone();
        assert_eq!(ps.margin_left, 2000);
        ui.sheet.as_mut().unwrap().editing = Some((para::SPACING_VALUE, String::new(), true));
        ui.sheet_type("9999");
        ui.sheet_commit(None);
        let ps = ui.editor.doc.para_shape(ui.editor.current_para_shape()).clone();
        assert_eq!(ps.line_spacing, LineSpacing::Percent(500));
        ui.close_sheet();
        assert!(!ui.sheet_open());
        ui.undo();
        ui.undo();
        assert_eq!(ui.editor.doc.para_shape(ui.editor.current_para_shape()).margin_left, 0);
    }

    #[test]
    fn wheel_and_arrow_step_a_number() {
        let mut ui = ui();
        ui.toggle_sheet(SheetKind::Char);
        let before = ui.sheet_value(SheetKind::Char, chr::SIZE);
        assert_eq!(before, Some(Val::Num(10.0)));
        ui.sheet_step(SheetKind::Char, chr::SIZE, 1, false);
        assert_eq!(ui.sheet_value(SheetKind::Char, chr::SIZE), Some(Val::Num(10.5)));
        ui.sheet_step(SheetKind::Char, chr::SIZE, -1, true);
        assert_eq!(ui.sheet_value(SheetKind::Char, chr::SIZE), Some(Val::Num(10.4)));
    }
}
