use std::ops::RangeInclusive;
use std::sync::Arc;

use firefly_model::{OBJECT_CHAR, Pos, Selection, Table};

use super::{CellSel, Ui};

pub(super) const CELL_STEP: i32 = 283;
const MIN_COL: i32 = 600;
const MIN_ROW: i32 = 300;

pub(super) type KeyResize = (Pos, [u16; 5], usize, usize);

fn mm(hu: i32) -> f32 {
    hu as f32 * 25.4 / 7200.0
}

impl Ui {
    fn resize_range(&self) -> Option<(Pos, u16, u16, u16, u16)> {
        if let Some(r) = self.cell_range() {
            return Some(r);
        }
        let (a, b) = self.editor.selection().ordered();
        if (a.story, a.section, a.para) != (b.story, b.section, b.para) || b.offset != a.offset + OBJECT_CHAR.len_utf8() {
            return None;
        }
        let t = self.editor.table_at(a)?;
        (t.rows > 0 && t.cols > 0).then(|| (a, 0, 0, t.rows - 1, t.cols - 1))
    }

    pub fn cell_block(&mut self) -> bool {
        match self.cell_sel {
            Some(cs) if !cs.extend => {
                self.cell_sel = Some(CellSel { extend: true, ..cs });
                self.message = Some(("칸 블록 넓히기 — 화살표로 넓힘, F5: 표 전체".into(), false));
            }
            Some(cs) => {
                let Some(t) = self.editor.table_at(cs.at) else { return false };
                let last = t.cell_at(t.rows as usize - 1, t.cols as usize - 1).unwrap_or(t.cells.len() - 1);
                self.cell_sel = Some(CellSel { at: cs.at, anchor: 0, focus: last, extend: true });
            }
            None => {
                let Some((at, ci)) = self.table_ctx() else { return false };
                self.editor.set_selection(Selection::caret(self.editor.caret()));
                self.cell_sel = Some(CellSel { at, anchor: ci, focus: ci, extend: false });
                let tip = "칸 블록 — 화살표: 옮기기 · F5: 넓히기 · Ctrl+화살표: 열·줄 크기 · Shift+화살표: 이 칸만";
                self.message = Some((tip.into(), false));
            }
        }
        self.dirty = true;
        true
    }

    pub fn block_arrow(&mut self, dr: i32, dc: i32) -> bool {
        let Some(cs) = self.cell_sel else { return false };
        let Some(t) = self.editor.table_at(cs.at) else { return false };
        let Some(f) = t.cells.get(cs.focus) else { return false };
        let next = |start: u16, span: u16, d: i32| match d {
            d if d < 0 => start as i32 - 1,
            d if d > 0 => (start + span) as i32,
            _ => start as i32,
        };
        let (r, c) = (next(f.row, f.row_span, dr), next(f.col, f.col_span, dc));
        if (0..t.rows as i32).contains(&r) && (0..t.cols as i32).contains(&c) {
            if let Some(cj) = t.cell_at(r as usize, c as usize) {
                let anchor = if cs.extend { cs.anchor } else { cj };
                self.cell_sel = Some(CellSel { anchor, focus: cj, ..cs });
                if !cs.extend {
                    self.editor.set_selection(Selection::caret(Pos::in_story(t.cells[cj].story, 0, 0)));
                }
                self.dirty = true;
            }
        }
        true
    }

    pub fn resize_cells_by_key(&mut self, dx: i32, dy: i32) -> bool {
        let Some((at, r0, c0, r1, c1)) = self.resize_range() else { return false };
        self.ensure_layout();
        let Some(t) = self.editor.table_at(at).cloned() else { return true };
        let nt = if dx != 0 { resize_cols(&t, c0..=c1, dx * CELL_STEP) } else { self.resize_rows(&t, r0..=r1, dy * CELL_STEP) };
        if nt == t {
            let why = if dx != 0 { "열 너비가 가장 좁습니다" } else { "칸 글이 차지하는 높이보다 줄일 수 없습니다" };
            self.message = Some((why.into(), true));
            return true;
        }
        let note = size_note(&nt, dx != 0, c0..=c1, r0..=r1);
        self.commit_resize(at, &t, nt, [r0, c0, r1, c1, u16::from(dx == 0)], note);
        true
    }

