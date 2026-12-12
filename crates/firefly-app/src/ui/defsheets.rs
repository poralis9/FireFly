use firefly_model::{
    Align, Border, BorderFill, Color, ColSizes, ColumnDef, Heading, HeadingKind, LineShape, NumFormat, Numbering, ParaHead,
    TabDef, TabKind, TabStop,
};

use super::Ui;
use crate::sheet::{Val, border, cols, num, tabs};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BorderPick {
    pub scope: usize,
    pub shape: usize,
    pub width: f32,
    pub color: usize,
}

impl Default for BorderPick {
    fn default() -> Self {
        BorderPick { scope: 0, shape: 1, width: 0.12, color: 0 }
    }
}

const BORDER_SHAPES: [Option<LineShape>; 6] =
    [None, Some(LineShape::Solid), Some(LineShape::Dash), Some(LineShape::Dot), Some(LineShape::DashDot), Some(LineShape::DoubleSlim)];
const BORDER_COLORS: [Color; 5] = [Color(0x000000), Color(0x808080), Color(0xFF0000), Color(0x0000FF), Color(0x008000)];
const TAB_KINDS: [TabKind; 4] = [TabKind::Left, TabKind::Right, TabKind::Center, TabKind::Decimal];
const TAB_LEADERS: [Option<LineShape>; 3] = [None, Some(LineShape::Dot), Some(LineShape::Solid)];
const NUM_FORMATS: [NumFormat; 8] = [
    NumFormat::Digit,
    NumFormat::HangulSyllable,
    NumFormat::CircledDigit,
    NumFormat::RomanUpper,
    NumFormat::RomanLower,
    NumFormat::LatinUpper,
    NumFormat::LatinLower,
    NumFormat::HangulJamo,
];
const HEAD_ALIGNS: [Align; 3] = [Align::Left, Align::Center, Align::Right];

fn mm(hu: i32) -> f32 {
    hu as f32 * 25.4 / 7200.0
}
fn hu(mm: f32) -> i32 {
    (mm * 7200.0 / 25.4).round() as i32
}

fn affix_of(text: &str) -> Option<usize> {
    let at = text.find('^')?;
    let (pre, rest) = text.split_at(at);
    let post = rest.get(2..)?;
    match (pre, post) {
        ("", ".") => Some(0),
        ("", ")") => Some(1),
        ("(", ")") => Some(2),
        ("", "") => Some(3),
        _ => None,
    }
}

fn affix_text(k: usize, level: usize) -> String {
    let n = level + 1;
    match k {
        0 => format!("^{n}."),
        1 => format!("^{n})"),
        2 => format!("(^{n})"),
        _ => format!("^{n}"),
    }
}

impl Ui {
    pub(super) fn border_value(&self, id: u8) -> Option<Val> {
        let b = self.border_pick;
        Some(match id {
            border::SCOPE => Val::Pick(b.scope),
            border::SHAPE => Val::Pick(b.shape),
            border::WIDTH => Val::Num(b.width),
            border::COLOR => Val::Pick(b.color),
            border::APPLY => Val::Flag(false),
            _ => return None,
        })
    }

    fn current_tabs(&self) -> TabDef {
        let ps = self.editor.doc.para_shape(self.editor.current_para_shape());
        self.editor.doc.tab_defs.get(ps.tab_def as usize).cloned().unwrap_or_default()
    }

    pub(super) fn tabs_value(&self, id: u8) -> Option<Val> {
        let def = self.current_tabs();
        if id == tabs::AUTO {
            return Some(Val::Flag(def.auto_right));
        }
        if id == tabs::CLEAR {
            return Some(Val::Flag(false));
        }
        let (k, part) = ((id / 3) as usize, id % 3);
        if k >= tabs::STOPS {
            return None;
        }
        let stop = def.stops.get(k);
        Some(match part {
            0 => Val::Num(stop.map_or(0.0, |s| (mm(s.pos) * 10.0).round() / 10.0)),
            1 => Val::Pick(stop.and_then(|s| TAB_KINDS.iter().position(|&t| t == s.kind)).unwrap_or(0)),
            _ => Val::Pick(stop.and_then(|s| TAB_LEADERS.iter().position(|&l| l == s.leader)).unwrap_or(0)),
        })
    }

