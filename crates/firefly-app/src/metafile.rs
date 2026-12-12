use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform};

use crate::image::Image;

const MAX_SIDE: f32 = 2048.0;
const DPI: f32 = 192.0;
const MAX_RECORDS: usize = 200_000;

struct Rd<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Rd<'a> {
    fn at(b: &'a [u8], i: usize) -> Self {
        Rd { b, i }
    }
    fn take<const N: usize>(&mut self) -> [u8; N] {
        let mut a = [0u8; N];
        if let Some(s) = self.b.get(self.i..self.i + N) {
            a.copy_from_slice(s);
        }
        self.i += N;
        a
    }
    fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.take())
    }
    fn i16(&mut self) -> i16 {
        i16::from_le_bytes(self.take())
    }
    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.take())
    }
    fn i32(&mut self) -> i32 {
        i32::from_le_bytes(self.take())
    }
    fn f32(&mut self) -> f32 {
        let v = f32::from_le_bytes(self.take());
        if v.is_finite() { v } else { 0.0 }
    }
}

pub fn is_metafile(d: &[u8]) -> bool {
    d.starts_with(&[0xD7, 0xCD, 0xC6, 0x9A]) || is_raw_wmf(d) || is_emf(d)
}

fn is_raw_wmf(d: &[u8]) -> bool {
    d.len() >= 18 && matches!(d[0..4], [1, 0, 9, 0] | [2, 0, 9, 0])
}

fn is_emf(d: &[u8]) -> bool {
    d.len() >= 88 && d[0..4] == [1, 0, 0, 0] && &d[40..44] == b" EMF"
}

pub fn render(d: &[u8]) -> Option<Image> {
    if is_emf(d) { render_emf(d) } else { render_wmf(d) }
}

fn canvas_size(w: f32, h: f32) -> Option<(u32, u32)> {
    if !(w.is_finite() && h.is_finite()) || w <= 0.0 || h <= 0.0 {
        return None;
    }
    let k = (MAX_SIDE / w.max(h)).min(1.0);
    Some(((w * k).round().max(1.0) as u32, (h * k).round().max(1.0) as u32))
}

