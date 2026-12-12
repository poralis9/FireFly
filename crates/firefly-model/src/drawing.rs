use crate::{CellAlign, Color, HwpUnit, LineShape, Margins, Placement, StoryId, Wrap};

#[derive(Clone, Debug, PartialEq)]
pub enum Geom {
    Rect { pts: [(f32, f32); 4], round: u8 },
    Polygon(Vec<(f32, f32)>),
    Ellipse { center: (f32, f32), ax1: (f32, f32), ax2: (f32, f32) },
    Arc { center: (f32, f32), ax1: (f32, f32), ax2: (f32, f32), close: u8 },
    Line(Vec<(f32, f32)>),
    Curve { pts: Vec<(f32, f32)>, curved: Vec<bool> },
}

const ARC_STEPS: usize = 24;

const CURVE_STEPS: usize = 16;

pub fn curve_controls(pts: &[(f32, f32)], i: usize) -> ((f32, f32), (f32, f32)) {
    let n = pts.len();
    let tangent = |k: usize| {
        let (a, b) = (pts[k.saturating_sub(1)], pts[(k + 1).min(n - 1)]);
        let s = if k == 0 || k == n - 1 { 1.0 } else { 0.5 };
        ((b.0 - a.0) * s, (b.1 - a.1) * s)
    };
    let (p, q) = (pts[i], pts[i + 1]);
    let (m0, m1) = (tangent(i), tangent(i + 1));
    ((p.0 + m0.0 / 3.0, p.1 + m0.1 / 3.0), (q.0 - m1.0 / 3.0, q.1 - m1.1 / 3.0))
}

fn curve_points(pts: &[(f32, f32)], curved: &[bool]) -> Vec<(f32, f32)> {
    let Some(&first) = pts.first() else { return Vec::new() };
    let mut out = vec![first];
    for i in 0..pts.len().saturating_sub(1) {
        let (p, q) = (pts[i], pts[i + 1]);
        if !curved.get(i).copied().unwrap_or(false) {
            out.push(q);
            continue;
        }
        let (c1, c2) = curve_controls(pts, i);
        for k in 1..=CURVE_STEPS {
            let t = k as f32 / CURVE_STEPS as f32;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            out.push((a * p.0 + b * c1.0 + c * c2.0 + d * q.0, a * p.1 + b * c1.1 + c * c2.1 + d * q.1));
        }
    }
    out
}

impl Geom {
    pub fn rect(x: f32, y: f32, w: f32, h: f32, round: u8) -> Geom {
        Geom::Rect { pts: [(x, y), (x + w, y), (x + w, y + h), (x, y + h)], round }
    }

    pub fn ellipse_in(x: f32, y: f32, w: f32, h: f32) -> Geom {
        Geom::Ellipse { center: (x + w / 2.0, y + h / 2.0), ax1: (w / 2.0, 0.0), ax2: (0.0, h / 2.0) }
    }

    pub fn arc_points(center: (f32, f32), ax1: (f32, f32), ax2: (f32, f32)) -> Vec<(f32, f32)> {
        (0..=ARC_STEPS)
            .map(|k| {
                let (s, c) = (k as f32 / ARC_STEPS as f32 * std::f32::consts::FRAC_PI_2).sin_cos();
                (center.0 + ax1.0 * c + ax2.0 * s, center.1 + ax1.1 * c + ax2.1 * s)
            })
            .collect()
    }

    pub fn is_closed(&self) -> bool {
        match self {
            Geom::Rect { .. } | Geom::Polygon(_) | Geom::Ellipse { .. } => true,
            Geom::Arc { close, .. } => *close != 0,
            Geom::Line(_) | Geom::Curve { .. } => false,
        }
    }

    pub fn points(&self) -> Vec<(f32, f32)> {
        match self {
            Geom::Rect { pts, .. } => pts.to_vec(),
            Geom::Polygon(p) | Geom::Line(p) => p.clone(),
            Geom::Curve { pts, curved } => curve_points(pts, curved),
            Geom::Arc { center, ax1, ax2, close } => {
                let mut p = Geom::arc_points(*center, *ax1, *ax2);
                if *close == 1 {
                    p.push(*center);
                }
                p
            }
            Geom::Ellipse { .. } => Vec::new(),
        }
    }