    fn current_heading(&self) -> (Heading, u16) {
        let h = self.editor.doc.para_shape(self.editor.current_para_shape()).heading;
        let def = if h.kind == HeadingKind::Outline { self.editor.doc.outline.max(1) } else { h.id };
        (h, def)
    }

    fn current_para_head(&self) -> Option<ParaHead> {
        let (h, def) = self.current_heading();
        if !matches!(h.kind, HeadingKind::Number | HeadingKind::Outline) {
            return None;
        }
        self.editor.doc.numberings.get((def as usize).checked_sub(1)?)?.levels.get(h.level as usize).cloned()
    }

    pub(super) fn numbering_value(&self, id: u8) -> Option<Val> {
        let (h, _) = self.current_heading();
        match id {
            num::KIND => {
                return Some(Val::Pick(match h.kind {
                    HeadingKind::None => 0,
                    HeadingKind::Number => 1,
                    HeadingKind::Outline => 2,
                    HeadingKind::Bullet => 3,
                }));
            }
            num::LEVEL => return Some(Val::Num(h.level as f32 + 1.0)),
            _ => {}
        }
        let head = self.current_para_head()?;
        Some(match id {
            num::FORMAT => Val::Pick(NUM_FORMATS.iter().position(|&f| f == head.format)?),
            num::AFFIX => Val::Pick(affix_of(&head.text)?),
            num::START => Val::Num(head.start as f32),
            num::ALIGN => Val::Pick(HEAD_ALIGNS.iter().position(|&a| a == head.align)?),
            _ => return None,
        })
    }

    fn body_width(&self) -> i32 {
        self.editor.doc.sections[self.current_section()].page.body().2
    }

    pub(super) fn columns_value(&self, id: u8) -> Option<Val> {
        let c = self.columns_here();
        let w = self.body_width() as f32;
        Some(match id {
            cols::COUNT => Val::Num(c.count as f32),
            cols::LINE => Val::Flag(c.line),
            cols::GAP => Val::Num((mm(c.gap) * 10.0).round() / 10.0),
            cols::SAME => Val::Pick(usize::from(c.sizes.is_some())),
            _ if (cols::W0..cols::W0 + cols::SHOWN_WIDTHS as u8).contains(&id) => {
                let k = (id - cols::W0) as usize;
                if k >= c.count as usize {
                    return None;
                }
                Val::Num((mm(c.column(w, k).1.round() as i32) * 10.0).round() / 10.0)
            }
            _ => return None,
        })
    }

    pub(super) fn border_write(&mut self, id: u8, v: Val) {
        let b = &mut self.border_pick;
        match (id, v) {
            (border::SCOPE, Val::Pick(i)) => b.scope = i.min(6),
            (border::SHAPE, Val::Pick(i)) => b.shape = i.min(BORDER_SHAPES.len() - 1),
            (border::WIDTH, Val::Num(x)) => b.width = x.clamp(0.1, 5.0),
            (border::COLOR, Val::Pick(i)) => b.color = i.min(BORDER_COLORS.len() - 1),
            (border::APPLY, _) => self.apply_border_pick(),
            _ => {}
        }
    }

    pub fn apply_border_pick(&mut self) {
        if self.table_ctx().is_none() {
            self.message = Some(("표 칸 안에 커서를 두고 쓰는 명령입니다".into(), true));
            return;
        }
        let b = self.border_pick;
        let line = Border { shape: BORDER_SHAPES[b.shape], width: hu(b.width).max(1), color: BORDER_COLORS[b.color] };
        let scope = b.scope;
        self.restyle_cells(move |sides, bf: &mut BorderFill| {
            let inside = sides.iter().all(Option::is_some);
            for (k, side) in sides.iter().enumerate() {
                let Some(outer) = *side else { continue };
                let range_side = if inside { k } else { k ^ 1 };
                let hit = match scope {
                    0 => true,
                    1 => outer,
                    2 => !outer,
                    3 => outer && range_side == 2,
                    4 => outer && range_side == 3,
                    5 => outer && range_side == 0,
                    _ => outer && range_side == 1,
                };
                if hit {
                    *bf.side_mut(k) = line;
                }
            }
        });
    }