    pub fn resize_cells_only(&mut self, dx: i32, dy: i32) -> bool {
        let Some((at, r0, c0, r1, c1)) = self.cell_range() else { return false };
        self.ensure_layout();
        let Some(t) = self.editor.table_at(at).cloned() else { return true };
        let nt = if dx != 0 {
            let b = t.col_bounds();
            let k = c1 as usize + 1;
            if k + 1 < b.len() { t.move_cell_edge(r0, r1, b[k], dx * CELL_STEP, MIN_COL) } else { None }
        } else {
            self.move_row_edge(&t, r1 as usize, dy * CELL_STEP)
        };
        let Some(nt) = nt.filter(|nt| *nt != t) else {
            let why = if dx != 0 { "옆 칸을 더 줄일 수 없습니다 (표 끝 칸은 Ctrl+화살표)" } else { "아래 줄을 더 줄일 수 없습니다" };
            self.message = Some((why.into(), true));
            return true;
        };
        let note = if dx != 0 {
            let cs = self.cell_sel.and_then(|cs| t.cells.get(cs.focus)).and_then(|c| nt.cell_of(c.story)).map(|i| &nt.cells[i]);
            format!("칸 너비 {:.1}mm · 표 너비 그대로", mm(cs.map_or(0, |c| c.width)))
        } else {
            "줄 경계를 옮겼습니다 · 표 높이 그대로".to_string()
        };
        self.commit_resize(at, &t, nt, [r0, c0, r1, c1, 2 + u16::from(dx == 0)], note);
        true
    }

    fn commit_resize(&mut self, at: Pos, old: &Table, nt: Table, key: [u16; 5], note: String) {
        let Some(obj) = self.editor.para_at(at).object_at(at.offset).map(|o| o.with_table(nt.clone())) else { return };
        let start = match self.key_resize {
            Some((p, k, s, after)) if p == at && k == key && self.editor.undo_len() == after => Some(s),
            _ => None,
        };
        let before = self.editor.undo_len();
        let remap = |i: usize| old.cells.get(i).and_then(|c| nt.cell_of(c.story)).unwrap_or(i);
        let cells = self.cell_sel.map(|cs| CellSel { anchor: remap(cs.anchor), focus: remap(cs.focus), ..cs });
        let sel = self.editor.selection();
        self.editor.seal();
        self.editor.replace_object(at, Arc::new(obj));
        if let Some(s) = start {
            self.editor.merge_undo_from(s);
        }
        self.key_resize = Some((at, key, start.unwrap_or(before), self.editor.undo_len()));
        self.editor.set_selection(sel);
        self.after_edit();
        self.cell_sel = cells;
        self.message = Some((note, false));
    }

    fn row_metrics(&self, t: &Table, r: usize) -> (i32, i32) {
        let rb = t.row_bounds();
        let min_h = rb.get(r + 1).map_or(0, |e| e - rb[r]);
        let need = t
            .cells
            .iter()
            .filter(|c| c.row as usize == r && c.row_span == 1)
            .map(|c| {
                let m = t.cell_margin(c);
                let h = self.story_block(c.story).map_or(0.0, |(_, b)| b.layout.content_height());
                h.ceil() as i32 + m.top + m.bottom
            })
            .max()
            .unwrap_or(0);
        (min_h, need)
    }

    fn resize_rows(&self, t: &Table, rows: RangeInclusive<u16>, d: i32) -> Table {
        let mut nt = t.clone();
        for r in rows.map(usize::from) {
            if r >= t.rows as usize {
                continue;
            }
            let (min_h, need) = self.row_metrics(t, r);
            let shown = min_h.max(need);
            let h = if d > 0 { shown + d } else { (shown + d).max(need).max(MIN_ROW) };
            if (d < 0 && h >= shown) || h == min_h {
                continue;
            }
            nt = nt.set_row_height(r, h);
        }
        nt
    }

