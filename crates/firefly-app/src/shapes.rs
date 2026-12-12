use std::collections::HashMap;
use std::sync::Arc;

use firefly_layout::DrawBox;
use firefly_model::{Arrow, ArrowKind, Color, Fill, Geom, LineShape, Shape};
use tiny_skia::{
    Color as SkColor, FillRule, GradientStop, LinearGradient, Paint, Path, PathBuilder, Pixmap, Point, SpreadMode, StrokeDash,
    Transform,
};

fn sk(c: Color, alpha: u8) -> SkColor {
    SkColor::from_rgba8(c.r(), c.g(), c.b(), alpha)
}

fn poly(pts: &[(f32, f32)], close: bool) -> Option<Path> {
    let (first, rest) = pts.split_first()?;
    if rest.is_empty() {
        return None;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(first.0, first.1);
    for &(x, y) in rest {
        pb.line_to(x, y);
    }
    if close {
        pb.close();
    }
    pb.finish()
}

fn round_rect(pts: &[(f32, f32); 4], round: u8) -> Option<Path> {
    let (p0, p1, p3) = (pts[0], pts[1], pts[3]);
    let (ux, uy) = (p1.0 - p0.0, p1.1 - p0.1);
    let (vx, vy) = (p3.0 - p0.0, p3.1 - p0.1);
    let (w, h) = ((ux * ux + uy * uy).sqrt(), (vx * vx + vy * vy).sqrt());
    if w < 1e-3 || h < 1e-3 {
        return None;
    }
    let r = w.min(h) * (round.min(50) as f32 / 100.0);
    let k = r * 0.552_284_8;
    let mut pb = PathBuilder::new();
    pb.move_to(r, 0.0);
    pb.line_to(w - r, 0.0);
    pb.cubic_to(w - r + k, 0.0, w, r - k, w, r);
    pb.line_to(w, h - r);
    pb.cubic_to(w, h - r + k, w - r + k, h, w - r, h);
    pb.line_to(r, h);
    pb.cubic_to(r - k, h, 0.0, h - r + k, 0.0, h - r);
    pb.line_to(0.0, r);
    pb.cubic_to(0.0, r - k, r - k, 0.0, r, 0.0);
    pb.close();
    pb.finish()?.transform(Transform::from_row(ux / w, uy / w, vx / h, vy / h, p0.0, p0.1))
}

fn curve_path(pts: &[(f32, f32)], curved: &[bool]) -> Option<Path> {
    let (first, rest) = pts.split_first()?;
    if rest.is_empty() {
        return None;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(first.0, first.1);
    for i in 0..pts.len() - 1 {
        let q = pts[i + 1];
        if curved.get(i).copied().unwrap_or(false) {
            let (c1, c2) = firefly_model::curve_controls(pts, i);
            pb.cubic_to(c1.0, c1.1, c2.0, c2.1, q.0, q.1);
        } else {
            pb.line_to(q.0, q.1);
        }
    }
    pb.finish()
}

fn near(a: (f32, f32), b: (f32, f32)) -> bool {
    (a.0 - b.0).abs() < 1.0 && (a.1 - b.1).abs() < 1.0
}

fn path_of(g: &Geom) -> Option<Path> {
    match g {
        Geom::Rect { pts, round } if *round > 0 => round_rect(pts, *round),
        Geom::Rect { pts, .. } => poly(pts, true),
        Geom::Polygon(pts) => match pts.split_last() {
            Some((last, rest)) if rest.len() >= 2 && near(*last, rest[0]) => poly(rest, true),
            _ => poly(pts, false),
        },
        Geom::Line(pts) => poly(pts, false),
        Geom::Curve { pts, curved } => curve_path(pts, curved),
        Geom::Arc { close, .. } => poly(&g.points(), *close != 0),
        Geom::Ellipse { center, ax1, ax2 } => {
            let unit = PathBuilder::from_circle(0.0, 0.0, 1.0)?;
            unit.transform(Transform::from_row(ax1.0, ax1.1, ax2.0, ax2.1, center.0, center.1))
        }
    }
}

fn arrow_size(a: Arrow, line_w: f32) -> (f32, f32) {
    let base = (line_w * 3.0).max(324.0);
    let (wk, lk) = a.scale();
    (base * wk / 2.0, base * lk)
}

fn arrow_path(a: Arrow, tip: (f32, f32), dir: (f32, f32), line_w: f32) -> Option<(Path, bool)> {
    let len = (dir.0 * dir.0 + dir.1 * dir.1).sqrt();
    if a.kind == ArrowKind::None || len < 1e-6 {
        return None;
    }
    let (ux, uy) = (dir.0 / len, dir.1 / len);
    let (nx, ny) = (-uy, ux);
    let (hw, l) = arrow_size(a, line_w);
    let at = |back: f32, side: f32| (tip.0 - ux * back + nx * side, tip.1 - uy * back + ny * side);
    let path = match a.kind {
        ArrowKind::None => return None,
        ArrowKind::Arrow => poly(&[tip, at(l, hw), at(l, -hw)], true),
        ArrowKind::Spear => poly(&[tip, at(l, hw * 0.7), at(l * 1.3, 0.0), at(l, -hw * 0.7)], true),
        ArrowKind::Concave => poly(&[tip, at(l, hw), at(l * 0.65, 0.0), at(l, -hw)], true),
        ArrowKind::Diamond => poly(&[at(-l / 2.0, 0.0), at(0.0, hw), at(l / 2.0, 0.0), at(0.0, -hw)], true),
        ArrowKind::Square => poly(&[at(-hw, hw), at(hw, hw), at(hw, -hw), at(-hw, -hw)], true),
        ArrowKind::Circle => PathBuilder::from_circle(tip.0, tip.1, hw),
    }?;
    let fill = a.fill || matches!(a.kind, ArrowKind::Arrow | ArrowKind::Spear | ArrowKind::Concave);
    Some((path, fill))
}

fn trim_for_arrows(g: &Geom, head: Arrow, tail: Arrow, line_w: f32) -> Geom {
    let mut pts = match g {
        Geom::Line(p) => p.clone(),
        Geom::Curve { .. } => g.points(),
        _ => return g.clone(),
    };
    if pts.len() < 2 {
        return g.clone();
    }
    let pull = |a: Arrow, at: usize, toward: usize, pts: &mut Vec<(f32, f32)>| {
        if !matches!(a.kind, ArrowKind::Arrow | ArrowKind::Spear | ArrowKind::Concave) {
            return;
        }
        let (p, q) = (pts[at], pts[toward]);
        let (dx, dy) = (q.0 - p.0, q.1 - p.1);
        let len = (dx * dx + dy * dy).sqrt();
        let cut = (arrow_size(a, line_w).1 * 0.6).min(len * 0.5);
        if len > 1e-3 {
            pts[at] = (p.0 + dx / len * cut, p.1 + dy / len * cut);
        }
    };
    let n = pts.len();
    pull(head, 0, 1, &mut pts);
    pull(tail, n - 1, n - 2, &mut pts);
    Geom::Line(pts)
}

fn dash_of(shape: LineShape, w: f32) -> Option<StrokeDash> {
    let w = w.max(1.0);
    let pattern: Vec<f32> = match shape {
        LineShape::Dash | LineShape::LongDash => vec![5.0 * w, 3.0 * w],
        LineShape::Dot | LineShape::Circle => vec![w, 2.0 * w],
        LineShape::DashDot => vec![5.0 * w, 2.0 * w, w, 2.0 * w],
        LineShape::DashDotDot => vec![5.0 * w, 2.0 * w, w, 2.0 * w, w, 2.0 * w],
        _ => return None,
    };
    StrokeDash::new(pattern, 0.0)
}

fn shader(fill: &Fill, bounds: (f32, f32, f32, f32)) -> Option<Paint<'static>> {
    let mut paint = Paint { anti_alias: true, ..Paint::default() };
    match fill {
        Fill::None => return None,
        Fill::Solid(c) => paint.set_color(sk(*c, 255)),
        Fill::Gradient { from, to, angle } => {
            let (x, y, w, h) = bounds;
            let (cx, cy) = (x + w / 2.0, y + h / 2.0);
            let a = angle.to_radians();
            let (dx, dy) = (a.cos(), a.sin());
            let half = ((w * dx.abs() + h * dy.abs()) / 2.0).max(1.0);
            let stops = vec![GradientStop::new(0.0, sk(*from, 255)), GradientStop::new(1.0, sk(*to, 255))];
            let g = LinearGradient::new(
                Point::from_xy(cx - dx * half, cy - dy * half),
                Point::from_xy(cx + dx * half, cy + dy * half),
                stops,
                SpreadMode::Pad,
                Transform::identity(),
            )?;
            paint.shader = g;
        }
    }
    Some(paint)
}

fn draw_shape(pm: &mut Pixmap, s: &Shape, scale: f32, pad: f32) {
    let Some(path) = path_of(&s.geom) else { return };
    let to_px = Transform::from_scale(scale, scale).post_translate(pad, pad);
    if let Some(paint) = shader(&s.fill, s.geom.bounds()) {
        pm.fill_path(&path, &paint, FillRule::Winding, to_px, None);
    }
    if let Some(st) = s.stroke {
        let w = (st.width * scale).max(1.0);
        let mut paint = Paint { anti_alias: true, ..Paint::default() };
        paint.set_color(sk(st.color, 255));
        let stroke = tiny_skia::Stroke { width: w / scale, dash: dash_of(st.shape, w / scale), ..tiny_skia::Stroke::default() };
        let line = if st.head.kind != ArrowKind::None || st.tail.kind != ArrowKind::None {
            path_of(&trim_for_arrows(&s.geom, st.head, st.tail, st.width)).unwrap_or(path)
        } else {
            path
        };
        pm.stroke_path(&line, &paint, &stroke, to_px, None);
        if let Some(((h0, hd), (t0, td))) = s.geom.ends() {
            let solid = tiny_skia::Stroke { width: w / scale, ..tiny_skia::Stroke::default() };
            for (a, tip, dir) in [(st.head, h0, hd), (st.tail, t0, td)] {
                match arrow_path(a, tip, dir, st.width) {
                    Some((p, true)) => pm.fill_path(&p, &paint, FillRule::Winding, to_px, None),
                    Some((p, false)) => pm.stroke_path(&p, &paint, &solid, to_px, None),
                    None => {}
                }
            }
        }
    }
}

pub const PAD: u32 = 4;

pub fn render(draw: &DrawBox, w: f32, h: f32, scale: f32) -> Option<Pixmap> {
    let (sx, sy) = draw.shadow.map_or((0.0, 0.0), |s| (s.dx.max(0.0) * scale, s.dy.max(0.0) * scale));
    let pw = (w * scale + sx).ceil() as u32 + 2 * PAD;
    let ph = (h * scale + sy).ceil() as u32 + 2 * PAD;
    if pw == 0 || ph == 0 || pw > 8192 || ph > 8192 {
        return None;
    }
    let mut pm = Pixmap::new(pw, ph)?;
    if let Some(sh) = draw.shadow {
        for s in &draw.shapes {
            draw_shadow(&mut pm, s, &sh, scale, PAD as f32);
        }
    }
    for s in &draw.shapes {
        draw_shape(&mut pm, s, scale, PAD as f32);
    }
    Some(pm)
}

fn draw_shadow(pm: &mut Pixmap, s: &Shape, sh: &firefly_model::DrawShadow, scale: f32, pad: f32) {
    let Some(path) = path_of(&s.geom) else { return };
    let to_px = Transform::from_translate(sh.dx, sh.dy).post_scale(scale, scale).post_translate(pad, pad);
    let mut paint = Paint { anti_alias: true, ..Paint::default() };
    paint.set_color(sk(sh.color, 255));
    if s.geom.is_closed() && (s.fill != Fill::None || s.text.is_some()) {
        pm.fill_path(&path, &paint, FillRule::Winding, to_px, None);
    }
    if let Some(st) = s.stroke {
        let w = (st.width * scale).max(1.0) / scale;
        pm.stroke_path(&path, &paint, &tiny_skia::Stroke { width: w, ..tiny_skia::Stroke::default() }, to_px, None);
    }
}

#[derive(Default)]
pub struct ShapeCache {
    map: HashMap<(usize, i32), (u64, Vec<u32>, u32, u32, Arc<DrawBox>)>,
    frame: u64,
}

impl ShapeCache {
    pub fn begin_frame(&mut self) {
        self.frame += 1;
        let f = self.frame;
        self.map.retain(|_, v| v.0 + 1 >= f);
    }

    pub fn get(&mut self, draw: &Arc<DrawBox>, w: f32, h: f32, scale: f32) -> Option<(&[u32], u32, u32)> {
        let key = (Arc::as_ptr(draw) as usize, (scale * 1000.0) as i32);
        if !self.map.contains_key(&key) {
            let pm = render(draw, w, h, scale)?;
            self.map.insert(key, (self.frame, to_argb(&pm), pm.width(), pm.height(), draw.clone()));
        }
        let e = self.map.get_mut(&key)?;
        e.0 = self.frame;
        Some((&e.1, e.2, e.3))
    }
}

pub fn to_argb(pm: &Pixmap) -> Vec<u32> {
    pm.data().chunks_exact(4).map(|p| (p[3] as u32) << 24 | (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use firefly_layout::DrawBox;
    use firefly_model::Stroke;

    fn draw_with(shape: Shape) -> DrawBox {
        DrawBox { obj: 0, shapes: vec![shape], texts: vec![None], front: false, z_order: 0, shadow: None }
    }

    #[test]
    fn rounded_corners_stay_empty_and_arrow_heads_are_drawn() {
        let rect = Shape { geom: Geom::rect(0.0, 0.0, 1000.0, 1000.0, 50), fill: Fill::Solid(Color(0xFF0000)), stroke: None, text: None };
        let pm = render(&draw_with(rect), 1000.0, 1000.0, 0.1).unwrap();
        assert_eq!(px(&pm, PAD + 1, PAD + 1)[3], 0, "반원 모서리는 비어 있다");
        assert_eq!(px(&pm, PAD + 50, PAD + 50), [255, 0, 0, 255]);
        let st = Stroke { tail: Arrow::ARROW, ..Stroke::plain(Color::BLACK, 30.0, LineShape::Solid) };
        let line = Shape { geom: Geom::Line(vec![(0.0, 500.0), (4000.0, 500.0)]), fill: Fill::None, stroke: Some(st), text: None };
        let pm = render(&draw_with(line), 4000.0, 1000.0, 0.1).unwrap();
        let dark = |x: u32| (PAD + 30..PAD + 70).filter(|&y| px(&pm, x, y)[3] > 128).count();
        assert!(dark(PAD + 390) > dark(PAD + 50) + 4, "{} {}", dark(PAD + 390), dark(PAD + 50));
    }

    #[test]
    fn the_cache_keeps_the_shape_alive_so_its_address_is_not_reused() {
        let rect = Shape { geom: Geom::rect(0.0, 0.0, 1000.0, 500.0, 0), fill: Fill::Solid(Color(0xFF0000)), stroke: None, text: None };
        let a = Arc::new(draw_with(rect));
        let mut cache = ShapeCache::default();
        cache.begin_frame();
        assert!(cache.get(&a, 1000.0, 500.0, 0.1).is_some());
        assert_eq!(Arc::strong_count(&a), 2, "캐시에 있는 동안은 캐시도 쥐고 있어야 한다");
        cache.begin_frame();
        cache.begin_frame();
        assert_eq!(Arc::strong_count(&a), 1);
    }

    fn px(pm: &Pixmap, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * pm.width() + x) * 4) as usize;
        [pm.data()[i], pm.data()[i + 1], pm.data()[i + 2], pm.data()[i + 3]]
    }

    #[test]
    fn filled_rect_and_ellipse_cover_their_area() {
        let rect = Shape {
            geom: Geom::Polygon(vec![(0.0, 0.0), (1000.0, 0.0), (1000.0, 500.0), (0.0, 500.0)]),
            fill: Fill::Solid(Color(0xFF0000)),
            stroke: None,
            text: None,
        };
        let pm = render(&draw_with(rect), 1000.0, 500.0, 0.1).unwrap();
        let (cx, cy) = (PAD + 50, PAD + 25);
        assert_eq!(px(&pm, cx, cy), [255, 0, 0, 255]);
        assert_eq!(px(&pm, 0, 0)[3], 0, "여유 칸은 투명하다");
        let ell = Shape {
            geom: Geom::Ellipse { center: (500.0, 250.0), ax1: (500.0, 0.0), ax2: (0.0, 250.0) },
            fill: Fill::Solid(Color(0x0000FF)),
            stroke: None,
            text: None,
        };
        let pm = render(&draw_with(ell), 1000.0, 500.0, 0.1).unwrap();
        assert_eq!(px(&pm, cx, cy), [0, 0, 255, 255]);
        assert_eq!(px(&pm, PAD + 1, PAD + 1)[3], 0);
    }

    #[test]
    fn dashed_line_leaves_gaps_and_gradient_blends() {
        let line = Shape {
            geom: Geom::Line(vec![(0.0, 250.0), (2000.0, 250.0)]),
            fill: Fill::None,
            stroke: Some(Stroke::plain(Color::BLACK, 100.0, LineShape::Dash)),
            text: None,
        };
        let pm = render(&draw_with(line), 2000.0, 500.0, 0.1).unwrap();
        let y = PAD + 25;
        let on = (PAD..PAD + 200).filter(|&x| px(&pm, x, y)[3] > 200).count();
        assert!(on > 20 && on < 190, "점선이 이어지거나 비면 안 된다: {on}");
        let rect = Shape {
            geom: Geom::Polygon(vec![(0.0, 0.0), (1000.0, 0.0), (1000.0, 500.0), (0.0, 500.0)]),
            fill: Fill::Gradient { from: Color(0xFFFFFF), to: Color(0x000000), angle: 0.0 },
            stroke: None,
            text: None,
        };
        let pm = render(&draw_with(rect), 1000.0, 500.0, 0.1).unwrap();
        let left = px(&pm, PAD + 2, PAD + 25)[0];
        let right = px(&pm, PAD + 97, PAD + 25)[0];
        assert!(left > 200 && right < 60, "{left} {right}");
    }
}
