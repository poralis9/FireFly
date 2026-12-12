use std::sync::Arc;

use firefly_model::{Caption, CaptionSide, OBJECT_CHAR, Object, ObjectKind, Paragraph, Pos, Selection};

use super::Ui;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptionOp {
    Insert,
    Cycle,
    Side(CaptionSide),
    Remove,
}

impl Ui {
    pub(super) fn caption_target(&self) -> Option<Pos> {
        let (a, b) = self.editor.selection().ordered();
        let n = OBJECT_CHAR.len_utf8();
        if (a.story, a.section, a.para) == (b.story, b.section, b.para) && b.offset == a.offset + n {
            let o = self.editor.para_at(a).object_at(a.offset);
            if o.is_some_and(|o| o.table.is_some() || o.picture.is_some() || o.drawing.is_some() || o.equation.is_some()) {
                return Some(a);
            }
        }
        let id = self.editor.caret().story?;
        self.editor.caption_owner(id).or_else(|| self.table_ctx().map(|(at, _)| at))
    }

    pub fn caption_op(&mut self, op: CaptionOp) {
        let Some(at) = self.caption_target() else {
            self.message = Some(("표 칸에 커서를 두거나 그림·도형을 고른 뒤 쓰는 명령입니다".into(), true));
            return;
        };
        let Some(obj) = self.editor.para_at(at).object_at(at.offset).cloned() else { return };
        match op {
            CaptionOp::Insert => match obj.caption.as_deref() {
                Some(c) => {
                    let paras = &self.editor.doc.story(c.story).paras;
                    let (pi, off) = (paras.len() - 1, paras.last().map_or(0, Paragraph::len));
                    self.enter_caption(c.story, pi, off);
                }
                None => self.new_caption(at, &obj),
            },
            CaptionOp::Remove => {
                if obj.caption.is_none() {
                    return;
                }
                if self.editor.caret().story.is_some_and(|id| obj.caption.as_ref().is_some_and(|c| c.story == id)) {
                    self.editor.set_selection(Selection::caret(Pos { offset: at.offset + OBJECT_CHAR.len_utf8(), ..at }));
                }
                self.editor.seal();
                self.editor.replace_object(at, Arc::new(obj.with_caption(None)));
                self.editor.seal();
                self.dirty = true;
                self.after_edit();
            }
            CaptionOp::Cycle | CaptionOp::Side(_) => {
                let Some(mut c) = obj.caption.as_deref().copied() else {
                    self.message = Some(("캡션이 없습니다 (입력 ▸ 캡션 넣기)".into(), true));
                    return;
                };
                c.side = match op {
                    CaptionOp::Side(s) => s,
                    _ => match c.side {
                        CaptionSide::Bottom => CaptionSide::Top,
                        CaptionSide::Top => CaptionSide::Left,
                        CaptionSide::Left => CaptionSide::Right,
                        CaptionSide::Right => CaptionSide::Bottom,
                    },
                };
                self.editor.seal();
                self.editor.replace_object(at, Arc::new(obj.with_caption(Some(c))));
                self.editor.seal();
                self.dirty = true;
                self.after_edit();
            }
        }
    }

    fn new_caption(&mut self, at: Pos, obj: &Arc<Object>) {
        let (word, width) = if let Some(t) = &obj.table {
            ("표", t.width())
        } else if let Some(p) = &obj.picture {
            ("그림", p.width)
        } else if let Some(d) = &obj.drawing {
            ("그림", d.width)
        } else if let Some(e) = &obj.equation {
            ("수식", e.width)
        } else {
            return;
        };
        let same = |o: &Object| match word {
            "표" => o.table.is_some(),
            "수식" => o.equation.is_some(),
            _ => o.picture.is_some() || o.drawing.is_some(),
        };
        let before = self
            .editor
            .find_objects(|k| matches!(k, ObjectKind::Table | ObjectKind::Picture | ObjectKind::Drawing | ObjectKind::Equation))
            .into_iter()
            .filter(|p| at.story.is_some() || (p.section, p.para, p.offset) < (at.section, at.para, at.offset))
            .filter(|&p| self.editor.para_at(p).object_at(p.offset).is_some_and(|o| o.caption.is_some() && same(o)))
            .count();
        let typing = self.editor.typing_shape();
        let (ps, cs, st) = self.style_shapes("캡션", "Caption").unwrap_or((0, typing, 0));
        let mut para = Paragraph::new(cs, ps, st);
        para.push_str(&format!("{word} {} ", before + 1), cs);
        let end = para.len();
        let id = self.editor.new_story(vec![para]);
        self.editor.seal();
        self.editor.replace_object(at, Arc::new(obj.with_caption(Some(Caption::new(id, width)))));
        self.editor.seal();
        self.enter_caption(id, 0, end);
    }