    pub(super) fn tabs_write(&mut self, id: u8, v: Val) {
        let mut def = self.current_tabs();
        match (id, v) {
            (tabs::AUTO, Val::Flag(b)) => def.auto_right = b,
            (tabs::CLEAR, _) => def.stops.clear(),
            _ => {
                let (k, part) = ((id / 3) as usize, id % 3);
                if k >= tabs::STOPS {
                    return;
                }
                match (part, v) {
                    (0, Val::Num(x)) => {
                        let pos = hu(x).max(0);
                        if pos == 0 {
                            if k < def.stops.len() {
                                def.stops.remove(k);
                            }
                        } else if let Some(s) = def.stops.get_mut(k) {
                            s.pos = pos;
                        } else {
                            def.stops.push(TabStop { pos, kind: TabKind::Left, leader: None });
                        }
                    }
                    (1, Val::Pick(i)) => match def.stops.get_mut(k) {
                        Some(s) => s.kind = TAB_KINDS[i.min(3)],
                        None => {
                            self.message = Some(("탭 위치를 먼저 넣으세요".into(), true));
                            return;
                        }
                    },
                    (2, Val::Pick(i)) => match def.stops.get_mut(k) {
                        Some(s) => s.leader = TAB_LEADERS[i.min(2)],
                        None => {
                            self.message = Some(("탭 위치를 먼저 넣으세요".into(), true));
                            return;
                        }
                    },
                    _ => return,
                }
                def.stops.sort_by_key(|s| s.pos);
                def.stops.dedup_by_key(|s| s.pos);
            }
        }
        let doc = &mut self.editor.doc;
        let id = match doc.tab_defs.iter().position(|d| *d == def) {
            Some(i) => i,
            None => {
                while doc.tab_defs.len() < 2 {
                    doc.tab_defs.push(TabDef::default());
                }
                doc.tab_defs.push(def);
                doc.tab_defs.len() - 1
            }
        } as u16;
        self.format_para(move |p| p.tab_def = id);
    }

    pub(super) fn numbering_write(&mut self, id: u8, v: Val) {
        match (id, v) {
            (num::KIND, Val::Pick(i)) => {
                let kind = [HeadingKind::None, HeadingKind::Number, HeadingKind::Outline, HeadingKind::Bullet][i.min(3)];
                match kind {
                    HeadingKind::None => self.format_para(|p| p.heading = Heading::default()),
                    HeadingKind::Outline => {
                        if self.editor.doc.numberings.is_empty() {
                            self.editor.doc.numberings.push(Numbering::outline());
                        }
                        self.format_para(|p| p.heading = Heading { kind: HeadingKind::Outline, id: 0, level: p.heading.level });
                    }
                    k => {
                        if self.list_kind() != k {
                            self.toggle_list(k);
                        }
                    }
                }
                return;
            }
            (num::LEVEL, Val::Num(x)) => {
                let level = (x.round() as i32 - 1).clamp(0, 9) as u8;
                self.format_para(move |p| {
                    if p.heading.kind != HeadingKind::None {
                        p.heading.level = level;
                    }
                });
                return;
            }
            _ => {}
        }
        let (h, def_id) = self.current_heading();
        if !matches!(h.kind, HeadingKind::Number | HeadingKind::Outline) {
            self.message = Some(("문단 번호나 개요 번호가 있는 문단에서 고칠 수 있습니다".into(), true));
            return;
        }
        let Some(mut def) = self.editor.doc.numberings.get((def_id as usize).saturating_sub(1)).cloned() else { return };
        let level = h.level as usize;
        while def.levels.len() <= level {
            let n = def.levels.len();
            def.levels.push(ParaHead::new(NumFormat::Digit, &affix_text(0, n)));
        }
        let head = &mut def.levels[level];
        match (id, v) {
            (num::FORMAT, Val::Pick(i)) => {
                head.format = NUM_FORMATS[i.min(NUM_FORMATS.len() - 1)];
                head.checkable = head.format.circled();
            }
            (num::AFFIX, Val::Pick(i)) => head.text = affix_text(i, level),
            (num::START, Val::Num(x)) => head.start = x.round().max(0.0) as u32,
            (num::ALIGN, Val::Pick(i)) => head.align = HEAD_ALIGNS[i.min(2)],
            _ => return,
        }
        let doc = &mut self.editor.doc;
        let new_id = match doc.numberings.iter().position(|n| *n == def) {
            Some(i) => i + 1,
            None => {
                doc.numberings.push(def);
                doc.numberings.len()
            }
        } as u16;
        if new_id == def_id {
            return;
        }
        self.editor.seal();
        if h.kind == HeadingKind::Outline {
            self.editor.set_outline(new_id);
        } else {
            self.editor.group(|ed| {
                ed.remap_para_shapes(|ps| {
                    (ps.heading.kind == HeadingKind::Number && ps.heading.id == def_id).then(|| {
                        let mut ps = ps.clone();
                        ps.heading.id = new_id;
                        ps
                    })
                })
            });
        }
        self.editor.seal();
        self.after_edit();
    }

