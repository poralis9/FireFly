#[cfg(test)]
mod tests {
    use firefly_layout::FontSystem;
    use firefly_model::{Document, Pos, Selection};

    use crate::ui::Ui;

    fn two_column_ui() -> Ui {
        let mut ui = Ui::new(Document::new(), FontSystem::new());
        ui.set_viewport(1000, 800, 1.0);
        ui.type_text(&"가나다라마바사 아자차카타파하 ".repeat(260));
        ui.set_columns(2);
        ui.ensure_layout();
        ui
    }

    #[test]
    fn the_columns_menu_splits_and_restores_the_section_and_undoes() {
        let mut ui = two_column_ui();
        assert_eq!(ui.editor.doc.sections[0].page.columns.count, 2);
        let page = &ui.layout.pages[0];
        assert!(page.lines.iter().any(|l| l.x > page.body.x), "둘째 단에 줄이 있어야 한다");
        assert!(!page.vrules.is_empty() || !ui.editor.doc.sections[0].page.columns.line);
        ui.toggle_column_line();
        ui.ensure_layout();
        assert!(!ui.layout.pages[0].vrules.is_empty());
        ui.set_columns(1);
        ui.ensure_layout();
        assert!(ui.layout.pages[0].lines.iter().all(|l| l.x == ui.layout.pages[0].body.x));
        assert!(ui.layout.pages[0].vrules.is_empty());
        ui.undo();
        ui.ensure_layout();
        assert_eq!(ui.editor.doc.sections[0].page.columns.count, 2);
        assert_eq!(ui.editor.doc.sections[0].page.columns.gap, firefly_model::mm(8.0));
    }

    #[test]
    fn columns_from_the_caret_paragraph_leave_the_title_in_one_column() {
        let mut ui = Ui::new(Document::new(), FontSystem::new());
        ui.set_viewport(1000, 800, 1.0);
        ui.type_text("논문 제목");
        ui.split_paragraph();
        ui.type_text(&"본문 글이 두 단으로 흐릅니다. ".repeat(220));
        ui.set_columns(2);
        ui.ensure_layout();
        assert_eq!(ui.editor.doc.sections[0].page.columns.count, 1);
        assert!(matches!(
            ui.editor.doc.sections[0].paras[1].objects()[0].kind,
            firefly_model::ObjectKind::Columns(c) if c.count == 2
        ));
        assert_eq!(ui.columns_here().count, 2);
        let page = &ui.layout.pages[0];
        let title = page.lines.iter().find(|l| l.para == 0).unwrap();
        assert_eq!(title.w, page.body.w);
        let body_lines: Vec<_> = page.lines.iter().filter(|l| l.para == 1).collect();
        assert!(body_lines.iter().all(|l| l.w < page.body.w / 2.0 + 1.0));
        assert!(body_lines.iter().any(|l| l.x > page.body.x), "둘째 단까지 흘러야 한다");
        assert!(body_lines[0].y > title.y);
        ui.set_columns(1);
        ui.ensure_layout();
        assert!(ui.layout.pages[0].lines.iter().all(|l| l.w == ui.layout.pages[0].body.w));
        ui.undo();
        assert_eq!(ui.columns_here().count, 2);
        ui.undo();
        assert_eq!(ui.columns_here().count, 1);
        assert!(ui.editor.doc.sections[0].paras[1].objects().is_empty());
        ui.editor.set_selection(Selection::caret(Pos::new(0, 0, 0)));
        assert_eq!(ui.columns_here().count, 1);
    }

    #[test]
    fn pressing_in_the_second_column_puts_the_caret_in_that_columns_text() {
        let ui = two_column_ui();
        let page = &ui.layout.pages[0];
        let body = page.body;
        let second: Vec<_> = page.lines.iter().filter(|l| l.x > body.x).collect();
        let first: Vec<_> = page.lines.iter().filter(|l| l.x == body.x).collect();
        assert!(!second.is_empty() && !first.is_empty());
        let para = &ui.layout.place(0, 0).layout;
        let end_of_first = para.lines[first.last().unwrap().line].end;
        let start_of_second = para.lines[second[0].line].start;
        assert_eq!(end_of_first, start_of_second);
        let mid = second[second.len() / 2];
        let (pos, _) = ui.body_hit(0, mid.x + mid.w / 2.0, mid.y + 100.0);
        let line = &para.lines[mid.line];
        assert!(pos.offset >= line.start && pos.offset <= line.end, "{} {}..{}", pos.offset, line.start, line.end);
        let gap_x = body.x + (mid.x - body.x) - 200.0;
        let (pos, _) = ui.body_hit(0, gap_x, mid.y + 100.0);
        assert!(pos.offset > 0);
    }