fn to_image(pm: &Pixmap) -> Image {
    let px = pm.data().chunks_exact(4).map(|c| (c[3] as u32) << 24 | (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32).collect();
    Image { w: pm.width() as usize, h: pm.height() as usize, px }
}

fn colorref(v: u32) -> tiny_skia::Color {
    tiny_skia::Color::from_rgba8((v & 0xFF) as u8, (v >> 8 & 0xFF) as u8, (v >> 16 & 0xFF) as u8, 255)
}

#[derive(Clone, Copy)]
struct Pen {
    color: u32,
    width: f32,
    null: bool,
}

#[derive(Clone, Copy)]
struct Brush {
    color: u32,
    null: bool,
}

#[derive(Clone, Copy)]
enum Obj {
    Pen(Pen),
    Brush(Brush),
    Other,
}

const BLACK_PEN: Pen = Pen { color: 0, width: 0.0, null: false };
const WHITE_BRUSH: Brush = Brush { color: 0xFF_FFFF, null: false };

#[derive(Clone, Copy)]
struct Dc {
    pen: Pen,
    brush: Brush,
    winding: bool,
    pos: (f32, f32),
    win_org: (f32, f32),
    win_ext: Option<(f32, f32)>,
    view_org: (f32, f32),
    view_ext: Option<(f32, f32)>,
    world: [f32; 6],
}

impl Dc {
    fn new() -> Self {
        Dc {
            pen: BLACK_PEN,
            brush: WHITE_BRUSH,
            winding: false,
            pos: (0.0, 0.0),
            win_org: (0.0, 0.0),
            win_ext: None,
            view_org: (0.0, 0.0),
            view_ext: None,
            world: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        }
    }
}

struct Painter {
    pm: Pixmap,
    dc: Dc,
    stack: Vec<Dc>,
    objs: Vec<Option<Obj>>,
    dev: (f32, f32, f32, f32),
    path: Option<PathBuilder>,
}

impl Painter {
    fn new(w: u32, h: u32, dev: (f32, f32, f32, f32)) -> Option<Self> {
        Some(Painter { pm: Pixmap::new(w, h)?, dc: Dc::new(), stack: Vec::new(), objs: Vec::new(), dev, path: None })
    }

    fn map(&self, x: f32, y: f32) -> (f32, f32) {
        let w = self.dc.world;
        let (x, y) = (w[0] * x + w[2] * y + w[4], w[1] * x + w[3] * y + w[5]);
        let (x, y) = match (self.dc.win_ext, self.dc.view_ext) {
            (Some(we), Some(ve)) if we.0 != 0.0 && we.1 != 0.0 => {
                ((x - self.dc.win_org.0) * ve.0 / we.0 + self.dc.view_org.0, (y - self.dc.win_org.1) * ve.1 / we.1 + self.dc.view_org.1)
            }
            _ => (x - self.dc.win_org.0 + self.dc.view_org.0, y - self.dc.win_org.1 + self.dc.view_org.1),
        };
        let (x0, y0, sx, sy) = self.dev;
        ((x - x0) * sx, (y - y0) * sy)
    }

    fn scale_len(&self, v: f32) -> f32 {
        let (a, b) = self.map(0.0, 0.0);
        let (c, d) = self.map(v, 0.0);
        ((c - a).powi(2) + (d - b).powi(2)).sqrt()
    }

    fn add_obj(&mut self, o: Obj) {
        match self.objs.iter().position(Option::is_none) {
            Some(i) => self.objs[i] = Some(o),
            None => {
                if self.objs.len() < 65_536 {
                    self.objs.push(Some(o));
                }
            }
        }
    }

    fn put_obj(&mut self, i: usize, o: Obj) {
        if i < 65_536 {
            if self.objs.len() <= i {
                self.objs.resize(i + 1, None);
            }
            self.objs[i] = Some(o);
        }
    }

    fn select(&mut self, i: usize) {
        match self.objs.get(i).copied().flatten() {
            Some(Obj::Pen(p)) => self.dc.pen = p,
            Some(Obj::Brush(b)) => self.dc.brush = b,
            _ => {}
        }
    }

    fn delete(&mut self, i: usize) {
        if let Some(o) = self.objs.get_mut(i) {
            *o = None;
        }
    }

    fn save(&mut self) {
        if self.stack.len() < 256 {
            self.stack.push(self.dc);
        }
    }

    fn restore(&mut self, n: i32) {
        let k = if n < 0 { (-n) as usize } else { 1 };
        for _ in 0..k {
            if let Some(d) = self.stack.pop() {
                self.dc = d;
            }
        }
    }

    fn poly(&self, pts: &[(f32, f32)], close: bool) -> Option<tiny_skia::Path> {
        let mut pb = PathBuilder::new();
        self.poly_into(&mut pb, pts, close, false);
        pb.finish()
    }

    fn poly_into(&self, pb: &mut PathBuilder, pts: &[(f32, f32)], close: bool, cont: bool) {
        for (k, &(x, y)) in pts.iter().enumerate() {
            let (x, y) = self.map(x, y);
            if k == 0 && !(cont && !pb.is_empty()) {
                pb.move_to(x, y);
            } else {
                pb.line_to(x, y);
            }
        }
        if close && pts.len() > 2 {
            pb.close();
        }
    }

    fn fill(&mut self, path: &tiny_skia::Path) {
        if self.dc.brush.null {
            return;
        }
        let mut paint = Paint { anti_alias: true, ..Paint::default() };
        paint.set_color(colorref(self.dc.brush.color));
        let rule = if self.dc.winding { FillRule::Winding } else { FillRule::EvenOdd };
        self.pm.fill_path(path, &paint, rule, Transform::identity(), None);
    }

    fn stroke(&mut self, path: &tiny_skia::Path) {
        if self.dc.pen.null {
            return;
        }
        let mut paint = Paint { anti_alias: true, ..Paint::default() };
        paint.set_color(colorref(self.dc.pen.color));
        let w = if self.dc.pen.width <= 0.0 { 1.0 } else { self.scale_len(self.dc.pen.width).max(1.0) };
        self.pm.stroke_path(path, &paint, &Stroke { width: w, ..Stroke::default() }, Transform::identity(), None);
    }

    fn shape(&mut self, pts: &[(f32, f32)]) {
        if let Some(mut pb) = self.path.take() {
            self.poly_into(&mut pb, pts, true, false);
            self.path = Some(pb);
            return;
        }
        if let Some(p) = self.poly(pts, true) {
            self.fill(&p);
            self.stroke(&p);
        }
    }

    fn polyline(&mut self, pts: &[(f32, f32)], cont: bool) {
        if let Some(&last) = pts.last() {
            self.dc.pos = last;
        }
        if let Some(mut pb) = self.path.take() {
            self.poly_into(&mut pb, pts, false, cont);
            self.path = Some(pb);
            return;
        }
        if let Some(p) = self.poly(pts, false) {
            self.stroke(&p);
        }
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let from = self.dc.pos;
        self.polyline(&[from, (x, y)], true);
    }

    fn rect(&mut self, l: f32, t: f32, r: f32, b: f32) {
        self.shape(&[(l, t), (r, t), (r, b), (l, b)]);
    }

    fn ellipse(&mut self, l: f32, t: f32, r: f32, b: f32) {
        let (cx, cy, rx, ry) = ((l + r) / 2.0, (t + b) / 2.0, (r - l) / 2.0, (b - t) / 2.0);
        let pts: Vec<(f32, f32)> =
            (0..48).map(|k| k as f32 * std::f32::consts::TAU / 48.0).map(|a| (cx + rx * a.cos(), cy + ry * a.sin())).collect();
        self.shape(&pts);
    }

    fn round_rect(&mut self, l: f32, t: f32, r: f32, b: f32, ew: f32, eh: f32) {
        let (rx, ry) = ((ew / 2.0).abs().min((r - l).abs() / 2.0), (eh / 2.0).abs().min((b - t).abs() / 2.0));
        let (l, r) = (l.min(r), l.max(r));
        let (t, b) = (t.min(b), t.max(b));
        let mut pts = Vec::with_capacity(40);
        let corner = |cx: f32, cy: f32, a0: f32, pts: &mut Vec<(f32, f32)>| {
            for k in 0..=8 {
                let a = a0 + k as f32 * std::f32::consts::FRAC_PI_2 / 8.0;
                pts.push((cx + rx * a.cos(), cy + ry * a.sin()));
            }
        };
        use std::f32::consts::PI;
        corner(r - rx, t + ry, -PI / 2.0, &mut pts);
        corner(r - rx, b - ry, 0.0, &mut pts);
        corner(l + rx, b - ry, PI / 2.0, &mut pts);
        corner(l + rx, t + ry, PI, &mut pts);
        self.shape(&pts);
    }

    fn bezier(&mut self, pts: &[(f32, f32)], cont: bool) {
        if pts.len() < 4 {
            return;
        }
        let collecting = self.path.is_some();
        let mut pb = self.path.take().unwrap_or_else(PathBuilder::new);
        let (x, y) = self.map(pts[0].0, pts[0].1);
        if !(cont && collecting && !pb.is_empty()) {
            pb.move_to(x, y);
        }
        for c in pts[1..].chunks_exact(3) {
            let (a, b, e) = (self.map(c[0].0, c[0].1), self.map(c[1].0, c[1].1), self.map(c[2].0, c[2].1));
            pb.cubic_to(a.0, a.1, b.0, b.1, e.0, e.1);
        }
        let used = 1 + (pts.len() - 1) / 3 * 3;
        self.dc.pos = pts[used - 1];
        if collecting {
            self.path = Some(pb);
        } else if let Some(p) = pb.finish() {
            self.stroke(&p);
        }
    }

    fn dib(&mut self, dib: &[u8], dest: (f32, f32, f32, f32)) {
        let Some(img) = dib_image(dib) else { return };
        let Some(src) = image_pixmap(&img) else { return };
        let (x0, y0) = self.map(dest.0, dest.1);
        let (x1, y1) = self.map(dest.0 + dest.2, dest.1 + dest.3);
        let (w, h) = (x1 - x0, y1 - y0);
        if w.abs() < 0.5 || h.abs() < 0.5 {
            return;
        }
        let t = Transform::from_row(w / img.w as f32, 0.0, 0.0, h / img.h as f32, x0, y0);
        self.pm.draw_pixmap(0, 0, src.as_ref(), &PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..PixmapPaint::default() }, t, None);
    }
}