    pub(super) fn columns_write(&mut self, id: u8, v: Val) {
        let w = self.body_width();
        let edit = move |old: ColumnDef| -> ColumnDef {
            let mut c = old;
            match (id, v) {
                (cols::COUNT, Val::Num(x)) => {
                    let n = x.round().clamp(1.0, 8.0) as u8;
                    c = ColumnDef { count: n, sizes: None, gap: if old.count > 1 { old.gap } else { hu(8.0) }, ..old };
                }
                (cols::LINE, Val::Flag(b)) => c.line = b && c.count > 1,
                (cols::GAP, Val::Num(x)) => {
                    c.gap = hu(x).max(0);
                    if c.sizes.is_some() {
                        let widths: Vec<f32> = (0..c.count as usize).map(|k| old.column(w as f32, k).1).collect();
                        c.sizes = sized(&widths, c.gap as f32, w as f32);
                    }
                }
                (cols::SAME, Val::Pick(i)) => {
                    if c.count < 2 {
                        return c;
                    }
                    c.sizes = if i == 0 {
                        None
                    } else {
                        let widths: Vec<f32> = (0..c.count as usize).map(|k| old.column(w as f32, k).1).collect();
                        sized(&widths, c.gap as f32, w as f32)
                    };
                }
                _ if (cols::W0..cols::W0 + cols::SHOWN_WIDTHS as u8).contains(&id) => {
                    let k = (id - cols::W0) as usize;
                    let n = c.count as usize;
                    let Val::Num(x) = v else { return c };
                    if n < 2 || k >= n {
                        return c;
                    }
                    let gap = old.size_ratios().map_or(old.gap as f32, |r| r[1] as f32 * w as f32 / 32768.0);
                    let mut widths: Vec<f32> = (0..n).map(|j| old.column(w as f32, j).1).collect();
                    let room = w as f32 - gap * (n - 1) as f32;
                    let min = hu(5.0) as f32;
                    let want = (hu(x) as f32).clamp(min, room - min * (n - 1) as f32);
                    let others: f32 = widths.iter().enumerate().filter(|(j, _)| *j != k).map(|(_, v)| *v).sum();
                    let rest = room - want;
                    for (j, v) in widths.iter_mut().enumerate() {
                        *v = if j == k { want } else if others > 0.0 { (*v / others * rest).max(min) } else { rest / (n - 1) as f32 };
                    }
                    c.gap = gap.round() as i32;
                    c.sizes = sized(&widths, gap, w as f32);
                }
                _ => {}
            }
            c
        };
        self.edit_columns(false, edit);
    }
}

fn sized(widths: &[f32], gap: f32, body: f32) -> Option<ColSizes> {
    let n = widths.len();
    if n < 2 || body <= 0.0 {
        return None;
    }
    let total: f32 = widths.iter().sum::<f32>() + gap * (n - 1) as f32;
    let k = 32768.0 / total.max(1.0);
    let mut vals: Vec<u16> = Vec::with_capacity(2 * n - 1);
    for (j, w) in widths.iter().enumerate() {
        vals.push((w * k).round().clamp(1.0, 32768.0) as u16);
        if j + 1 < n {
            vals.push((gap * k).round().clamp(0.0, 32768.0) as u16);
        }
    }
    let sum: i32 = vals.iter().map(|&v| v as i32).sum();
    if let Some(last) = vals.last_mut() {
        *last = (*last as i32 + 32768 - sum).clamp(1, 32768) as u16;
    }
    ColSizes::new(n, &vals)
}