    pub fn bounds(&self) -> (f32, f32, f32, f32) {
        let pts: Vec<(f32, f32)> = match self {
            Geom::Ellipse { center: (cx, cy), ax1, ax2 } => {
                let rx = (ax1.0 * ax1.0 + ax2.0 * ax2.0).sqrt();
                let ry = (ax1.1 * ax1.1 + ax2.1 * ax2.1).sqrt();
                vec![(cx - rx, cy - ry), (cx + rx, cy + ry)]
            }
            _ => self.points(),
        };
        let Some(&(x0, y0)) = pts.first() else { return (0.0, 0.0, 0.0, 0.0) };
        let (mut a, mut b, mut c, mut d) = (x0, y0, x0, y0);
        for &(x, y) in &pts {
            a = a.min(x);
            b = b.min(y);
            c = c.max(x);
            d = d.max(y);
        }
        (a, b, c - a, d - b)
    }

    pub fn transformed(&self, m: &Affine) -> Geom {
        let map = |p: &[(f32, f32)]| p.iter().map(|&v| m.apply(v)).collect::<Vec<_>>();
        match self {
            Geom::Rect { pts, round } => Geom::Rect { pts: pts.map(|v| m.apply(v)), round: *round },
            Geom::Polygon(p) => Geom::Polygon(map(p)),
            Geom::Line(p) => Geom::Line(map(p)),
            Geom::Curve { pts, curved } => Geom::Curve { pts: map(pts), curved: curved.clone() },
            Geom::Ellipse { center, ax1, ax2 } => {
                Geom::Ellipse { center: m.apply(*center), ax1: m.apply_vec(*ax1), ax2: m.apply_vec(*ax2) }
            }
            Geom::Arc { center, ax1, ax2, close } => {
                Geom::Arc { center: m.apply(*center), ax1: m.apply_vec(*ax1), ax2: m.apply_vec(*ax2), close: *close }
            }
        }
    }