fn dib_image(dib: &[u8]) -> Option<Image> {
    let mut r = Rd::at(dib, 0);
    let hsize = r.u32() as usize;
    if !(12..=124).contains(&hsize) || dib.len() < hsize {
        return None;
    }
    let (bits, used) = if hsize == 12 {
        let mut c = Rd::at(dib, 10);
        (c.u16() as usize, 0usize)
    } else {
        let mut c = Rd::at(dib, 14);
        let bits = c.u16() as usize;
        let mut u = Rd::at(dib, 32);
        (bits, u.u32() as usize)
    };
    let compression = if hsize >= 40 { Rd::at(dib, 16).u32() } else { 0 };
    let entry = if hsize == 12 { 3 } else { 4 };
    let colors = if bits <= 8 { if used > 0 { used.min(256) } else { 1 << bits } } else { used.min(256) };
    let masks = if compression == 3 && hsize == 40 { 12 } else { 0 };
    let off = 14 + hsize + masks + colors * entry;
    let mut f = Vec::with_capacity(14 + dib.len());
    f.extend_from_slice(b"BM");
    f.extend_from_slice(&((14 + dib.len()) as u32).to_le_bytes());
    f.extend_from_slice(&[0; 4]);
    f.extend_from_slice(&(off as u32).to_le_bytes());
    f.extend_from_slice(dib);
    crate::image::decode(&f)
}

fn image_pixmap(img: &Image) -> Option<Pixmap> {
    let data: Vec<u8> =
        img.px.iter().flat_map(|&p| [(p >> 16 & 0xFF) as u8, (p >> 8 & 0xFF) as u8, (p & 0xFF) as u8, (p >> 24) as u8]).collect();
    Pixmap::from_vec(data, tiny_skia::IntSize::from_wh(img.w as u32, img.h as u32)?)
}