    fn move_row_edge(&self, t: &Table, r: usize, d: i32) -> Option<Table> {
        if r + 1 >= t.rows as usize {
            return None;
        }
        let (m1, n1) = self.row_metrics(t, r);
        let (m2, n2) = self.row_metrics(t, r + 1);
        let (s1, s2) = (m1.max(n1), m2.max(n2));
        let d = if d > 0 { d.min(s2 - n2.max(MIN_ROW)) } else { d.max(n1.max(MIN_ROW) - s1) };
        let moved = if d > 0 { d } else { -d };
        (moved > 0 && (s1 + d) > 0 && (s2 - d) > 0).then(|| t.set_row_height(r, s1 + d).set_row_height(r + 1, s2 - d))
    }
}

fn resize_cols(t: &Table, cols: RangeInclusive<u16>, d: i32) -> Table {
    let mut w = t.col_widths();
    for c in cols {
        if let Some(x) = w.get_mut(c as usize) {
            *x = (*x + d).max(MIN_COL.min(*x));
        }
    }
    t.with_col_widths(&w)
}

fn size_note(t: &Table, cols: bool, cs: RangeInclusive<u16>, rs: RangeInclusive<u16>) -> String {
    if cols {
        let w = t.col_widths();
        let what = match cs.end() - cs.start() {
            0 => format!("열 너비 {:.1}mm", mm(w.get(*cs.start() as usize).copied().unwrap_or(0))),
            n => format!("고른 열 {}개", n + 1),
        };
        format!("{what} · 표 너비 {:.1}mm", mm(t.width()))
    } else {
        let rb = t.row_bounds();
        match rs.end() - rs.start() {
            0 => {
                let r = *rs.start() as usize;
                format!("줄 최소 높이 {:.1}mm", mm(rb.get(r + 1).map_or(0, |e| e - rb[r])))
            }
            n => format!("고른 줄 {}개 최소 높이를 바꿨습니다", n + 1),
        }
    }
}

#[cfg(test)]
mod tests {
    use firefly_layout::FontSystem;
    use firefly_model::Document;

    use super::*;

    fn ui_with_table() -> (Ui, Pos) {
        let mut ui = Ui::new(Document::new(), FontSystem::new());
        ui.set_viewport(900, 700, 1.0);
        ui.type_text("앞 글");
        ui.insert_table(3, 3);
        ui.ensure_layout();
        let (at, _) = ui.table_ctx().unwrap();
        (ui, at)
    }

    fn go(ui: &mut Ui, at: Pos, r: usize, c: usize) {
        let t = ui.editor.table_at(at).unwrap();
        let id = t.cells[t.cell_at(r, c).unwrap()].story;
        ui.editor.set_selection(Selection::caret(Pos::in_story(id, 0, 0)));
        ui.cell_sel = None;
    }

    fn block(ui: &Ui) -> Option<(u16, u16, u16, u16)> {
        ui.cell_range().map(|r| (r.1, r.2, r.3, r.4))
    }

    #[test]
    fn f5_cycles_single_extend_whole_and_arrows_move_or_extend_the_block() {
        let (mut ui, at) = ui_with_table();
        go(&mut ui, at, 0, 0);
        assert!(!ui.block_arrow(0, 1), "블록 없으면 화살표는 커서 이동 (창 쪽)");
        assert!(ui.cell_block());
        assert_eq!(block(&ui), Some((0, 0, 0, 0)));
        ui.block_arrow(0, 1);
        assert_eq!(block(&ui), Some((0, 1, 0, 1)));
        ui.block_arrow(0, 1);
        ui.block_arrow(0, 1);
        assert_eq!(block(&ui), Some((0, 2, 0, 2)), "표 끝에서 멈춤");
        ui.cell_block();
        ui.block_arrow(1, 0);
        ui.block_arrow(0, -1);
        assert_eq!(block(&ui), Some((0, 1, 1, 2)));
        ui.cell_block();
        assert_eq!(block(&ui), Some((0, 0, 2, 2)));
        ui.escape();
        assert!(ui.cell_sel.is_none());
        assert!(ui.editor.caret().story.is_some());
    }