    #[test]
    fn arrow_down_and_up_cross_between_columns_keeping_the_horizontal_place() {
        let mut ui = two_column_ui();
        let body = ui.layout.pages[0].body;
        let para = ui.layout.place(0, 0).layout.clone();
        let (last_first, first_second) = {
            let page = &ui.layout.pages[0];
            let a = *page.lines.iter().filter(|l| l.x == body.x).last().unwrap();
            let b = *page.lines.iter().find(|l| l.x > body.x).unwrap();
            (a, b)
        };
        let line = &para.lines[last_first.line];
        let mid = line.start + (line.end - line.start) / 2;
        let mid = (mid..=line.end).find(|&o| ui.editor.doc.sections[0].paras[0].text().is_char_boundary(o)).unwrap();
        ui.editor.set_selection(Selection::caret(Pos::new(0, 0, mid)));
        let (_, x_before, _, _) = ui.caret_doc_rect();
        let rel_before = x_before - body.x;
        ui.move_vert(1, false);
        let c = ui.editor.caret();
        let line2 = &para.lines[first_second.line];
        assert!(c.offset >= line2.start && c.offset <= line2.end, "{} {}..{}", c.offset, line2.start, line2.end);
        let (_, x_after, y_after, _) = ui.caret_doc_rect();
        assert!(x_after > body.x + body.w / 2.0, "둘째 단: {x_after}");
        assert!((y_after - first_second.y).abs() < 200.0);
        let rel_after = x_after - first_second.x;
        assert!((rel_after - rel_before).abs() < 1500.0, "{rel_before} {rel_after}");
        ui.move_vert(-1, false);
        let back = ui.editor.caret();
        assert!(back.offset >= line.start && back.offset <= line.end, "{} {}..{}", back.offset, line.start, line.end);
    }

    #[test]
    fn a_new_table_in_a_column_fits_the_column() {
        let mut ui = two_column_ui();
        let body_w = ui.editor.doc.sections[0].page.body().2;
        let col_w = ui.editor.doc.sections[0].page.columns.width_of(body_w as f32, 0) as i32;
        ui.insert_table(3, 3);
        let at = ui.editor.doc.sections[0].paras.iter().flat_map(|p| p.objects()).find_map(|o| o.table.as_ref().map(|t| t.width())).expect("표");
        assert!(at <= col_w, "표 너비 {at} > 단 너비 {col_w}");
        assert!(at > col_w / 2);
    }

    #[test]
    fn the_caret_rectangle_and_vertical_moves_follow_the_column() {
        let mut ui = two_column_ui();
        let body = ui.layout.pages[0].body;
        let first_last = {
            let page = &ui.layout.pages[0];
            *page.lines.iter().filter(|l| l.x == body.x).last().unwrap()
        };
        let para = ui.layout.place(0, 0).layout.clone();
        let pos = Pos::new(0, 0, para.lines[first_last.line].start);
        ui.editor.set_selection(Selection::caret(pos));
        let (_, x0, _, _) = ui.caret_doc_rect();
        assert!(x0 >= body.x && x0 < body.x + body.w / 2.0, "{x0}");
        ui.editor.set_selection(Selection::caret(Pos::new(0, 0, para.lines[first_last.line + 1].start)));
        let (_, x1, y1, _) = ui.caret_doc_rect();
        assert!(x1 > body.x + body.w / 2.0 - 1.0, "둘째 단 첫 글자 커서는 오른쪽 단에: {x1}");
        assert!((y1 - body.y).abs() < 200.0, "둘째 단 맨 위: {y1}");
    }
}