    pub fn ends(&self) -> Option<(((f32, f32), (f32, f32)), ((f32, f32), (f32, f32)))> {
        let p = match self {
            Geom::Line(p) => p.clone(),
            Geom::Arc { close: 0, .. } | Geom::Curve { .. } => self.points(),
            _ => return None,
        };
        let dir = |a: (f32, f32), rest: &mut dyn Iterator<Item = (f32, f32)>| {
            rest.map(|b| (a.0 - b.0, a.1 - b.1)).find(|d| d.0.abs() + d.1.abs() > 1e-3).map(|d| (a, d))
        };
        let (first, last) = (*p.first()?, *p.last()?);
        let head = dir(first, &mut p.iter().copied().skip(1))?;
        let tail = dir(last, &mut p.iter().rev().copied().skip(1))?;
        Some((head, tail))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Fill {
    None,
    Solid(Color),
    Gradient { from: Color, to: Color, angle: f32 },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ArrowKind {
    #[default]
    None,
    Arrow,
    Spear,
    Concave,
    Diamond,
    Circle,
    Square,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Arrow {
    pub kind: ArrowKind,
    pub size: u8,
    pub fill: bool,
}

impl Arrow {
    pub const NONE: Arrow = Arrow { kind: ArrowKind::None, size: 0, fill: false };
    pub const ARROW: Arrow = Arrow { kind: ArrowKind::Arrow, size: 4, fill: true };

    pub fn scale(self) -> (f32, f32) {
        let k = |v: u8| [2.5, 3.5, 5.0][(v as usize).min(2)];
        (k(self.size / 3), k(self.size % 3))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    pub color: Color,
    pub width: f32,
    pub shape: LineShape,
    pub head: Arrow,
    pub tail: Arrow,
}

impl Stroke {
    pub fn plain(color: Color, width: f32, shape: LineShape) -> Stroke {
        Stroke { color, width, shape, head: Arrow::NONE, tail: Arrow::NONE }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeText {
    pub story: StoryId,
    pub margin: [HwpUnit; 4],
    pub valign: CellAlign,
}

impl ShapeText {
    pub fn new(story: StoryId) -> ShapeText {
        ShapeText { story, margin: [283; 4], valign: CellAlign::Center }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub geom: Geom,
    pub fill: Fill,
    pub stroke: Option<Stroke>,
    pub text: Option<ShapeText>,
}

impl Shape {
    pub fn hit(&self, p: (f32, f32), tol: f32, inside: bool) -> bool {
        let solid = inside && self.geom.is_closed() && (self.fill != Fill::None || self.text.is_some());
        let tol = tol + self.stroke.map_or(0.0, |s| s.width / 2.0);
        if let Geom::Ellipse { center, ax1, ax2 } = &self.geom {
            let det = ax1.0 * ax2.1 - ax2.0 * ax1.1;
            if det.abs() < 1e-6 {
                return false;
            }
            let (dx, dy) = (p.0 - center.0, p.1 - center.1);
            let (u, v) = ((dx * ax2.1 - dy * ax2.0) / det, (dy * ax1.0 - dx * ax1.1) / det);
            let r = (u * u + v * v).sqrt();
            let min_axis = (ax1.0.hypot(ax1.1)).min(ax2.0.hypot(ax2.1)).max(1.0);
            return (solid && r <= 1.0) || (r - 1.0).abs() * min_axis <= tol;
        }
        let pts = self.geom.points();
        if pts.len() < 2 {
            return false;
        }
        let closed = self.geom.is_closed();
        let seg = |a: (f32, f32), b: (f32, f32)| {
            let (vx, vy) = (b.0 - a.0, b.1 - a.1);
            let len2 = vx * vx + vy * vy;
            let t = if len2 > 0.0 { (((p.0 - a.0) * vx + (p.1 - a.1) * vy) / len2).clamp(0.0, 1.0) } else { 0.0 };
            (p.0 - a.0 - t * vx).hypot(p.1 - a.1 - t * vy)
        };
        let n = pts.len();
        let edges = if closed { n } else { n - 1 };
        if (0..edges).any(|i| seg(pts[i], pts[(i + 1) % n]) <= tol) {
            return true;
        }
        solid && {
            let mut inside = false;
            for i in 0..n {
                let (a, b) = (pts[i], pts[(i + 1) % n]);
                if (a.1 > p.1) != (b.1 > p.1) && p.0 < a.0 + (p.1 - a.1) / (b.1 - a.1) * (b.0 - a.0) {
                    inside = !inside;
                }
            }
            inside
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Drawing {
    pub place: Placement,
    pub width: HwpUnit,
    pub height: HwpUnit,
    pub out_margin: Margins,
    pub shapes: Vec<Shape>,
    pub shadow: Option<DrawShadow>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawShadow {
    pub color: Color,
    pub dx: f32,
    pub dy: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeKind {
    Rect,
    RoundRect,
    Ellipse,
    Line,
    Arrow,
    TextBox,
}

impl Drawing {
    pub fn outer(&self) -> (HwpUnit, HwpUnit) {
        let m = self.out_margin;
        (self.width + m.left + m.right, self.height + m.top + m.bottom)
    }

    pub fn new_shape(kind: ShapeKind, w: HwpUnit, h: HwpUnit, flip: bool, story: Option<StoryId>) -> Drawing {
        let (fw, fh) = (w as f32, h as f32);
        let line = Stroke::plain(Color::BLACK, 33.0, LineShape::Solid);
        let (geom, fill, stroke) = match kind {
            ShapeKind::Rect | ShapeKind::TextBox => (Geom::rect(0.0, 0.0, fw, fh, 0), Fill::Solid(Color::WHITE), line),
            ShapeKind::RoundRect => (Geom::rect(0.0, 0.0, fw, fh, 20), Fill::Solid(Color::WHITE), line),
            ShapeKind::Ellipse => (Geom::ellipse_in(0.0, 0.0, fw, fh), Fill::Solid(Color::WHITE), line),
            ShapeKind::Line | ShapeKind::Arrow => {
                let pts = if flip { vec![(0.0, fh), (fw, 0.0)] } else { vec![(0.0, 0.0), (fw, fh)] };
                let tail = if kind == ShapeKind::Arrow { Arrow::ARROW } else { Arrow::NONE };
                (Geom::Line(pts), Fill::None, Stroke { tail, ..line })
            }
        };
        let text = story.filter(|_| kind == ShapeKind::TextBox).map(ShapeText::new);
        let place = Placement { inline: false, wrap: Wrap::InFront, flow_with_text: false, allow_overlap: true, ..Placement::default() };
        Drawing {
            place,
            width: w.max(1),
            height: h.max(1),
            out_margin: Margins::default(),
            shapes: vec![Shape { geom, fill, stroke: Some(stroke), text }],
            shadow: None,
        }
    }

    pub fn resized(&self, w: HwpUnit, h: HwpUnit) -> Drawing {
        let (w, h) = (w.max(1), h.max(1));
        let sx = if self.width > 0 { w as f32 / self.width as f32 } else { 1.0 };
        let sy = if self.height > 0 { h as f32 / self.height as f32 } else { 1.0 };
        let m = Affine { a: sx, d: sy, ..Affine::IDENTITY };
        let shapes = self.shapes.iter().map(|s| Shape { geom: s.geom.transformed(&m), ..s.clone() }).collect();
        Drawing { width: w, height: h, shapes, ..self.clone() }
    }

    pub fn stories(&self) -> impl Iterator<Item = StoryId> + '_ {
        self.shapes.iter().filter_map(|s| s.text.map(|t| t.story))
    }

    pub fn for_each_shape(&mut self, mut f: impl FnMut(&mut Shape)) {
        for s in &mut self.shapes {
            f(s);
        }
    }

    pub fn turn(&mut self, t: Turn) {
        let (w, h) = (self.width as f32, self.height as f32);
        let (pt, vec): (Box<dyn Fn((f32, f32)) -> (f32, f32)>, Box<dyn Fn((f32, f32)) -> (f32, f32)>) = match t {
            Turn::FlipH => (Box::new(move |(x, y)| (w - x, y)), Box::new(|(x, y)| (-x, y))),
            Turn::FlipV => (Box::new(move |(x, y)| (x, h - y)), Box::new(|(x, y)| (x, -y))),
            Turn::Right => (Box::new(move |(x, y)| (h - y, x)), Box::new(|(x, y)| (-y, x))),
            Turn::Left => (Box::new(move |(x, y)| (y, w - x)), Box::new(|(x, y)| (y, -x))),
        };
        for s in &mut self.shapes {
            s.geom.map(&*pt, &*vec);
        }
        if matches!(t, Turn::Right | Turn::Left) {
            std::mem::swap(&mut self.width, &mut self.height);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    Right,
    Left,
    FlipH,
    FlipV,
}

impl Drawing {
    pub fn fit_to_shapes(&mut self) -> (f32, f32) {
        let Some((x0, y0, x1, y1)) = self.shapes.iter().map(|s| s.geom.bounds()).fold(None, |acc: Option<(f32, f32, f32, f32)>, (x, y, w, h)| {
            Some(match acc {
                None => (x, y, x + w, y + h),
                Some((a, b, c, d)) => (a.min(x), b.min(y), c.max(x + w), d.max(y + h)),
            })
        }) else {
            return (0.0, 0.0);
        };
        let m = Affine { e: -x0, f: -y0, ..Affine::IDENTITY };
        for s in &mut self.shapes {
            s.geom = s.geom.transformed(&m);
        }
        self.width = ((x1 - x0).round() as HwpUnit).max(1);
        self.height = ((y1 - y0).round() as HwpUnit).max(1);
        (x0, y0)
    }

    pub fn group(parts: &[(Drawing, (f32, f32))]) -> Option<(Drawing, (f32, f32))> {
        let (first, _) = parts.first()?;
        let ox = parts.iter().map(|(_, p)| p.0).fold(f32::INFINITY, f32::min);
        let oy = parts.iter().map(|(_, p)| p.1).fold(f32::INFINITY, f32::min);
        let mut shapes = Vec::new();
        for (d, (x, y)) in parts {
            let m = Affine { e: x - ox, f: y - oy, ..Affine::IDENTITY };
            shapes.extend(d.shapes.iter().map(|s| Shape { geom: s.geom.transformed(&m), ..s.clone() }));
        }
        let mut g = Drawing {
            place: Placement { z_order: parts.iter().map(|(d, _)| d.place.z_order).max().unwrap_or(0), ..first.place },
            width: 1,
            height: 1,
            out_margin: first.out_margin,
            shapes,
            shadow: first.shadow,
        };
        let (dx, dy) = g.fit_to_shapes();
        g.place.inline = false;
        (g.place.horz_rel, g.place.vert_rel) = (crate::RelTo::Paper, crate::RelTo::Paper);
        (g.place.horz_align, g.place.vert_align) = (crate::Side::Start, crate::Side::Start);
        let at = (ox + dx, oy + dy);
        (g.place.horz_offset, g.place.vert_offset) = (at.0.round() as i32, at.1.round() as i32);
        Some((g, at))
    }

    pub fn ungroup(&self) -> Vec<(Drawing, (f32, f32))> {
        self.shapes
            .iter()
            .map(|s| {
                let mut d = Drawing { shapes: vec![s.clone()], ..self.clone() };
                let off = d.fit_to_shapes();
                (d, off)
            })
            .collect()
    }
}

impl Geom {
    pub fn vertices(&self) -> &[(f32, f32)] {
        match self {
            Geom::Polygon(v) | Geom::Line(v) => v,
            Geom::Curve { pts, .. } => pts,
            _ => &[],
        }
    }

    pub fn set_vertex(&mut self, i: usize, p: (f32, f32)) {
        match self {
            Geom::Polygon(v) | Geom::Line(v) | Geom::Curve { pts: v, .. } => {
                if let Some(q) = v.get_mut(i) {
                    *q = p;
                }
            }
            _ => {}
        }
    }

    pub fn map(&mut self, pt: &dyn Fn((f32, f32)) -> (f32, f32), vec: &dyn Fn((f32, f32)) -> (f32, f32)) {
        match self {
            Geom::Rect { pts, .. } => pts.iter_mut().for_each(|p| *p = pt(*p)),
            Geom::Polygon(v) | Geom::Line(v) => v.iter_mut().for_each(|p| *p = pt(*p)),
            Geom::Curve { pts, .. } => pts.iter_mut().for_each(|p| *p = pt(*p)),
            Geom::Ellipse { center, ax1, ax2 } | Geom::Arc { center, ax1, ax2, .. } => {
                *center = pt(*center);
                *ax1 = vec(*ax1);
                *ax2 = vec(*ax2);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub e: f32,
    pub f: f32,
}

impl Affine {
    pub const IDENTITY: Affine = Affine { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };

    pub fn from_hwpx(e: [f32; 6]) -> Affine {
        Affine { a: e[0], c: e[1], e: e[2], b: e[3], d: e[4], f: e[5] }
    }

    pub fn translate(x: f32, y: f32) -> Affine {
        Affine { e: x, f: y, ..Affine::IDENTITY }
    }

    pub fn mul(self, rhs: Affine) -> Affine {
        Affine {
            a: self.a * rhs.a + self.c * rhs.b,
            b: self.b * rhs.a + self.d * rhs.b,
            c: self.a * rhs.c + self.c * rhs.d,
            d: self.b * rhs.c + self.d * rhs.d,
            e: self.a * rhs.e + self.c * rhs.f + self.e,
            f: self.b * rhs.e + self.d * rhs.f + self.f,
        }
    }

    pub fn apply(&self, (x, y): (f32, f32)) -> (f32, f32) {
        (self.a * x + self.c * y + self.e, self.b * x + self.d * y + self.f)
    }

    pub fn apply_vec(&self, (x, y): (f32, f32)) -> (f32, f32) {
        (self.a * x + self.c * y, self.b * x + self.d * y)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn grouping_and_ungrouping_keeps_shapes_where_they_were() {
        let a = Drawing::new_shape(ShapeKind::Rect, 1000, 500, false, None);
        let mut b = Drawing::new_shape(ShapeKind::Line, 2000, 1000, false, None);
        b.place.z_order = 3;
        let (g, at) = Drawing::group(&[(a.clone(), (5000.0, 3000.0)), (b.clone(), (6000.0, 2000.0))]).unwrap();
        assert_eq!(at, (5000.0, 2000.0));
        assert_eq!((g.width, g.height), (3000, 1500));
        assert_eq!(g.place.z_order, 3);
        assert_eq!(g.shapes.len(), 2);
        assert_eq!((g.place.horz_offset, g.place.vert_offset), (5000, 2000));
        assert_eq!(g.shapes[0].geom.bounds(), (0.0, 1000.0, 1000.0, 500.0));
        let parts = g.ungroup();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].1, (0.0, 1000.0));
        assert_eq!(parts[1].1, (1000.0, 0.0));
        assert_eq!(parts[0].0.shapes, a.shapes);
        assert_eq!(parts[1].0.shapes, b.shapes);
        assert_eq!((parts[1].0.width, parts[1].0.height), (2000, 1000));
    }

    #[test]
    fn moving_a_vertex_outside_refits_the_frame() {
        let mut d = Drawing::new_shape(ShapeKind::Line, 1000, 1000, false, None);
        assert_eq!(d.shapes[0].geom.vertices(), &[(0.0, 0.0), (1000.0, 1000.0)]);
        d.shapes[0].geom.set_vertex(0, (-500.0, 200.0));
        let shift = d.fit_to_shapes();
        assert_eq!(shift, (-500.0, 200.0));
        assert_eq!((d.width, d.height), (1500, 800));
        assert_eq!(d.shapes[0].geom.vertices(), &[(0.0, 0.0), (1500.0, 800.0)]);
    }
    #[test]
    fn turning_a_drawing_maps_points_and_swaps_the_frame() {
        let line = Shape { geom: Geom::Line(vec![(0.0, 0.0), (100.0, 0.0)]), fill: Fill::None, stroke: None, text: None };
        let ell = Shape {
            geom: Geom::Ellipse { center: (50.0, 20.0), ax1: (50.0, 0.0), ax2: (0.0, 20.0) },
            fill: Fill::None,
            stroke: None,
            text: None,
        };
        let mut d = Drawing {
            place: Placement::default(),
            width: 100,
            height: 40,
            out_margin: Margins::default(),
            shapes: vec![line, ell],
            shadow: None,
        };
        d.turn(Turn::Right);
        assert_eq!((d.width, d.height), (40, 100));
        assert_eq!(d.shapes[0].geom, Geom::Line(vec![(40.0, 0.0), (40.0, 100.0)]));
        assert_eq!(d.shapes[1].geom, Geom::Ellipse { center: (20.0, 50.0), ax1: (0.0, 50.0), ax2: (-20.0, 0.0) });
        d.turn(Turn::Left);
        assert_eq!((d.width, d.height), (100, 40));
        assert_eq!(d.shapes[0].geom, Geom::Line(vec![(0.0, 0.0), (100.0, 0.0)]));
        d.turn(Turn::FlipH);
        assert_eq!(d.shapes[0].geom, Geom::Line(vec![(100.0, 0.0), (0.0, 0.0)]));
        d.turn(Turn::FlipV);
        assert_eq!(d.shapes[0].geom, Geom::Line(vec![(100.0, 40.0), (0.0, 40.0)]));
    }
    use super::*;

    #[test]
    fn matrix_product_applies_the_right_factor_first() {
        let t = Affine::from_hwpx([1.0, 0.0, 18.0, 0.0, 1.0, -648.0]);
        let s1 = Affine::from_hwpx([0.787535, 0.0, 199.359772, 0.0, 0.772447, 851.153442]);
        let s2 = Affine::from_hwpx([1.314775, 0.0, 0.0, 0.0, 1.361419, 0.0]);
        let m = t.mul(s1).mul(s2);
        let (x, y) = m.apply((0.0, 0.0));
        assert!((x - 217.36).abs() < 0.1 && (y - 203.15).abs() < 0.1, "{x} {y}");
        let (x1, y1) = m.apply((1401.0, 1353.0));
        assert!((x1 - 1668.0).abs() < 1.5 && (y1 - 1626.0).abs() < 1.5, "{x1} {y1}");
    }

    #[test]
    fn bounds_of_shapes() {
        let g = Geom::Polygon(vec![(10.0, 20.0), (110.0, 20.0), (110.0, 70.0), (10.0, 70.0)]);
        assert_eq!(g.bounds(), (10.0, 20.0, 100.0, 50.0));
        assert_eq!(Geom::rect(10.0, 20.0, 100.0, 50.0, 30).bounds(), (10.0, 20.0, 100.0, 50.0));
        let e = Geom::Ellipse { center: (50.0, 40.0), ax1: (30.0, 0.0), ax2: (0.0, 20.0) };
        assert_eq!(e.bounds(), (20.0, 20.0, 60.0, 40.0));
    }

    #[test]
    fn arcs_run_a_quarter_from_the_first_axis_to_the_second() {
        let arc = Geom::Arc { center: (0.0, 100.0), ax1: (100.0, 0.0), ax2: (0.0, -100.0), close: 0 };
        let p = arc.points();
        assert_eq!(p.first(), Some(&(100.0, 100.0)));
        let last = *p.last().unwrap();
        assert!(last.0.abs() < 0.01 && last.1.abs() < 0.01, "{last:?}");
        let (x, y, w, h) = arc.bounds();
        assert!(x.abs() < 0.01 && y.abs() < 0.01 && (w - 100.0).abs() < 0.01 && (h - 100.0).abs() < 0.01);
        assert!(!arc.is_closed());
        let pie = Geom::Arc { center: (0.0, 100.0), ax1: (100.0, 0.0), ax2: (0.0, -100.0), close: 1 };
        assert_eq!(pie.points().last(), Some(&(0.0, 100.0)));
        assert!(pie.is_closed());
        let ((h0, hd), (t0, _)) = arc.ends().unwrap();
        assert_eq!(h0, (100.0, 100.0));
        assert!(hd.1 > 0.0, "{hd:?}");
        assert!(t0.0.abs() < 0.01);
        assert!(pie.ends().is_none());
    }

    #[test]
    fn resizing_scales_every_shape_from_the_top_left() {
        let mut d = Drawing::new_shape(ShapeKind::Ellipse, 1000, 500, false, None);
        d.shapes.push(Shape { geom: Geom::Line(vec![(0.0, 500.0), (1000.0, 0.0)]), fill: Fill::None, stroke: None, text: None });
        let r = d.resized(2000, 250);
        assert_eq!((r.width, r.height), (2000, 250));
        assert_eq!(r.shapes[0].geom.bounds(), (0.0, 0.0, 2000.0, 250.0));
        assert_eq!(r.shapes[1].geom, Geom::Line(vec![(0.0, 250.0), (2000.0, 0.0)]));
        assert_eq!(r.shapes[0].stroke, d.shapes[0].stroke);
    }

    #[test]
    fn hits_follow_the_outline_and_the_filled_inside() {
        let line = Shape { geom: Geom::Line(vec![(0.0, 0.0), (1000.0, 1000.0)]), fill: Fill::None, stroke: None, text: None };
        assert!(line.hit((500.0, 520.0), 30.0, true));
        assert!(!line.hit((900.0, 100.0), 30.0, true), "선의 바깥 사각형 안이라도 선에서 멀면 아니다");
        let mut rect = Shape { geom: Geom::rect(0.0, 0.0, 1000.0, 500.0, 0), fill: Fill::None, stroke: None, text: None };
        assert!(!rect.hit((500.0, 250.0), 30.0, true), "채우지 않은 사각형 안쪽");
        assert!(rect.hit((990.0, 250.0), 30.0, true));
        rect.fill = Fill::Solid(Color::WHITE);
        assert!(rect.hit((500.0, 250.0), 30.0, true));
        assert!(!rect.hit((500.0, 250.0), 30.0, false), "글 뒤 도형은 테두리만");
        let ell = Shape { geom: Geom::ellipse_in(0.0, 0.0, 1000.0, 500.0), fill: Fill::Solid(Color::WHITE), stroke: None, text: None };
        assert!(ell.hit((500.0, 250.0), 30.0, true));
        assert!(!ell.hit((20.0, 20.0), 30.0, true), "타원 바깥 모서리");
        assert!(ell.hit((1000.0, 250.0), 30.0, false));
    }

    #[test]
    fn new_shapes_fill_their_box_and_float_in_front_of_text() {
        let t = Drawing::new_shape(ShapeKind::TextBox, 3000, 1000, false, Some(StoryId(7)));
        assert_eq!(t.shapes[0].text.map(|x| x.story), Some(StoryId(7)));
        assert_eq!(t.stories().collect::<Vec<_>>(), vec![StoryId(7)]);
        assert!(!t.place.inline && t.place.wrap == Wrap::InFront);
        let a = Drawing::new_shape(ShapeKind::Arrow, 3000, 1000, true, None);
        assert_eq!(a.shapes[0].geom, Geom::Line(vec![(0.0, 1000.0), (3000.0, 0.0)]));
        assert_eq!(a.shapes[0].stroke.unwrap().tail, Arrow::ARROW);
        assert_eq!(a.shapes[0].fill, Fill::None);
        assert!(Drawing::new_shape(ShapeKind::Rect, 10, 10, false, Some(StoryId(1))).shapes[0].text.is_none());
    }
}
