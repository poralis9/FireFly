use crate::canvas::Canvas;
use crate::find::Field;
use crate::widgets::{HAlign, Painter, R, color};

pub const TEMPLATES: &[(&str, &str)] = &[
    ("분수", "{} over {}"),
    ("√", "sqrt {}"),
    ("x²", "^{}"),
    ("x₂", "_{}"),
    ("Σ", "sum _{} ^{} "),
    ("∫", "int _{} ^{} "),
    ("lim", "lim _{} "),
    ("( )", "left ( {} right )"),
    ("행렬", "pmatrix{{} & {} # {} & {}}"),
    ("α", "alpha "),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EqHit {
    Field,
    Template(usize),
    Ok,
    Cancel,
}

pub struct EqBar {
    pub field: Field,
    pub active: bool,
    pub hover: Option<EqHit>,
}

struct Laid {
    frame: R,
    field: R,
    templates: Vec<R>,
    ok: R,
    cancel: R,
    label_x: f32,
    fs: f32,
}

const ROW: f32 = 26.0;
const GAP: f32 = 6.0;

impl EqBar {
    pub fn new(script: &str) -> Self {
        let mut field = Field::default();
        field.set(script);
        field.select_all();
        EqBar { field, active: true, hover: None }
    }

    pub fn height(scale: f32) -> f32 {
        ((ROW + 2.0 * GAP) * scale).round()
    }

    pub fn insert_template(&mut self, k: usize) {
        let Some(&(_, snippet)) = TEMPLATES.get(k) else { return };
        let sel = self.field.selected().to_string();
        let hole = snippet.find("{}");
        let (text, caret_in) = match hole {
            Some(h) if !sel.is_empty() => {
                let t = format!("{}{{{}}}{}", &snippet[..h], sel, &snippet[h + 2..]);
                let after = t.len() - (snippet.len() - h - 2);
                (t, after)
            }
            Some(h) => (snippet.to_string(), h + 1),
            None => (snippet.to_string(), snippet.len()),
        };
        let start = self.field.selection().map_or(self.field.caret, |(a, _)| a);
        self.field.insert(&text);
        self.field.caret = start + caret_in;
        self.field.anchor = self.field.caret;
    }

    fn layout(&self, p: &mut Painter, scale: f32, width: f32, top: f32) -> Laid {
        let s = |v: f32| (v * scale).round();
        let fs = s(12.5);
        let (row_h, gap, pad) = (s(ROW), s(GAP), s(12.0));
        let y = top + gap;
        let btn_w = |p: &mut Painter, t: &str| (p.measure(t, fs) + s(18.0)).round().max(row_h);
        let ok_w = btn_w(p, "확인");
        let cancel_w = btn_w(p, "취소");
        let cancel = R::new(width - pad - cancel_w, y, width - pad, y + row_h);
        let ok = R::new(cancel.x0 - gap - ok_w, y, cancel.x0 - gap, y + row_h);
        let fx = pad + s(40.0);
        let tw: Vec<f32> = TEMPLATES.iter().map(|(t, _)| btn_w(p, t)).collect();
        let all_t: f32 = tw.iter().sum::<f32>() + gap * tw.len() as f32;
        let room = ok.x0 - gap * 2.0 - fx;
        let field_w = (room - all_t).clamp(s(220.0), s(560.0)).min(room.max(s(120.0)));
        let field = R::new(fx, y, fx + field_w, y + row_h);
        let mut x = field.x1 + gap * 2.0;
        let mut templates = Vec::new();
        for w in tw {
            if x + w > ok.x0 - gap {
                break;
            }
            templates.push(R::new(x, y, x + w, y + row_h));
            x += w + gap;
        }
        Laid { frame: R::new(0.0, top, width, top + Self::height(scale)), field, templates, ok, cancel, label_x: pad, fs }
    }

    pub fn hit(&self, p: &mut Painter, scale: f32, width: f32, top: f32, x: f32, y: f32) -> Option<EqHit> {
        let l = self.layout(p, scale, width, top);
        if l.field.contains(x, y) {
            return Some(EqHit::Field);
        }
        if l.ok.contains(x, y) {
            return Some(EqHit::Ok);
        }
        if l.cancel.contains(x, y) {
            return Some(EqHit::Cancel);
        }
        l.templates.iter().position(|r| r.contains(x, y)).map(EqHit::Template)
    }

    fn scroll(p: &mut Painter, f: &Field, fs: f32, inner_w: f32) -> (String, f32, f32) {
        let shown = f.effective();
        let caret = f.caret + f.preedit.len();
        let cx = p.measure(&shown[..caret], fs);
        (shown, cx, (cx - inner_w).max(0.0))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn click_field(&mut self, p: &mut Painter, scale: f32, width: f32, top: f32, x: f32, extend: bool) {
        let l = self.layout(p, scale, width, top);
        let pad = (8.0 * scale).round();
        self.active = true;
        let f = &mut self.field;
        f.preedit.clear();
        let (shown, _, shift) = Self::scroll(p, f, l.fs, l.field.w() - 2.0 * pad);
        let rel = x - (l.field.x0 + pad) + shift;
        let mut best = (f32::MAX, 0usize);
        for i in shown.char_indices().map(|(i, _)| i).chain([shown.len()]) {
            let d = (p.measure(&shown[..i], l.fs) - rel).abs();
            if d < best.0 {
                best = (d, i);
            }
        }
        f.caret = best.1;
        if !extend {
            f.anchor = best.1;
        }
    }

    pub fn caret_rect(&self, p: &mut Painter, scale: f32, width: f32, top: f32) -> Option<(f32, f32, f32)> {
        if !self.active {
            return None;
        }
        let l = self.layout(p, scale, width, top);
        let pad = (8.0 * scale).round();
        let (_, cx, shift) = Self::scroll(p, &self.field, l.fs, l.field.w() - 2.0 * pad);
        Some((l.field.x0 + pad + cx - shift, l.field.y0, l.field.h()))
    }

    pub fn draw(&self, cv: &mut Canvas, p: &mut Painter, scale: f32, width: f32, top: f32, caret_on: bool) {
        let l = self.layout(p, scale, width, top);
        let line = scale.max(1.0).round();
        let f = l.frame;
        cv.reset_clip();
        cv.fill(f.x0, f.y0, f.x1, f.y1, color::BAR);
        cv.fill(f.x0, f.y1 - line, f.x1, f.y1, color::LINE);
        let base = |r: &R| (r.y0 + r.h() * 0.5 + l.fs * 0.36).round();
        p.text(cv, "수식", l.label_x, base(&l.field), l.fs, 0x6B727C, HAlign::Left);
        let r = l.field;
        let focused = self.active;
        cv.fill(r.x0, r.y0, r.x1, r.y1, color::FIELD);
        let edge = if focused || self.hover == Some(EqHit::Field) { color::PRIMARY } else { color::FIELD_LINE };
        cv.stroke(r.x0, r.y0, r.x1, r.y1, if focused { 2.0 * line } else { line }, edge);
        let pad = (8.0 * scale).round();
        let fld = &self.field;
        let (shown, cx, shift) = Self::scroll(p, fld, l.fs, r.w() - 2.0 * pad);
        cv.set_clip((r.x0 + line * 2.0) as i32, r.y0 as i32, (r.x1 - line * 2.0) as i32, r.y1 as i32);
        let x0 = r.x0 + pad - shift;
        if let Some((a, b)) = fld.selection().filter(|_| focused) {
            let xa = p.measure(&shown[..a], l.fs);
            let xb = p.measure(&shown[..b], l.fs);
            cv.fill_alpha(x0 + xa, r.y0 + 4.0 * scale, x0 + xb, r.y1 - 4.0 * scale, color::PRIMARY, 60);
        }
        if shown.is_empty() && !focused {
            p.text(cv, "예: {a+b} over 2", x0, base(&r), l.fs, color::MUTED, HAlign::Left);
        }
        p.text(cv, &shown, x0, base(&r), l.fs, color::TEXT, HAlign::Left);
        if !fld.preedit.is_empty() {
            let xa = p.measure(&shown[..fld.caret], l.fs);
            let xb = p.measure(&shown[..fld.caret + fld.preedit.len()], l.fs);
            cv.fill(x0 + xa, r.y1 - 6.0 * scale, x0 + xb, r.y1 - 6.0 * scale + line, color::PRIMARY);
        }
        if focused && caret_on {
            let x = (x0 + cx).round();
            cv.fill(x, r.y0 + 5.0 * scale, x + line, r.y1 - 5.0 * scale, color::TEXT);
        }
        cv.reset_clip();
        let button = |cv: &mut Canvas, p: &mut Painter, r: R, text: &str, hit: EqHit, primary: bool| {
            let hovered = self.hover == Some(hit);
            if primary {
                cv.fill(r.x0, r.y0, r.x1, r.y1, if hovered { 0x1F5FC4 } else { color::PRIMARY });
            } else if hovered {
                cv.fill(r.x0, r.y0, r.x1, r.y1, color::HOVER);
            }
            if !primary {
                cv.stroke(r.x0, r.y0, r.x1, r.y1, line, if hovered { color::POPUP_LINE } else { color::FIELD_LINE });
            }
            let fg = if primary { 0xFFFFFF } else { color::TEXT };
            p.text(cv, text, r.cx(), base(&r), l.fs, fg, HAlign::Center);
        };
        for (k, r) in l.templates.iter().enumerate() {
            button(cv, p, *r, TEMPLATES[k].0, EqHit::Template(k), false);
        }
        button(cv, p, l.ok, "확인", EqHit::Ok, true);
        button(cv, p, l.cancel, "취소", EqHit::Cancel, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_put_the_caret_in_the_first_hole_and_wrap_the_selection() {
        let mut b = EqBar::new("");
        b.insert_template(0);
        assert_eq!(b.field.text, "{} over {}");
        assert_eq!(b.field.caret, 1);
        b.field.insert("a+b");
        assert_eq!(b.field.text, "{a+b} over {}");
        let mut b = EqBar::new("x+1");
        b.insert_template(1);
        assert_eq!(b.field.text, "sqrt {x+1}");
        assert_eq!(b.field.caret, b.field.text.len());
        let mut b = EqBar::new("");
        b.insert_template(9);
        assert_eq!((b.field.text.as_str(), b.field.caret), ("alpha ", 6));
    }
}
