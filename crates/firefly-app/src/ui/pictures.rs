#[cfg(test)]
mod tests {
    use firefly_layout::FontSystem;
    use firefly_model::{Document, Side};

    use crate::ui::{PicOp, Ui};

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut pm = tiny_skia::Pixmap::new(w, h).unwrap();
        pm.fill(tiny_skia::Color::from_rgba8(200, 30, 30, 255));
        pm.encode_png().unwrap()
    }

    fn ui_with_picture() -> Ui {
        let mut ui = Ui::new(Document::new(), FontSystem::new());
        ui.set_viewport(1000, 800, 1.0);
        ui.type_text("그림 앞 글");
        ui.insert_picture(png(96, 48));
        ui.select_picture_before_caret();
        ui
    }

    #[test]
    fn a_floating_picture_moves_with_the_mouse_and_undoes_in_one_step() {
        let mut ui = ui_with_picture();
        ui.picture_op(PicOp::AsChar);
        ui.ensure_layout();
        let (at, pic) = ui.selected_picture().expect("고른 그림");
        assert!(!pic.place.inline);
        let (page, rect) = ui.picture_rect(at).unwrap();
        let s = ui.hu();
        let left = ui.page_left(ui.layout.pages[page].width);
        let top = ui.doc_top() - ui.scroll_y * s + ui.page_tops[page] * s;
        let (cx, cy) = (left + (rect.x + rect.w / 2.0) * s, top + (rect.y + rect.h / 2.0) * s);
        assert!(ui.picture_handle_at(cx, cy).is_none());
        let hit = ui.picture_move_at(cx, cy).expect("몸통을 눌렀다");
        ui.begin_picture_drag(hit, cx, cy);
        ui.picture_drag_to(cx + 2000.0 * s, cy + 1000.0 * s);
        assert!(ui.picture_dragging());
        ui.end_picture_drag();
        let (_, moved) = ui.selected_picture().unwrap();
        assert_eq!(moved.place.horz_offset - pic.place.horz_offset, 2000);
        assert_eq!(moved.place.vert_offset - pic.place.vert_offset, 1000);
        ui.undo();
        ui.select_picture_before_caret();
        let (_, back) = ui.selected_picture().unwrap();
        assert_eq!(back.place.horz_offset, pic.place.horz_offset);
    }

    #[test]
    fn ctrl_dragging_a_handle_crops_instead_of_resizing_and_undoes_in_one_step() {
        let mut ui = ui_with_picture();
        ui.ensure_layout();
        let (at, before) = ui.selected_picture().unwrap();
        let (page, rect) = ui.picture_rect(at).unwrap();
        let s = ui.hu();
        let left = ui.page_left(ui.layout.pages[page].width);
        let top = ui.doc_top() - ui.scroll_y * s + ui.page_tops[page] * s;
        let (hx, hy) = (left + (rect.x + rect.w) * s, top + (rect.y + rect.h / 2.0) * s);
        let hit = ui.picture_handle_at(hx, hy).expect("손잡이");
        assert_eq!(hit.handle, 3);
        ui.begin_picture_drag_mode(hit, hx, hy, true);
        ui.picture_drag_to(hx - rect.w / 4.0 * s, hy);
        ui.end_picture_drag();
        let (_, after) = ui.selected_picture().unwrap();
        assert!((after.width as f32 - before.width as f32 * 0.75).abs() < 2.0, "{} {}", before.width, after.width);
        assert_eq!(after.height, before.height);
        assert_eq!(after.clip[0], 0);
        assert!((after.clip[2] as f32 - before.dim.0 as f32 * 0.75).abs() < 2.0, "{:?}", after.clip);
        let (sb, sa) = (before.width as f32 / before.dim.0 as f32, after.width as f32 / (after.clip[2] - after.clip[0]) as f32);
        assert!((sb - sa).abs() < 0.002);
        ui.undo();
        ui.select_picture_before_caret();
        let (_, back) = ui.selected_picture().unwrap();
        assert_eq!(back.clip, before.clip);
        assert_eq!(back.width, before.width);
        ui.picture_op(PicOp::Crop([0, 0, 1000, 0]));
        let (_, c) = ui.selected_picture().unwrap();
        assert!(c.clip[2] < c.dim.0);
        ui.picture_op(PicOp::Uncrop);
        let (_, u) = ui.selected_picture().unwrap();
        assert_eq!(u.clip, [0, 0, u.dim.0, u.dim.1]);
        assert!((u.width - before.width).abs() <= 2);
        ui.picture_op(PicOp::Crop([0, 0, 1000, 0]));
        ui.picture_op(PicOp::Original);
        let (_, o) = ui.selected_picture().unwrap();
        assert_eq!((o.width, o.height), (o.clip[2] - o.clip[0], o.clip[3] - o.clip[1]));
    }

    #[test]
    fn the_wrap_menu_floats_the_picture_and_text_flows_beside_it_then_toggles_back() {
        let mut ui = Ui::new(Document::new(), FontSystem::new());
        ui.set_viewport(1000, 800, 1.0);
        ui.type_text(&"글이 그림 옆으로 흐르는지 보는 긴 문장입니다. ".repeat(24));
        ui.insert_picture(png(192, 192));
        ui.select_picture_before_caret();
        ui.picture_op(PicOp::Wrap);
        ui.ensure_layout();
        let (at, pic) = ui.selected_picture().expect("고른 그림");
        assert!(!pic.place.inline);
        assert_eq!(pic.place.wrap, firefly_model::Wrap::Square);
        let (page, rect) = ui.picture_rect(at).unwrap();
        let lay = ui.layout.place(0, 0).layout.clone();
        let p = &ui.layout.pages[page];
        let beside: Vec<_> = p.lines.iter().filter(|l| l.y < rect.y + rect.h && l.y + 500.0 > rect.y).collect();
        assert!(beside.len() >= 3, "{}", beside.len());
        for l in &beside {
            assert!(l.x + lay.lines[l.line].xs[0] >= rect.x + rect.w - 1.0);
        }
        ui.picture_op(PicOp::Wrap);
        ui.ensure_layout();
        let (at, pic) = ui.selected_picture().unwrap();
        assert_eq!(pic.place.wrap, firefly_model::Wrap::TopAndBottom);
        let (page, rect) = ui.picture_rect(at).unwrap();
        assert!(ui.layout.pages[page].lines.iter().all(|l| l.y >= rect.y + rect.h - 1.0 || l.y + 1.0 <= rect.y));
        ui.undo();
        ui.undo();
        ui.select_picture_before_caret();
        assert!(ui.selected_picture().unwrap().1.place.inline, "되돌리기 두 번에 글자처럼 놓인 그림");
    }

    #[test]
    fn dragging_never_pushes_the_picture_off_the_page() {
        let mut ui = ui_with_picture();
        ui.picture_op(PicOp::AsChar);
        ui.ensure_layout();
        let (at, pic) = ui.selected_picture().unwrap();
        let (page, rect) = ui.picture_rect(at).unwrap();
        let s = ui.hu();
        let left = ui.page_left(ui.layout.pages[page].width);
        let top = ui.doc_top() - ui.scroll_y * s + ui.page_tops[page] * s;
        let (cx, cy) = (left + (rect.x + rect.w / 2.0) * s, top + (rect.y + rect.h / 2.0) * s);
        let hit = ui.picture_move_at(cx, cy).unwrap();
        ui.begin_picture_drag(hit, cx, cy);
        ui.picture_drag_to(cx - 100000.0, cy - 100000.0);
        ui.end_picture_drag();
        let (_, moved) = ui.selected_picture().unwrap();
        assert_eq!(moved.place.horz_offset, pic.place.horz_offset - rect.x.round() as i32);
        assert_eq!(moved.place.vert_offset, pic.place.vert_offset - rect.y.round() as i32);
    }

    #[test]
    fn end_aligned_pictures_move_the_other_way() {
        let mut ui = ui_with_picture();
        ui.picture_op(PicOp::AsChar);
        let (at, mut pic) = ui.selected_picture().unwrap();
        pic.place.horz_align = Side::End;
        let obj = ui.editor.para_at(at).object_at(at.offset).map(|o| o.with_picture(pic.clone())).unwrap();
        ui.editor.replace_object(at, std::sync::Arc::new(obj));
        let n = firefly_model::OBJECT_CHAR.len_utf8();
        ui.editor.set_selection(firefly_model::Selection { anchor: at, focus: firefly_model::Pos { offset: at.offset + n, ..at } });
        ui.after_edit();
        ui.ensure_layout();
        let (page, rect) = ui.picture_rect(at).unwrap();
        let s = ui.hu();
        let left = ui.page_left(ui.layout.pages[page].width);
        let top = ui.doc_top() - ui.scroll_y * s + ui.page_tops[page] * s;
        let (cx, cy) = (left + (rect.x + rect.w / 2.0) * s, top + (rect.y + rect.h / 2.0) * s);
        let hit = ui.picture_move_at(cx, cy).unwrap();
        ui.begin_picture_drag(hit, cx, cy);
        ui.picture_drag_to(cx - 500.0 * s, cy);
        ui.end_picture_drag();
        let (_, moved) = ui.selected_picture().unwrap();
        assert_eq!(moved.place.horz_offset, pic.place.horz_offset + 500);
    }

    #[test]
    fn inline_pictures_are_not_moved_by_dragging() {
        let mut ui = ui_with_picture();
        ui.ensure_layout();
        let (at, _) = ui.selected_picture().unwrap();
        let (page, rect) = ui.picture_rect(at).unwrap();
        let s = ui.hu();
        let left = ui.page_left(ui.layout.pages[page].width);
        let top = ui.doc_top() - ui.scroll_y * s + ui.page_tops[page] * s;
        assert!(ui.picture_move_at(left + (rect.x + rect.w / 2.0) * s, top + (rect.y + rect.h / 2.0) * s).is_none());
    }

    #[test]
    fn copy_gives_back_the_original_file_and_size() {
        let mut ui = ui_with_picture();
        let (data, pic) = ui.selected_picture_source().expect("복사할 그림");
        assert!(data.starts_with(b"\x89PNG"));
        assert_eq!((pic.width, pic.height), (pic.dim.0, pic.dim.1));
        ui.insert_picture_sized(data.to_vec(), Some((3000, 1500)));
        assert_eq!(ui.editor.doc.bin_data.len(), 1);
        let (_, pasted) = ui.selected_picture().unwrap_or_else(|| {
            ui.select_picture_before_caret();
            ui.selected_picture().unwrap()
        });
        assert_eq!((pasted.width, pasted.height), (3000, 1500));
        ui.delete_selected_picture();
        assert!(ui.selected_picture().is_none());
    }
}
