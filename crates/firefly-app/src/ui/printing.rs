use super::{BoxMarks, Canvas, Painter, Ui, draw_block, draw_cell_boxes, draw_drawings, draw_line, draw_pictures};
use crate::glyphs::CapturedGlyph;

impl Ui {
    pub fn page_count(&mut self) -> usize {
        self.ensure_layout();
        self.layout.pages.len()
    }

    pub fn page_size_pt(&mut self, i: usize) -> Option<(f32, f32)> {
        self.ensure_layout();
        self.layout.pages.get(i).map(|p| (p.width / 100.0, p.height / 100.0))
    }

    pub fn render_page(&mut self, i: usize, dpi: f32) -> Option<(usize, usize, Vec<u32>)> {
        self.render_page_inner(i, dpi, false).map(|(w, h, px, _)| (w, h, px))
    }

    pub fn render_page_text(&mut self, i: usize, dpi: f32) -> Option<(usize, usize, Vec<u32>, Vec<CapturedGlyph>)> {
        self.render_page_inner(i, dpi, true)
    }

    pub fn fonts(&self) -> &firefly_layout::FontSystem {
        &self.engine.fonts
    }

    fn render_page_inner(&mut self, i: usize, dpi: f32, capture: bool) -> Option<(usize, usize, Vec<u32>, Vec<CapturedGlyph>)> {
        self.ensure_layout();
        let page = self.layout.pages.get(i)?;
        let s = dpi / 7200.0;
        let (w, h) = ((page.width * s).round() as usize, (page.height * s).round() as usize);
        if w == 0 || h == 0 || w * h > 200_000_000 {
            return None;
        }
        let mut px = vec![0xFF_FFFFu32; w * h];
        self.glyphs.capture = capture.then(Vec::new);
        {
            let mut cv = Canvas::new(&mut px, w, h);
            let Ui { layout, glyphs, engine, editor, images, shape_cache, .. } = self;
            let doc = &editor.doc;
            let page = &layout.pages[i];
            let clip = (0.0, h as f32);
            let origin = (0.0, 0.0);
            images.begin_frame();
            shape_cache.begin_frame();
            draw_cell_boxes(&mut cv, doc, page, origin, s, clip);
            draw_pictures(&mut cv, doc, images, page, origin, s, clip);
            let mut p = Painter { glyphs, fonts: &mut engine.fonts };
            draw_drawings(&mut cv, &mut p, doc, shape_cache, page, origin, s, clip, false, BoxMarks::NONE);
            for b in page.flow_blocks() {
                draw_block(&mut cv, &mut p, doc, b, origin, s, None, None, None, clip, 1.0);
            }
            for r in &page.rules {
                let y = (r.y * s).round();
                let t = (r.thickness * s).max(1.0).round();
                cv.fill(r.x * s, y, (r.x + r.w) * s, y + t, 0x3A3F46);
            }
            for v in &page.vrules {
                cv.fill(v.x * s, v.y0 * s, v.x * s + (s * 12.0).max(1.0).round(), v.y1 * s, 0x3A3F46);
            }
            if let Some(m) = &page.page_num {
                let lay = &m.layout;
                draw_line(&mut cv, &mut p, doc, &m.para, lay, 0, (m.x - lay.lines[0].xs[0]) * s, m.y * s, s);
            }
            for pl in &page.lines {
                let place = &layout.sections[page.section][pl.para];
                let para = &doc.sections[page.section].paras[pl.para];
                draw_line(&mut cv, &mut p, doc, para, &place.layout, pl.line, pl.x * s, pl.y * s, s);
            }
            draw_drawings(&mut cv, &mut p, doc, shape_cache, page, origin, s, clip, true, BoxMarks::NONE);
        }
        let glyphs = self.glyphs.capture.take().unwrap_or_default();
        Some((w, h, px, glyphs))
    }
}

#[cfg(test)]
mod tests {
    use firefly_layout::FontSystem;
    use firefly_model::Document;

    use super::*;

    #[test]
    fn a_page_renders_at_the_requested_resolution_without_editing_marks() {
        let mut ui = Ui::new(Document::new(), FontSystem::new());
        ui.set_viewport(900, 600, 1.0);
        ui.type_text("가나다 라마바");
        assert_eq!(ui.page_count(), 1);
        let (wpt, hpt) = ui.page_size_pt(0).unwrap();
        assert!((wpt - 595.0).abs() < 1.0 && (hpt - 842.0).abs() < 1.0, "{wpt} {hpt}");
        let (w, h, px) = ui.render_page(0, 144.0).unwrap();
        assert_eq!((w, h), ((wpt * 2.0).round() as usize, (hpt * 2.0).round() as usize));
        assert_eq!(px[0], 0xFF_FFFF);
        assert!(px.iter().any(|&p| p & 0xFF < 0x60), "글자가 그려져야 한다");
        assert!(!px.contains(&0xC2C7CE) && !px.contains(&0x101418));
        assert!(ui.render_page(5, 100.0).is_none());
    }

    #[test]
    fn footnote_numbers_go_into_the_pdf_text_as_shown() {
        let mut ui = Ui::new(Document::new(), FontSystem::new());
        ui.set_viewport(900, 600, 1.0);
        ui.type_text("가나다");
        ui.insert_footnote();
        ui.type_text("각주 글");
        ui.escape();
        let (_, _, _, glyphs) = ui.render_page_text(0, 72.0).unwrap();
        let text: String = glyphs.iter().map(|g| g.text.as_str()).collect();
        assert!(!text.contains('\u{FFFC}'), "{text}");
        assert_eq!(text.matches("1)").count(), 2, "{text}");
    }
}