fn render_wmf(d: &[u8]) -> Option<Image> {
    let (start, bbox) = if d.starts_with(&[0xD7, 0xCD, 0xC6, 0x9A]) {
        let mut r = Rd::at(d, 6);
        let (l, t, rr, b) = (r.i16() as f32, r.i16() as f32, r.i16() as f32, r.i16() as f32);
        let inch = r.u16().max(1) as f32;
        (22, Some((l, t, rr, b, inch)))
    } else {
        (0, None)
    };
    if !is_raw_wmf(d.get(start..)?) {
        return None;
    }
    let header_words = Rd::at(d, start + 2).u16() as usize;
    let first = start + header_words.max(9) * 2;
    let window = bbox.map(|(l, t, r, b, _)| (l, t, r - l, b - t)).or_else(|| wmf_first_window(d, first));
    let (wx, wy, ww, wh) = window?;
    let inch = bbox.map_or(1440.0, |b| b.4);
    let (w, h) = canvas_size(ww.abs() / inch * DPI, wh.abs() / inch * DPI)?;
    let mut p = Painter::new(w, h, (0.0, 0.0, 1.0, 1.0))?;
    p.dc.win_org = (wx, wy);
    p.dc.win_ext = Some((ww, wh));
    p.dc.view_ext = Some((w as f32, h as f32));
    let mut i = first;
    for _ in 0..MAX_RECORDS {
        let mut r = Rd::at(d, i);
        let words = r.u32() as usize;
        let func = r.u16();
        if words < 3 || func == 0 {
            break;
        }
        let end = i.saturating_add(words * 2).min(d.len());
        let body = &d[(i + 6).min(end)..end];
        wmf_record(&mut p, func, body, bbox.is_some());
        i = end;
        if i >= d.len() {
            break;
        }
    }
    Some(to_image(&p.pm))
}

fn wmf_first_window(d: &[u8], first: usize) -> Option<(f32, f32, f32, f32)> {
    let (mut org, mut i) = ((0.0, 0.0), first);
    for _ in 0..MAX_RECORDS {
        let mut r = Rd::at(d, i);
        let words = r.u32() as usize;
        let func = r.u16();
        if words < 3 || func == 0 {
            return None;
        }
        match func {
            0x020B => {
                let y = r.i16() as f32;
                org = (r.i16() as f32, y);
            }
            0x020C => {
                let h = r.i16() as f32;
                let w = r.i16() as f32;
                return (w != 0.0 && h != 0.0).then_some((org.0, org.1, w, h));
            }
            _ => {}
        }
        i = i.saturating_add(words * 2);
        if i >= d.len() {
            return None;
        }
    }
    None
}

fn wmf_points(r: &mut Rd, n: usize) -> Vec<(f32, f32)> {
    (0..n.min(65_536)).map(|_| (r.i16() as f32, r.i16() as f32)).collect()
}

fn wmf_record(p: &mut Painter, func: u16, b: &[u8], placeable: bool) {
    let mut r = Rd::at(b, 0);
    match func {
        0x020B => {
            let y = r.i16() as f32;
            p.dc.win_org = (r.i16() as f32, y);
        }
        0x020C => {
            let h = r.i16() as f32;
            let w = r.i16() as f32;
            if w != 0.0 && h != 0.0 {
                p.dc.win_ext = Some((w, h));
            }
            let _ = placeable;
        }
        0x0106 => p.dc.winding = r.u16() == 2,
        0x02FA => {
            let style = r.u16();
            let width = r.i16() as f32;
            r.i16();
            let color = r.u32();
            p.add_obj(Obj::Pen(Pen { color, width: width.abs(), null: style & 0xF == 5 }));
        }
        0x02FC => {
            let style = r.u16();
            let color = r.u32();
            p.add_obj(Obj::Brush(Brush { color, null: style == 1 }));
        }
        0x01F9 | 0x0142 => p.add_obj(Obj::Brush(Brush { color: 0x80_8080, null: false })),
        0x02FB | 0x00F7 | 0x06FF => p.add_obj(Obj::Other),
        0x012D => p.select(r.u16() as usize),
        0x01F0 => p.delete(r.u16() as usize),
        0x001E => p.save(),
        0x0127 => p.restore(r.i16() as i32),
        0x0214 => {
            let y = r.i16() as f32;
            p.dc.pos = (r.i16() as f32, y);
        }
        0x0213 => {
            let y = r.i16() as f32;
            let x = r.i16() as f32;
            p.line_to(x, y);
        }
        0x0325 | 0x0324 => {
            let n = r.u16() as usize;
            let pts = wmf_points(&mut r, n);
            if func == 0x0324 {
                p.shape(&pts);
            } else {
                p.polyline(&pts, false);
            }
        }
        0x0538 => {
            let n = r.u16() as usize;
            let counts: Vec<usize> = (0..n.min(4096)).map(|_| r.u16() as usize).collect();
            let mut pb = PathBuilder::new();
            for c in counts {
                let pts = wmf_points(&mut r, c);
                p.poly_into(&mut pb, &pts, true, false);
            }
            if let Some(path) = pb.finish() {
                p.fill(&path);
                p.stroke(&path);
            }
        }
        0x041B | 0x0418 => {
            let (bt, rt, tp, lf) = (r.i16() as f32, r.i16() as f32, r.i16() as f32, r.i16() as f32);
            if func == 0x041B {
                p.rect(lf, tp, rt, bt);
            } else {
                p.ellipse(lf, tp, rt, bt);
            }
        }
        0x061C => {
            let (eh, ew) = (r.i16() as f32, r.i16() as f32);
            let (bt, rt, tp, lf) = (r.i16() as f32, r.i16() as f32, r.i16() as f32, r.i16() as f32);
            p.round_rect(lf, tp, rt, bt, ew, eh);
        }
        0x0B41 => {
            r.u32();
            for _ in 0..4 {
                r.i16();
            }
            let (dh, dw, dy, dx) = (r.i16() as f32, r.i16() as f32, r.i16() as f32, r.i16() as f32);
            if let Some(dib) = b.get(r.i..) {
                p.dib(dib, (dx, dy, dw, dh));
            }
        }
        0x0F43 => {
            r.u32();
            r.u16();
            for _ in 0..4 {
                r.i16();
            }
            let (dh, dw, dy, dx) = (r.i16() as f32, r.i16() as f32, r.i16() as f32, r.i16() as f32);
            if let Some(dib) = b.get(r.i..) {
                p.dib(dib, (dx, dy, dw, dh));
            }
        }
        0x0940 => {
            r.u32();
            r.i16();
            r.i16();
            let (h, w, dy, dx) = (r.i16() as f32, r.i16() as f32, r.i16() as f32, r.i16() as f32);
            if let Some(dib) = b.get(r.i..) {
                p.dib(dib, (dx, dy, w, h));
            }
        }
        _ => {}
    }
}