    #[test]
    fn a_copied_cell_block_pastes_over_cells_inside_and_as_a_table_outside() {
        let (mut ui, at) = ui_with_table();
        go(&mut ui, at, 0, 0);
        ui.type_text("가");
        go(&mut ui, at, 0, 1);
        ui.type_text("나");
        go(&mut ui, at, 0, 0);
        ui.cell_block();
        ui.cell_block();
        ui.block_arrow(0, 1);
        let clip = ui.copy_cells().unwrap();
        assert_eq!(clip.plain(), "가\t나");
        let text = |ui: &Ui, r: usize, c: usize| {
            let t = ui.editor.table_at(at).unwrap();
            ui.editor.doc.story(t.cells[t.cell_at(r, c).unwrap()].story).paras[0].text().to_string()
        };
        go(&mut ui, at, 1, 1);
        ui.paste_rich(&clip);
        assert_eq!((text(&ui, 1, 1), text(&ui, 1, 2)), ("가".to_string(), "나".to_string()));
        assert_eq!(ui.editor.table_at(at).unwrap().cells.len(), 9);
        go(&mut ui, at, 2, 0);
        ui.cell_block();
        ui.paste_rich(&clip);
        assert_eq!((text(&ui, 2, 0), text(&ui, 2, 1)), ("가".to_string(), "나".to_string()));
        go(&mut ui, at, 0, 0);
        ui.cell_block();
        assert!(ui.cut_cells());
        assert_eq!(text(&ui, 0, 0), "");
        ui.editor.set_selection(Selection::caret(Pos::new(0, 0, "앞 글".len())));
        ui.paste_rich(&clip);
        let t = ui.editor.table_at(Pos::new(0, 0, "앞 글".len())).unwrap();
        assert_eq!((t.rows, t.cols), (1, 2));
        assert_eq!(ui.editor.doc.story(t.cells[1].story).paras[0].text(), "나");
        ui.editor.set_selection(Selection { anchor: at, focus: Pos { offset: at.offset + OBJECT_CHAR.len_utf8(), ..at } });
        let whole = ui.editor.copy_rich().unwrap();
        ui.paste_rich(&whole);
        assert_eq!(ui.editor.para_at(at).objects().len(), 2);
    }

    #[test]
    fn ctrl_arrows_resize_columns_and_rows_and_undo_as_one_step() {
        let (mut ui, at) = ui_with_table();
        let w0 = ui.editor.table_at(at).unwrap().col_widths();
        assert!(!ui.resize_cells_by_key(1, 0), "블록 없이 Ctrl+화살표는 낱말 이동 (창 쪽)");
        go(&mut ui, at, 0, 0);
        ui.cell_block();
        ui.cell_block();
        ui.block_arrow(0, 1);
        for _ in 0..3 {
            assert!(ui.resize_cells_by_key(1, 0));
        }
        let w = ui.editor.table_at(at).unwrap().col_widths();
        assert_eq!((w[0], w[1], w[2]), (w0[0] + 3 * CELL_STEP, w0[1] + 3 * CELL_STEP, w0[2]));
        assert!(ui.cell_sel.is_some(), "블록은 남는다");
        ui.resize_cells_by_key(-1, 0);
        assert_eq!(ui.editor.table_at(at).unwrap().col_widths()[0], w0[0] + 2 * CELL_STEP);
        let h0 = ui.editor.table_at(at).unwrap().row_bounds();
        ui.resize_cells_by_key(0, 1);
        let h1 = ui.editor.table_at(at).unwrap().row_bounds();
        assert_eq!((h1[1], h1[2] - h1[1]), (h0[1] + CELL_STEP, h0[2] - h0[1]));
        ui.undo();
        assert_eq!(ui.editor.table_at(at).unwrap().row_bounds(), h0);
        ui.undo();
        assert_eq!(ui.editor.table_at(at).unwrap().col_widths(), w0, "이어 누른 너비 넷은 한 단계");
        ui.escape();
        ui.select_object(at);
        assert!(ui.resize_cells_by_key(1, 0));
        assert_eq!(ui.editor.table_at(at).unwrap().width(), w0.iter().sum::<i32>() + 3 * CELL_STEP);
    }