#[cfg(test)]
mod tests {
    use firefly_layout::FontSystem;
    use firefly_model::Document;

    use super::*;
    use crate::sheet::SheetKind;

    fn ui() -> Ui {
        let mut ui = Ui::new(Document::new(), FontSystem::new());
        ui.set_viewport(900, 600, 1.0);
        ui.type_text("가나다\t라마바");
        ui
    }

    #[test]
    fn tab_sheet_adds_a_definition_and_undoes() {
        let mut ui = ui();
        let before = ui.editor.doc.tab_defs.len();
        ui.toggle_sheet(SheetKind::Tabs);
        ui.tabs_write(0, Val::Num(40.0));
        ui.tabs_write(1, Val::Pick(1));
        ui.tabs_write(2, Val::Pick(1));
        let def = ui.current_tabs();
        assert_eq!(def.stops.len(), 1);
        assert_eq!(def.stops[0].kind, TabKind::Right);
        assert_eq!(def.stops[0].leader, Some(LineShape::Dot));
        assert!((mm(def.stops[0].pos) - 40.0).abs() < 0.05);
        assert_eq!(ui.tabs_value(0), Some(Val::Num(40.0)));
        assert!(ui.editor.doc.tab_defs.len() > before, "새 정의를 덧붙임");
        ui.tabs_write(0, Val::Num(0.0));
        assert!(ui.current_tabs().stops.is_empty());
        ui.close_sheet();
        ui.undo();
        assert_eq!(ui.current_tabs().stops.len(), 1);
    }

    #[test]
    fn numbering_sheet_makes_a_new_definition_for_every_paragraph_using_it() {
        let mut ui = ui();
        ui.split_paragraph();
        ui.type_text("둘째");
        ui.editor.select_all();
        ui.toggle_list(HeadingKind::Number);
        ui.editor.set_selection(firefly_model::Selection::caret(firefly_model::Pos::new(0, 1, 0)));
        assert_eq!(ui.numbering_value(num::FORMAT), Some(Val::Pick(0)));
        assert_eq!(ui.numbering_value(num::AFFIX), Some(Val::Pick(0)));
        let n0 = ui.editor.doc.numberings.len();
        ui.numbering_write(num::FORMAT, Val::Pick(1));
        ui.numbering_write(num::AFFIX, Val::Pick(1));
        assert_eq!(ui.numbering_value(num::FORMAT), Some(Val::Pick(1)));
        assert_eq!(ui.numbering_value(num::AFFIX), Some(Val::Pick(1)));
        assert!(ui.editor.doc.numberings.len() > n0);
        let labels = ui.editor.doc.head_labels();
        let texts: Vec<String> =
            ui.editor.doc.sections[0].paras.iter().filter_map(|p| labels.get(&p.id()).map(|l| l.text.clone())).collect();
        assert_eq!(texts, ["가)", "나)"]);
        ui.undo();
        ui.undo();
        assert_eq!(ui.numbering_value(num::FORMAT), Some(Val::Pick(0)));
    }

    #[test]
    fn column_sheet_makes_unequal_columns() {
        let mut ui = ui();
        ui.columns_write(cols::COUNT, Val::Num(3.0));
        assert_eq!(ui.columns_here().count, 3);
        assert_eq!(ui.columns_value(cols::SAME), Some(Val::Pick(0)));
        ui.columns_write(cols::W0, Val::Num(70.0));
        let c = ui.columns_here();
        assert!(c.sizes.is_some(), "너비가 다른 단");
        let w = ui.body_width() as f32;
        let w0 = mm(c.column(w, 0).1.round() as i32);
        assert!((w0 - 70.0).abs() < 0.3, "{w0}");
        let (w1, w2) = (c.column(w, 1).1, c.column(w, 2).1);
        assert!((w1 - w2).abs() < 3.0, "나머지 두 단은 같은 너비 {w1} {w2}");
        ui.columns_write(cols::SAME, Val::Pick(0));
        assert!(ui.columns_here().sizes.is_none());
        ui.undo();
        assert!(ui.columns_here().sizes.is_some());
    }