    fn enter_caption(&mut self, id: firefly_model::StoryId, para: usize, offset: usize) {
        self.story_return = None;
        self.editor.set_selection(Selection::caret(Pos::in_story(id, para, offset)));
        self.dirty = true;
        self.after_edit();
    }
}

#[cfg(test)]
mod tests {
    use firefly_layout::FontSystem;
    use firefly_model::Document;

    use super::*;

    fn ui() -> Ui {
        let mut ui = Ui::new(Document::new(), FontSystem::new());
        ui.set_viewport(900, 700, 1.0);
        ui.type_text("앞 글");
        ui
    }

    #[test]
    fn a_table_caption_is_typed_into_laid_out_below_and_moves_and_undoes() {
        let mut ui = ui();
        ui.insert_table(2, 2);
        ui.ensure_layout();
        let (at, _) = ui.table_ctx().unwrap();
        let before_h = {
            let pg = &ui.layout.pages[0];
            pg.cell_boxes.iter().map(|b| b.rect.y + b.rect.h).fold(0.0f32, f32::max)
        };
        ui.caption_op(CaptionOp::Insert);
        let id = ui.editor.caret().story.unwrap();
        assert_eq!(ui.editor.caption_owner(id), Some(at), "커서가 캡션 글 안");
        ui.type_text("시험 표");
        assert_eq!(ui.editor.doc.story(id).paras[0].text(), "표 1 시험 표");
        ui.ensure_layout();
        let pg = &ui.layout.pages[0];
        let block = pg.cells.iter().find(|b| b.story == id).expect("캡션 블록");
        assert!(block.y > before_h, "캡션 {} 표 아래 {before_h}", block.y);
        ui.caption_op(CaptionOp::Side(CaptionSide::Top));
        ui.ensure_layout();
        let pg = &ui.layout.pages[0];
        let block = pg.cells.iter().find(|b| b.story == id).expect("캡션 블록");
        let table_top = pg.cell_boxes.iter().map(|b| b.rect.y).fold(f32::MAX, f32::min);
        assert!(block.y < table_top, "캡션 {} 표 위 {table_top}", block.y);
        ui.caption_op(CaptionOp::Remove);
        assert!(ui.editor.para_at(at).object_at(at.offset).unwrap().caption.is_none());
        ui.undo();
        assert!(ui.editor.para_at(at).object_at(at.offset).unwrap().caption.is_some());
    }

    #[test]
    fn captions_survive_saving_in_both_formats() {
        let mut ui = ui();
        ui.insert_table(1, 2);
        ui.caption_op(CaptionOp::Insert);
        ui.type_text("캡션 글");
        ui.caption_op(CaptionOp::Side(CaptionSide::Top));
        let doc = &ui.editor.doc;
        for (name, back) in [
            ("hwpx", firefly_hwpx::read(&firefly_hwpx::write(doc).unwrap()).unwrap()),
            ("hwp", firefly_hwp::read(&firefly_hwp::write(doc)).unwrap()),
        ] {
            let o = back.sections[0].paras.iter().flat_map(|p| p.objects()).find(|o| o.table.is_some()).expect(name);
            let c = o.caption.as_deref().unwrap_or_else(|| panic!("{name} 캡션"));
            assert_eq!(c.side, CaptionSide::Top, "{name}");
            assert_eq!(back.story(c.story).paras[0].text(), "표 1 캡션 글", "{name}");
            let again = if name == "hwp" { firefly_hwp::read(&firefly_hwp::write(&back)).unwrap() } else { firefly_hwpx::read(&firefly_hwpx::write(&back).unwrap()).unwrap() };
            let o2 = again.sections[0].paras.iter().flat_map(|p| p.objects()).find(|o| o.table.is_some()).unwrap();
            assert_eq!(again.story(o2.caption.as_ref().unwrap().story).paras[0].text(), "표 1 캡션 글", "{name} 다시");
        }
    }
}