    #[test]
    fn keys_give_the_same_table_as_hangul_2020() {
        let (mut ui, at) = ui_with_table();
        assert_eq!(ui.editor.table_at(at).unwrap().col_widths(), vec![13984, 13985, 13985]);
        go(&mut ui, at, 1, 1);
        ui.cell_block();
        for _ in 0..5 {
            ui.resize_cells_by_key(1, 0);
        }
        let t = ui.editor.table_at(at).unwrap();
        assert_eq!((t.col_widths(), t.width()), (vec![13984, 15400, 13985], 43369));
        for _ in 0..3 {
            ui.resize_cells_by_key(0, 1);
        }
        for _ in 0..8 {
            ui.resize_cells_by_key(0, -1);
        }
        assert_eq!(ui.editor.table_at(at).unwrap().row_bounds(), vec![0, 1282, 2564, 3846]);
        for _ in 0..6 {
            assert!(ui.resize_cells_only(1, 0));
        }
        let t = ui.editor.table_at(at).unwrap();
        let cells: Vec<(u16, u16, u16, i32)> = t.cells.iter().map(|c| (c.row, c.col, c.col_span, c.width)).collect();
        assert_eq!(t.cols, 4);
        assert_eq!(t.width(), 43369);
        assert_eq!(
            cells,
            vec![
                (0, 0, 1, 13984),
                (0, 1, 1, 15400),
                (0, 2, 2, 13985),
                (1, 0, 1, 13984),
                (1, 1, 2, 17098),
                (1, 3, 1, 12287),
                (2, 0, 1, 13984),
                (2, 1, 1, 15400),
                (2, 2, 2, 13985),
            ]
        );
        assert_eq!(block(&ui), Some((1, 1, 1, 2)), "블록은 같은 칸 (이제 두 열)");
        go(&mut ui, at, 2, 3);
        ui.cell_block();
        assert!(ui.resize_cells_only(1, 0));
        assert_eq!(ui.editor.table_at(at).unwrap().width(), 43369);
        assert_eq!(ui.editor.table_at(at).unwrap().cells[8].width, 13985);
        go(&mut ui, at, 1, 0);
        ui.cell_block();
        ui.resize_cells_only(-1, 0);
        let t = ui.editor.table_at(at).unwrap();
        let (d, e) = (&t.cells[t.cell_at(1, 0).unwrap()], &t.cells[t.cell_at(1, 2).unwrap()]);
        assert_eq!((d.width, e.width), (13984 - CELL_STEP, 17098 + CELL_STEP));
    }

    #[test]
    fn shift_up_down_moves_the_row_edge_keeping_the_table_height() {
        let (mut ui, at) = ui_with_table();
        go(&mut ui, at, 0, 0);
        ui.cell_block();
        assert!(ui.resize_cells_only(0, 1));
        let h0 = ui.editor.table_at(at).unwrap().row_bounds();
        assert_eq!(h0, vec![0, 1282, 2564, 3846]);
        go(&mut ui, at, 1, 0);
        ui.cell_block();
        ui.resize_cells_by_key(0, 1);
        ui.resize_cells_by_key(0, 1);
        go(&mut ui, at, 0, 0);
        ui.cell_block();
        ui.resize_cells_only(0, 1);
        let h = ui.editor.table_at(at).unwrap().row_bounds();
        assert_eq!(h, vec![0, 1282 + CELL_STEP, 2564 + 2 * CELL_STEP, 3846 + 2 * CELL_STEP]);
    }

    #[test]
    fn resized_cells_survive_saving_in_both_formats() {
        let (mut ui, at) = ui_with_table();
        go(&mut ui, at, 1, 1);
        ui.cell_block();
        ui.resize_cells_by_key(1, 0);
        ui.resize_cells_by_key(0, 1);
        ui.resize_cells_only(1, 0);
        let t = ui.editor.table_at(at).unwrap().clone();
        assert_eq!(t.cols, 4);
        let doc = &ui.editor.doc;
        for (name, back) in [
            ("hwpx", firefly_hwpx::read(&firefly_hwpx::write(doc).unwrap()).unwrap()),
            ("hwp", firefly_hwp::read(&firefly_hwp::write(doc)).unwrap()),
        ] {
            let o = back.sections[0].paras.iter().flat_map(|p| p.objects()).find_map(|o| o.table.as_deref().cloned()).expect(name);
            let cells = |t: &Table| t.cells.iter().map(|c| (c.row, c.col, c.col_span, c.width)).collect::<Vec<_>>();
            assert_eq!(cells(&o), cells(&t), "{name}");
            assert_eq!(o.row_bounds(), t.row_bounds(), "{name}");
        }
    }
}