    #[test]
    fn border_sheet_applies_the_chosen_line_to_the_outer_edge() {
        let mut ui = ui();
        ui.insert_table(2, 2);
        ui.toggle_sheet(SheetKind::Border);
        ui.border_write(border::SCOPE, Val::Pick(1));
        ui.border_write(border::SHAPE, Val::Pick(5));
        ui.border_write(border::WIDTH, Val::Num(0.5));
        ui.border_write(border::COLOR, Val::Pick(3));
        ui.border_write(border::APPLY, Val::Flag(true));
        let (at, ci) = ui.table_ctx().unwrap();
        let t = ui.editor.table_at(at).unwrap().clone();
        let bf = *ui.editor.doc.border_fill(t.cells[ci].border_fill).unwrap();
        for k in 0..4 {
            let mut b = bf;
            let side = *b.side_mut(k);
            assert_eq!(side.shape, Some(LineShape::DoubleSlim), "변 {k}");
            assert_eq!(side.color, Color(0x0000FF));
            assert!((mm(side.width) - 0.5).abs() < 0.01);
        }
        let right = t.cells.iter().position(|c| c.row == t.cells[ci].row && c.col == t.cells[ci].col + 1).unwrap();
        let nb = *ui.editor.doc.border_fill(t.cells[right].border_fill).unwrap();
        assert_eq!(nb.left.shape, Some(LineShape::DoubleSlim));
        assert_ne!(nb.right.shape, Some(LineShape::DoubleSlim));
    }