fn render_emf(d: &[u8]) -> Option<Image> {
    let mut r = Rd::at(d, 8);
    let (bl, bt, br, bb) = (r.i32() as f32, r.i32() as f32, r.i32() as f32, r.i32() as f32);
    let (fl, ft, fr, fb) = (r.i32() as f32, r.i32() as f32, r.i32() as f32, r.i32() as f32);
    let mut r = Rd::at(d, 72);
    let (dev_cx, dev_cy, mm_cx, mm_cy) = (r.i32() as f32, r.i32() as f32, r.i32() as f32, r.i32() as f32);
    let (ux, uy) = if dev_cx > 0.0 && dev_cy > 0.0 && mm_cx > 0.0 && mm_cy > 0.0 {
        (dev_cx / mm_cx, dev_cy / mm_cy)
    } else {
        (96.0 / 25.4, 96.0 / 25.4)
    };
    let (x0, y0, dw, dh) = if fr > fl && fb > ft {
        (fl / 100.0 * ux, ft / 100.0 * uy, (fr - fl) / 100.0 * ux, (fb - ft) / 100.0 * uy)
    } else {
        (bl, bt, br - bl + 1.0, bb - bt + 1.0)
    };
    let (w, h) = canvas_size(dw / ux / 25.4 * DPI, dh / uy / 25.4 * DPI)?;
    let mut p = Painter::new(w, h, (x0, y0, w as f32 / dw.max(1e-3), h as f32 / dh.max(1e-3)))?;
    let mut i = Rd::at(d, 4).u32() as usize;
    for _ in 0..MAX_RECORDS {
        let mut r = Rd::at(d, i);
        let kind = r.u32();
        let size = r.u32() as usize;
        if size < 8 || kind == 14 {
            break;
        }
        let end = i.saturating_add(size).min(d.len());
        let rec = &d[i..end];
        emf_record(&mut p, kind, rec);
        i = end;
        if i >= d.len() {
            break;
        }
    }
    Some(to_image(&p.pm))
}

fn stock(p: &mut Painter, n: u32) {
    match n {
        0 => p.dc.brush = WHITE_BRUSH,
        1 => p.dc.brush = Brush { color: 0xC0_C0C0, null: false },
        2 => p.dc.brush = Brush { color: 0x80_8080, null: false },
        3 => p.dc.brush = Brush { color: 0x40_4040, null: false },
        4 => p.dc.brush = Brush { color: 0, null: false },
        5 => p.dc.brush = Brush { color: 0, null: true },
        6 => p.dc.pen = Pen { color: 0xFF_FFFF, width: 0.0, null: false },
        7 => p.dc.pen = BLACK_PEN,
        8 => p.dc.pen = Pen { color: 0, width: 0.0, null: true },
        _ => {}
    }
}

fn emf_points16(r: &mut Rd, n: usize) -> Vec<(f32, f32)> {
    (0..n.min(1 << 20)).map(|_| (r.i16() as f32, r.i16() as f32)).collect()
}

fn emf_points32(r: &mut Rd, n: usize) -> Vec<(f32, f32)> {
    (0..n.min(1 << 20)).map(|_| (r.i32() as f32, r.i32() as f32)).collect()
}

