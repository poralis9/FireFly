use std::collections::HashMap;

use firefly_layout::{FontId, FontSystem, Resolved};
use rustybuzz::ttf_parser::{GlyphId, OutlineBuilder};
use tiny_skia::{FillRule, Mask, PathBuilder, Stroke, Transform};

const SUBPIXEL_STEPS: f32 = 4.0;
const MAX_BYTES: usize = 64 << 20;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    font: u32,
    glyph: u16,
    size: u32,
    sx: u16,
    sub: u8,
    bold: bool,
    italic: bool,
}

pub struct GlyphImage {
    pub left: i32,
    pub top: i32,
    pub w: usize,
    pub h: usize,
    pub alpha: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct CapturedGlyph {
    pub font: Resolved,
    pub glyph: u16,
    pub size_px: f32,
    pub scale_x: f32,
    pub x: f32,
    pub y: f32,
    pub color: u32,
    pub text: String,
    pub clip: [i32; 4],
}

pub struct GlyphCache {
    map: HashMap<Key, Option<GlyphImage>>,
    bytes: usize,
    contrast: [u8; 256],
    pub capture: Option<Vec<CapturedGlyph>>,
    pub equations: HashMap<(String, i32), std::rc::Rc<firefly_layout::EqLayout>>,
}

impl GlyphCache {
    pub fn new() -> Self {
        let mut contrast = [0u8; 256];
        for (i, v) in contrast.iter_mut().enumerate() {
            *v = ((i as f32 / 255.0).powf(0.8) * 255.0 + 0.5) as u8;
        }
        GlyphCache { map: HashMap::new(), bytes: 0, contrast, capture: None, equations: HashMap::new() }
    }

    pub fn get(
        &mut self,
        fonts: &FontSystem,
        font: Resolved,
        glyph: u16,
        size_px: f32,
        scale_x: f32,
        pen_x: f32,
    ) -> Option<(i32, &GlyphImage)> {
        if size_px < 0.5 || size_px > 2000.0 {
            return None;
        }
        let ix = pen_x.floor();
        let sub = (((pen_x - ix) * SUBPIXEL_STEPS) as u8).min(SUBPIXEL_STEPS as u8 - 1);
        let key = Key {
            font: font.id.0,
            glyph,
            size: (size_px * 64.0).round() as u32,
            sx: (scale_x * 1000.0).round() as u16,
            sub,
            bold: font.synth_bold,
            italic: font.synth_italic,
        };
        if !self.map.contains_key(&key) {
            if self.bytes > MAX_BYTES {
                self.map.clear();
                self.bytes = 0;
            }
            let img = rasterize(fonts, key, &self.contrast);
            self.bytes += img.as_ref().map_or(16, |i| i.alpha.len() + 48);
            self.map.insert(key, img);
        }
        self.map.get(&key).and_then(|i| i.as_ref()).map(|img| (ix as i32, img))
    }
}

struct Outline(PathBuilder);

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.quad_to(x1, y1, x, y);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.cubic_to(x1, y1, x2, y2, x, y);
    }
    fn close(&mut self) {
        self.0.close();
    }
}

fn rasterize(fonts: &FontSystem, k: Key, contrast: &[u8; 256]) -> Option<GlyphImage> {
    let face = fonts.face(FontId(k.font));
    let mut ob = Outline(PathBuilder::new());
    face.rb.outline_glyph(GlyphId(k.glyph), &mut ob)?;
    let path = ob.0.finish()?;
    let size = k.size as f32 / 64.0;
    let s = size / face.upem;
    let sx = k.sx as f32 / 1000.0;
    let sub = k.sub as f32 / SUBPIXEL_STEPS;
    let skew = if k.italic { 0.2 * s } else { 0.0 };
    let path = path.transform(Transform::from_row(s * sx, 0.0, skew, -s, sub, 0.0))?;
    let embolden = if k.bold { (size * 0.035).max(0.6) } else { 0.0 };
    let stroked = if k.bold { path.stroke(&Stroke { width: embolden, ..Stroke::default() }, 1.0) } else { None };

    let b = path.bounds();
    let pad = embolden / 2.0 + 1.0;
    let left = (b.left() - pad).floor() as i32;
    let top = (b.top() - pad).floor() as i32;
    let w = ((b.right() + pad).ceil() as i32 - left).max(1) as u32;
    let h = ((b.bottom() + pad).ceil() as i32 - top).max(1) as u32;
    let t = Transform::from_translate(-left as f32, -top as f32);
    let mut mask = Mask::new(w, h)?;
    mask.fill_path(&path, FillRule::Winding, true, t);
    let mut alpha = mask.data().to_vec();
    if let Some(sp) = stroked {
        let mut m2 = Mask::new(w, h)?;
        m2.fill_path(&sp, FillRule::Winding, true, t);
        for (a, &b) in alpha.iter_mut().zip(m2.data()) {
            *a = (*a).max(b);
        }
    }
    for a in &mut alpha {
        *a = contrast[*a as usize];
    }
    Some(GlyphImage { left, top, w: w as usize, h: h as usize, alpha })
}