    #[test]
    #[ignore]
    fn make_open_probe() {
        use std::sync::Arc;

        use firefly_model::{DrawShadow, Drawing, Fill, Object, Pos, RelTo, Selection, ShapeKind, Side, TextFlow, Wrap};

        use crate::ui::{CaptionOp, PicOp};
        let Ok(dir) = std::env::var("FIREFLY_OUT") else { return };
        let end = |ui: &Ui| {
            let n = ui.editor.doc.sections[0].paras.len() - 1;
            Pos::new(0, n, ui.editor.doc.sections[0].paras[n].len())
        };
        let mut ui = Ui::new(Document::new(), FontSystem::new());
        ui.set_viewport(900, 700, 1.0);
        ui.type_text("Open probe for Hangul 2020.");
        ui.split_paragraph();
        ui.type_text("Contents\t12");
        ui.tabs_write(0, Val::Num(120.0));
        ui.tabs_write(1, Val::Pick(1));
        ui.tabs_write(2, Val::Pick(1));
        ui.split_paragraph();
        ui.tabs_write(tabs::CLEAR, Val::Flag(true));
        ui.type_text("Base A\tX40");
        ui.tabs_write(0, Val::Num(40.0));
        ui.split_paragraph();
        ui.type_text("Base B\tX40");
        ui.format_para(|p| p.margin_left = 5669);
        ui.split_paragraph();
        ui.format_para(|p| p.margin_left = 0);
        ui.tabs_write(tabs::CLEAR, Val::Flag(true));
        ui.type_text("Price\t1.5");
        ui.tabs_write(0, Val::Num(100.0));
        ui.tabs_write(1, Val::Pick(3));
        ui.split_paragraph();
        ui.type_text("Price\t123.45");
        ui.split_paragraph();
        ui.tabs_write(tabs::CLEAR, Val::Flag(true));
        ui.type_text("Numbered one");
        ui.toggle_list(HeadingKind::Number);
        ui.numbering_write(num::FORMAT, Val::Pick(2));
        ui.split_paragraph();
        ui.type_text("Numbered two");
        ui.split_paragraph();
        ui.toggle_list(HeadingKind::Number);
        ui.type_text("Def A\tY");
        ui.split_paragraph();
        ui.type_text("Def B\tY");
        ui.format_para(|p| p.margin_left = 5669);
        ui.split_paragraph();
        ui.format_para(|p| p.margin_left = 0);
        ui.type_text("Shapes below: gradient rect, shadow ellipse, group of two.");
        let float = |mut d: Drawing, x: i32, y: i32| {
            d.place.inline = false;
            d.place.wrap = Wrap::InFront;
            (d.place.horz_rel, d.place.vert_rel) = (RelTo::Paper, RelTo::Paper);
            (d.place.horz_offset, d.place.vert_offset) = (x, y);
            d
        };
        let mut grad = Drawing::new_shape(ShapeKind::Rect, 9000, 5000, false, None);
        grad.shapes[0].fill = Fill::Gradient { from: Color(0x0000_33CC), to: Color(0x00FF_FFFF), angle: 90.0 };
        let mut shadow = Drawing::new_shape(ShapeKind::Ellipse, 7000, 5000, false, None);
        shadow.shadow = Some(DrawShadow { color: Color(0x0080_8080), dx: 283.0, dy: 283.0 });
        let a = Drawing::new_shape(ShapeKind::Rect, 4000, 3000, false, None);
        let b = Drawing::new_shape(ShapeKind::Ellipse, 3000, 3000, false, None);
        let (group, _) = Drawing::group(&[(a, (0.0, 0.0)), (b, (5000.0, 1500.0))]).unwrap();
        for (d, x, y) in [(grad, 8504, 66000), (shadow, 20000, 66000), (group, 31000, 66000)] {
            ui.editor.insert_object(Arc::new(Object::new_drawing(float(d, x, y))));
        }
        ui.editor.set_selection(Selection::caret(end(&ui)));
        ui.split_paragraph();
        ui.type_text("Table with a caption:");
        ui.split_paragraph();
        ui.insert_table(2, 3);
        ui.caption_op(CaptionOp::Insert);
        ui.type_text(" table caption");
        ui.editor.set_selection(Selection::caret(end(&ui)));
        ui.split_paragraph();
        ui.type_text("Picture with a caption above:");
        ui.split_paragraph();
        let png = {
            let mut pm = tiny_skia::Pixmap::new(160, 90).unwrap();
            pm.fill(tiny_skia::Color::from_rgba8(30, 140, 60, 255));
            pm.encode_png().unwrap()
        };
        ui.insert_picture(png.clone());
        ui.select_picture_before_caret();
        ui.caption_op(CaptionOp::Insert);
        ui.type_text(" picture caption");
        ui.caption_op(CaptionOp::Side(firefly_model::CaptionSide::Top));
        ui.editor.set_selection(Selection::caret(end(&ui)));
        ui.split_paragraph();
        ui.insert_picture(png);
        ui.select_picture_before_caret();
        ui.picture_op(PicOp::Wrap);
        if let Some((at, mut pic)) = ui.selected_picture() {
            pic.place.horz_align = Side::Center;
            pic.place.flow = TextFlow::BothSides;
            let obj = ui.editor.para_at(at).object_at(at.offset).unwrap().with_picture(pic);
            ui.editor.replace_object(at, Arc::new(obj));
        }
        ui.editor.set_selection(Selection::caret(end(&ui)));
        ui.type_text(&"Text flows on both sides of the centered picture. ".repeat(14));
        ui.split_paragraph();
        ui.type_text("End.");
        let doc = &ui.editor.doc;
        let dir = std::path::PathBuf::from(dir);
        std::fs::write(dir.join("open_probe.hwpx"), firefly_hwpx::write(doc).unwrap()).unwrap();
        std::fs::write(dir.join("open_probe.hwp"), firefly_hwp::write(doc)).unwrap();
        for back in [firefly_hwpx::read(&std::fs::read(dir.join("open_probe.hwpx")).unwrap()).unwrap(), firefly_hwp::read(&std::fs::read(dir.join("open_probe.hwp")).unwrap()).unwrap()] {
            let objs: Vec<_> = back.sections[0].paras.iter().flat_map(|p| p.objects()).collect();
            assert_eq!(objs.iter().filter(|o| o.drawing.is_some()).count(), 3);
            assert_eq!(objs.iter().filter(|o| o.caption.is_some()).count(), 2);
            assert!(back.numberings.len() >= 2 && back.tab_defs.iter().any(|d| d.stops.iter().any(|s| s.leader.is_some())));
        }
    }
}