fn emf_record(p: &mut Painter, kind: u32, rec: &[u8]) {
    let mut r = Rd::at(rec, 8);
    match kind {
        9 => {
            let (x, y) = (r.i32() as f32, r.i32() as f32);
            if x != 0.0 && y != 0.0 {
                p.dc.win_ext = Some((x, y));
            }
        }
        10 => p.dc.win_org = (r.i32() as f32, r.i32() as f32),
        11 => {
            let (x, y) = (r.i32() as f32, r.i32() as f32);
            if x != 0.0 && y != 0.0 {
                p.dc.view_ext = Some((x, y));
            }
        }
        12 => p.dc.view_org = (r.i32() as f32, r.i32() as f32),
        19 => p.dc.winding = r.u32() == 2,
        27 => {
            p.dc.pos = (r.i32() as f32, r.i32() as f32);
            let pos = p.dc.pos;
            if p.path.is_some() {
                let (x, y) = p.map(pos.0, pos.1);
                if let Some(pb) = p.path.as_mut() {
                    pb.move_to(x, y);
                }
            }
        }
        54 => {
            let (x, y) = (r.i32() as f32, r.i32() as f32);
            p.line_to(x, y);
        }
        33 => p.save(),
        34 => p.restore(r.i32()),
        35 | 36 => {
            let m = [r.f32(), r.f32(), r.f32(), r.f32(), r.f32(), r.f32()];
            let mode = if kind == 35 { 4 } else { r.u32() };
            let w = p.dc.world;
            let mul = |a: [f32; 6], b: [f32; 6]| {
                [
                    a[0] * b[0] + a[1] * b[2],
                    a[0] * b[1] + a[1] * b[3],
                    a[2] * b[0] + a[3] * b[2],
                    a[2] * b[1] + a[3] * b[3],
                    a[4] * b[0] + a[5] * b[2] + b[4],
                    a[4] * b[1] + a[5] * b[3] + b[5],
                ]
            };
            p.dc.world = match mode {
                1 => [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                2 => mul(m, w),
                3 => mul(w, m),
                _ => m,
            };
        }
        37 => {
            let h = r.u32();
            if h & 0x8000_0000 != 0 {
                stock(p, h & 0x7FFF_FFFF);
            } else {
                p.select(h as usize);
            }
        }
        38 => {
            let ih = r.u32() as usize;
            let style = r.u32();
            let width = r.i32() as f32;
            r.i32();
            let color = r.u32();
            p.put_obj(ih, Obj::Pen(Pen { color, width: width.abs(), null: style & 0xF == 5 }));
        }
        95 => {
            let ih = r.u32() as usize;
            for _ in 0..4 {
                r.u32();
            }
            let style = r.u32();
            let width = r.u32() as f32;
            r.u32();
            let color = r.u32();
            p.put_obj(ih, Obj::Pen(Pen { color, width, null: style & 0xF == 5 }));
        }
        39 => {
            let ih = r.u32() as usize;
            let style = r.u32();
            let color = r.u32();
            p.put_obj(ih, Obj::Brush(Brush { color, null: style == 1 }));
        }
        93 | 94 => {
            let ih = r.u32() as usize;
            p.put_obj(ih, Obj::Brush(Brush { color: 0x80_8080, null: false }));
        }
        40 => p.delete(r.u32() as usize),
        42 | 43 => {
            let (l, t, rr, b) = (r.i32() as f32, r.i32() as f32, r.i32() as f32, r.i32() as f32);
            if kind == 43 {
                p.rect(l, t, rr, b);
            } else {
                p.ellipse(l, t, rr, b);
            }
        }
        44 => {
            let (l, t, rr, b) = (r.i32() as f32, r.i32() as f32, r.i32() as f32, r.i32() as f32);
            let (ew, eh) = (r.i32() as f32, r.i32() as f32);
            p.round_rect(l, t, rr, b, ew, eh);
        }
        2..=8 | 85..=91 => {
            r.i = 24;
            let wide = kind <= 8;
            let base = if wide { kind } else { kind - 83 };
            let pts_of = |r: &mut Rd, n: usize| if wide { emf_points32(r, n) } else { emf_points16(r, n) };
            match base {
                7 | 8 => {
                    let groups = r.u32() as usize;
                    r.u32();
                    let counts: Vec<usize> = (0..groups.min(1 << 16)).map(|_| r.u32() as usize).collect();
                    let mut pb = PathBuilder::new();
                    for c in counts {
                        let pts = pts_of(&mut r, c);
                        p.poly_into(&mut pb, &pts, base == 8, false);
                    }
                    if let Some(path) = pb.finish() {
                        if base == 8 {
                            p.fill(&path);
                        }
                        p.stroke(&path);
                    }
                }
                _ => {
                    let n = r.u32() as usize;
                    let pts = pts_of(&mut r, n);
                    match base {
                        2 => p.bezier(&pts, false),
                        3 => p.shape(&pts),
                        4 => p.polyline(&pts, false),
                        5 | 6 => {
                            let mut all = vec![p.dc.pos];
                            all.extend(pts);
                            if base == 5 { p.bezier(&all, true) } else { p.polyline(&all, true) }
                        }
                        _ => {}
                    }
                }
            }
        }
        59 => p.path = Some(PathBuilder::new()),
        60 => {}
        61 => {
            if let Some(pb) = p.path.as_mut() {
                pb.close();
            }
        }
        62..=64 => {
            if let Some(path) = p.path.take().and_then(PathBuilder::finish) {
                if kind != 64 {
                    p.fill(&path);
                }
                if kind != 62 {
                    p.stroke(&path);
                }
            }
        }
        81 => {
            r.i = 24;
            let (dx, dy) = (r.i32() as f32, r.i32() as f32);
            for _ in 0..4 {
                r.i32();
            }
            let (off_bmi, cb_bmi, off_bits, cb_bits) = (r.u32() as usize, r.u32() as usize, r.u32() as usize, r.u32() as usize);
            r.u32();
            r.u32();
            let (cx, cy) = (r.i32() as f32, r.i32() as f32);
            let bmi = rec.get(off_bmi..off_bmi.saturating_add(cb_bmi));
            let bits = rec.get(off_bits..off_bits.saturating_add(cb_bits));
            if let (Some(bmi), Some(bits)) = (bmi, bits) {
                let mut dib = bmi.to_vec();
                dib.extend_from_slice(bits);
                p.dib(&dib, (dx, dy, cx, cy));
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(func: u16, params: &[i16]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&((3 + params.len()) as u32).to_le_bytes());
        v.extend_from_slice(&func.to_le_bytes());
        for p in params {
            v.extend_from_slice(&p.to_le_bytes());
        }
        v
    }

    fn sample_wmf() -> Vec<u8> {
        let mut d = Vec::new();
        d.extend_from_slice(&[0xD7, 0xCD, 0xC6, 0x9A, 0, 0]);
        for v in [0i16, 0, 1000, 1000] {
            d.extend_from_slice(&v.to_le_bytes());
        }
        d.extend_from_slice(&1000u16.to_le_bytes());
        d.extend_from_slice(&[0; 6]);
        d.extend_from_slice(&[1, 0, 9, 0, 0, 3]);
        d.extend_from_slice(&[0; 12]);
        d.extend(rec(0x020B, &[0, 0]));
        d.extend(rec(0x020C, &[1000, 1000]));
        d.extend(rec(0x02FC, &[0, 0x00FF, 0, 0]));
        d.extend(rec(0x02FA, &[5, 0, 0, 0, 0]));
        d.extend(rec(0x012D, &[0]));
        d.extend(rec(0x012D, &[1]));
        d.extend(rec(0x041B, &[500, 500, 0, 0]));
        d.extend(rec(0x01F0, &[0]));
        d.extend(rec(0x02FC, &[0, 0, 0x00FF, 0]));
        d.extend(rec(0x012D, &[0]));
        d.extend(rec(0x0418, &[1000, 1000, 500, 500]));
        d.extend(rec(0, &[]));
        d
    }

    fn at(img: &Image, x: usize, y: usize) -> u32 {
        img.px[y * img.w + x]
    }

    #[test]
    fn wmf_rectangle_and_ellipse_are_drawn_where_they_belong() {
        let d = sample_wmf();
        assert!(is_metafile(&d));
        let img = render(&d).expect("그림");
        assert_eq!((img.w, img.h), (192, 192), "1인치 = 192픽셀");
        assert_eq!(at(&img, 40, 40), 0xFFFF_0000, "왼쪽 위는 빨강");
        assert_eq!(at(&img, 144, 144), 0xFF00_00FF, "오른쪽 아래 가운데는 파랑");
        assert_eq!(at(&img, 180, 20) >> 24, 0, "그리지 않은 곳은 투명");
        assert_eq!(at(&img, 190, 190) >> 24, 0);
    }

    #[test]
    fn emf_polygon_with_stock_brush_fills() {
        let mut d = vec![0u8; 88];
        d[0] = 1;
        d[4..8].copy_from_slice(&88u32.to_le_bytes());
        for (k, v) in [0i32, 0, 99, 99, 0, 0, 2540, 2540].iter().enumerate() {
            d[8 + 4 * k..12 + 4 * k].copy_from_slice(&v.to_le_bytes());
        }
        d[40..44].copy_from_slice(b" EMF");
        let push = |d: &mut Vec<u8>, kind: u32, body: &[u8]| {
            d.extend_from_slice(&kind.to_le_bytes());
            d.extend_from_slice(&((8 + body.len()) as u32).to_le_bytes());
            d.extend_from_slice(body);
        };
        push(&mut d, 37, &(0x8000_0004u32).to_le_bytes());
        push(&mut d, 37, &(0x8000_0008u32).to_le_bytes());
        let mut body = vec![0u8; 16];
        body.extend_from_slice(&3u32.to_le_bytes());
        for v in [0i16, 0, 99, 0, 0, 99] {
            body.extend_from_slice(&v.to_le_bytes());
        }
        push(&mut d, 86, &body);
        push(&mut d, 14, &[0; 12]);
        let img = render(&d).expect("그림");
        assert_eq!((img.w, img.h), (192, 192), "25.4mm = 192픽셀");
        assert_eq!(at(&img, 20, 20), 0xFF00_0000, "삼각형 안");
        assert_eq!(at(&img, 170, 170) >> 24, 0, "삼각형 밖");
    }

    #[test]
    fn hangul_template_wmf_pictures_render() {
        let dir = std::path::Path::new(r"C:\Program Files (x86)\Hnc\Office 2020\HOffice110\Shared\HwpTemplate\Doc\ko-KR\HOME");
        let mut n = 0;
        for name in ["HOME01.HWT", "HOME02.HWT", "HOME08.HWT", "HOME10.HWT", "HOME28.HWT"] {
            let Ok(doc) = firefly_hwp::read_file(&dir.join(name)) else { continue };
            for b in doc.bin_data.iter().filter(|b| b.path.to_ascii_lowercase().ends_with(".wmf")) {
                assert!(is_metafile(&b.data), "{name} {}", b.path);
                let img = render(&b.data).unwrap_or_else(|| panic!("{name} {} 그리기 실패", b.path));
                let painted = img.px.iter().filter(|&&p| p >> 24 != 0).count();
                assert!(painted * 50 > img.px.len(), "{name} {} 칠한 곳 {painted}/{}", b.path, img.px.len());
                n += 1;
            }
        }
        assert!(n == 0 || n == 8, "WMF {n}개");
    }

    #[test]
    #[ignore]
    fn print_template_pictures() {
        let dir = std::path::Path::new(r"C:\Program Files (x86)\Hnc\Office 2020\HOffice110\Shared\HwpTemplate\Doc\ko-KR\HOME");
        for name in ["HOME01.HWT", "HOME02.HWT"] {
            let Ok(doc) = firefly_hwp::read_file(&dir.join(name)) else { continue };
            for b in &doc.bin_data {
                println!("{name} bin {} {} {} 바이트 머리 {:02X?}", b.id, b.path, b.data.len(), &b.data[..b.data.len().min(8)]);
                if let (Ok(out), Some(img)) = (std::env::var("FIREFLY_OUT"), render(&b.data)) {
                    let data: Vec<u8> = img
                        .px
                        .iter()
                        .flat_map(|&p| [(p >> 16 & 0xFF) as u8, (p >> 8 & 0xFF) as u8, (p & 0xFF) as u8, (p >> 24) as u8])
                        .collect();
                    let pm = Pixmap::from_vec(data, tiny_skia::IntSize::from_wh(img.w as u32, img.h as u32).unwrap()).unwrap();
                    pm.save_png(std::path::Path::new(&out).join(format!("{name}.png"))).unwrap();
                    println!("  {}x{}", img.w, img.h);
                    let mut counts = std::collections::HashMap::<u16, usize>::new();
                    let mut i = 22 + 18;
                    while i + 6 <= b.data.len() {
                        let words = u32::from_le_bytes(b.data[i..i + 4].try_into().unwrap()) as usize;
                        let f = u16::from_le_bytes(b.data[i + 4..i + 6].try_into().unwrap());
                        *counts.entry(f).or_default() += 1;
                        if words < 3 || f == 0 {
                            break;
                        }
                        i += words * 2;
                    }
                    let mut v: Vec<_> = counts.into_iter().collect();
                    v.sort();
                    println!("  레코드 {:04X?}", v);
                }
            }
            let mut objs = Vec::new();
            for p in doc.sections.iter().flat_map(|s| &s.paras).chain(doc.stories.iter().flat_map(|s| &s.paras)) {
                objs.extend(p.objects().iter().cloned());
            }
            for o in objs {
                if let Some(pic) = &o.picture {
                    println!("  그림 bin={} 찾음={} 풀림={}", pic.bin, doc.bin(&pic.bin).is_some(), doc.bin(&pic.bin).and_then(|b| crate::image::decode(&b.data)).is_some());
                }
                if let Some(d) = &o.drawing {
                    println!("  도형 {:?}", d.shapes.iter().map(|s| format!("{:?}", s.fill)).collect::<Vec<_>>());
                }
            }
        }
    }

    #[test]
    fn broken_metafiles_do_not_panic() {
        let d = sample_wmf();
        for cut in 0..d.len() {
            let _ = render(&d[..cut]);
        }
        let mut junk = d.clone();
        for k in (30..junk.len()).step_by(7) {
            junk[k] = junk[k].wrapping_mul(31).wrapping_add(k as u8);
        }
        let _ = render(&junk);
    }
}
