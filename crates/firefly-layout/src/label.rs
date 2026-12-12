use std::ops::Range;

use crate::font::{FontSystem, Resolved};

#[derive(Clone, Copy, Debug)]
pub struct LabelGlyph {
    pub font: Resolved,
    pub id: u16,
    pub x: f32,
    pub y: f32,
}

pub fn shape_label(fonts: &mut FontSystem, text: &str, family: &str, size: f32) -> (Vec<LabelGlyph>, f32) {
    shape_label_styled(fonts, text, family, size, false, false)
}

pub fn shape_label_styled(
    fonts: &mut FontSystem,
    text: &str,
    family: &str,
    size: f32,
    bold: bool,
    italic: bool,
) -> (Vec<LabelGlyph>, f32) {
    let base = fonts.resolve(family, bold, italic);
    let mut runs: Vec<(Resolved, Range<usize>)> = Vec::new();
    for (i, c) in text.char_indices() {
        let f = if c.is_whitespace() || fonts.has_glyph(base.id, c) {
            base
        } else {
            fonts.fallback_for(c, bold, italic).unwrap_or(base)
        };
        let end = i + c.len_utf8();
        match runs.last_mut() {
            Some((rf, r)) if *rf == f => r.end = end,
            _ => runs.push((f, i..end)),
        }
    }
    let mut out = Vec::with_capacity(text.len());
    let mut x = 0.0;
    for (f, r) in runs {
        let face = fonts.face(f.id);
        let mut buf = rustybuzz::UnicodeBuffer::new();
        buf.push_str(&text[r]);
        buf.guess_segment_properties();
        let shaped = rustybuzz::shape(&face.rb, &[], buf);
        let scale = size / face.upem;
        for (info, pos) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
            out.push(LabelGlyph {
                font: f,
                id: info.glyph_id as u16,
                x: x + pos.x_offset as f32 * scale,
                y: pos.y_offset as f32 * scale,
            });
            x += pos.x_advance as f32 * scale;
        }
    }
    (out, x)
}
