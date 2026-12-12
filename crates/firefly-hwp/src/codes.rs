use firefly_model::{
    Align, Arrow, ArrowKind, CellAlign, Color, LineShape, LineSpacing, NumFormat, NumKind, PageNumPos, RelTo, Side, TableSplit,
    Wrap, mm,
};

pub fn color(v: u32) -> Option<Color> {
    (v >> 24 == 0).then(|| Color(((v & 0xFF) << 16) | (v & 0xFF00) | ((v >> 16) & 0xFF)))
}

pub fn colorref(c: Color) -> u32 {
    ((c.0 & 0xFF) << 16) | (c.0 & 0xFF00) | ((c.0 >> 16) & 0xFF)
}

pub fn colorref_opt(c: Option<Color>) -> u32 {
    c.map_or(0xFFFF_FFFF, colorref)
}

const LINE_SHAPES: [LineShape; 13] = [
    LineShape::Solid,
    LineShape::Dash,
    LineShape::Dot,
    LineShape::DashDot,
    LineShape::DashDotDot,
    LineShape::LongDash,
    LineShape::Circle,
    LineShape::DoubleSlim,
    LineShape::SlimThick,
    LineShape::ThickSlim,
    LineShape::SlimThickSlim,
    LineShape::Wave,
    LineShape::DoubleWave,
];

pub fn line_shape(v: u32) -> LineShape {
    LINE_SHAPES.get(v as usize).copied().unwrap_or(LineShape::Solid)
}

pub fn line_shape_code(s: LineShape) -> u32 {
    LINE_SHAPES.iter().position(|&x| x == s).unwrap_or(0) as u32
}

pub fn border_shape(v: u8) -> Option<LineShape> {
    (v != 0).then(|| line_shape(v as u32 - 1))
}

pub fn border_shape_code(s: Option<LineShape>) -> u8 {
    s.map_or(0, |s| line_shape_code(s) as u8 + 1)
}

pub fn arrows(props: u32) -> (Arrow, Arrow) {
    let one = |kind: u32, size: u32, fill: bool| {
        let (kind, fill) = match kind {
            1 => (ArrowKind::Arrow, fill),
            2 => (ArrowKind::Spear, fill),
            3 => (ArrowKind::Concave, fill),
            4 => (ArrowKind::Diamond, false),
            5 => (ArrowKind::Circle, false),
            6 => (ArrowKind::Square, false),
            7 => (ArrowKind::Diamond, true),
            8 => (ArrowKind::Circle, true),
            9 => (ArrowKind::Square, true),
            _ => (ArrowKind::None, fill),
        };
        Arrow { kind, size: size.min(8) as u8, fill }
    };
    (
        one((props >> 10) & 0x3F, (props >> 22) & 0xF, props & (1 << 30) != 0),
        one((props >> 16) & 0x3F, (props >> 26) & 0xF, props & (1 << 31) != 0),
    )
}

pub fn arrow_bits(head: Arrow, tail: Arrow) -> u32 {
    let code = |a: Arrow| match a.kind {
        ArrowKind::None => 0,
        ArrowKind::Arrow => 1,
        ArrowKind::Spear => 2,
        ArrowKind::Concave => 3,
        ArrowKind::Diamond => 4 + 3 * u32::from(a.fill),
        ArrowKind::Circle => 5 + 3 * u32::from(a.fill),
        ArrowKind::Square => 6 + 3 * u32::from(a.fill),
    };
    code(head) << 10
        | code(tail) << 16
        | (head.size.min(8) as u32) << 22
        | (tail.size.min(8) as u32) << 26
        | u32::from(head.fill) << 30
        | u32::from(tail.fill) << 31
}

const WIDTHS_MM: [f32; 16] = [0.1, 0.12, 0.15, 0.2, 0.25, 0.3, 0.4, 0.5, 0.6, 0.7, 1.0, 1.5, 2.0, 3.0, 4.0, 5.0];

pub fn line_width(v: u8) -> i32 {
    mm(WIDTHS_MM[(v as usize).min(15)])
}

pub fn line_width_code(w: i32) -> u8 {
    let mut best = 0;
    for (i, &m) in WIDTHS_MM.iter().enumerate() {
        if (mm(m) - w).abs() < (mm(WIDTHS_MM[best]) - w).abs() {
            best = i;
        }
    }
    best as u8
}

pub fn align(v: u32) -> Align {
    match v {
        1 => Align::Left,
        2 => Align::Right,
        3 => Align::Center,
        4 => Align::Distribute,
        5 => Align::DistributeSpace,
        _ => Align::Justify,
    }
}

pub fn align_code(a: Align) -> u32 {
    match a {
        Align::Justify => 0,
        Align::Left => 1,
        Align::Right => 2,
        Align::Center => 3,
        Align::Distribute => 4,
        Align::DistributeSpace => 5,
    }
}

pub fn line_spacing(kind: u32, v: i32) -> LineSpacing {
    match kind {
        1 => LineSpacing::Fixed(v),
        2 => LineSpacing::BetweenLines(v),
        3 => LineSpacing::AtLeast(v),
        _ => LineSpacing::Percent(v),
    }
}

pub fn line_spacing_code(s: LineSpacing) -> (u32, i32) {
    match s {
        LineSpacing::Percent(v) => (0, v),
        LineSpacing::Fixed(v) => (1, v),
        LineSpacing::BetweenLines(v) => (2, v),
        LineSpacing::AtLeast(v) => (3, v),
    }
}

const NUM_FORMATS: [NumFormat; 15] = [
    NumFormat::Digit,
    NumFormat::CircledDigit,
    NumFormat::RomanUpper,
    NumFormat::RomanLower,
    NumFormat::LatinUpper,
    NumFormat::LatinLower,
    NumFormat::CircledLatinUpper,
    NumFormat::CircledLatinLower,
    NumFormat::HangulSyllable,
    NumFormat::CircledHangulSyllable,
    NumFormat::HangulJamo,
    NumFormat::CircledHangulJamo,
    NumFormat::HangulPhonetic,
    NumFormat::Ideograph,
    NumFormat::CircledIdeograph,
];

pub fn num_format(v: u32) -> NumFormat {
    match v {
        0x80 => NumFormat::Symbol,
        0x81 => NumFormat::UserChar,
        _ => NUM_FORMATS.get(v as usize).copied().unwrap_or(NumFormat::Digit),
    }
}

pub fn num_format_code(f: NumFormat) -> u32 {
    match f {
        NumFormat::Symbol => 0x80,
        NumFormat::UserChar => 0x81,
        NumFormat::DecagonCircle => 1,
        NumFormat::DecagonCircleHanja => 14,
        _ => NUM_FORMATS.iter().position(|&x| x == f).unwrap_or(0) as u32,
    }
}

const PAGE_NUM_POS: [PageNumPos; 11] = [
    PageNumPos::None,
    PageNumPos::TopLeft,
    PageNumPos::TopCenter,
    PageNumPos::TopRight,
    PageNumPos::BottomLeft,
    PageNumPos::BottomCenter,
    PageNumPos::BottomRight,
    PageNumPos::OutsideTop,
    PageNumPos::OutsideBottom,
    PageNumPos::InsideTop,
    PageNumPos::InsideBottom,
];

pub fn page_num_pos(v: u32) -> PageNumPos {
    PAGE_NUM_POS.get(v as usize).copied().unwrap_or(PageNumPos::BottomCenter)
}

pub fn page_num_pos_code(p: PageNumPos) -> u32 {
    PAGE_NUM_POS.iter().position(|&x| x == p).unwrap_or(5) as u32
}

pub fn num_kind(v: u32) -> NumKind {
    match v {
        0 => NumKind::Page,
        1 => NumKind::Footnote,
        2 => NumKind::Endnote,
        6 => NumKind::TotalPages,
        _ => NumKind::Other,
    }
}

pub fn num_kind_code(k: NumKind) -> u32 {
    match k {
        NumKind::Page => 0,
        NumKind::Footnote => 1,
        NumKind::Endnote => 2,
        NumKind::TotalPages => 6,
        NumKind::Other => 3,
    }
}

pub fn cell_align(v: u32) -> CellAlign {
    match v {
        0 => CellAlign::Top,
        2 => CellAlign::Bottom,
        _ => CellAlign::Center,
    }
}

pub const CELL_HEADER_BIT: Option<u32> = Some(18);

pub fn cell_align_code(a: CellAlign) -> u32 {
    match a {
        CellAlign::Top => 0,
        CellAlign::Center => 1,
        CellAlign::Bottom => 2,
    }
}

pub fn table_split(v: u32) -> TableSplit {
    match v {
        0 => TableSplit::None,
        2 => TableSplit::Rows,
        _ => TableSplit::Cell,
    }
}

pub fn table_split_code(s: TableSplit) -> u32 {
    match s {
        TableSplit::None => 0,
        TableSplit::Cell => 1,
        TableSplit::Rows => 2,
    }
}

pub fn vert_rel(v: u32) -> RelTo {
    match v {
        0 => RelTo::Paper,
        1 => RelTo::Page,
        _ => RelTo::Para,
    }
}

pub fn vert_rel_code(r: RelTo) -> u32 {
    match r {
        RelTo::Paper => 0,
        RelTo::Page => 1,
        RelTo::Column | RelTo::Para => 2,
    }
}

pub fn horz_rel(v: u32) -> RelTo {
    match v {
        0 => RelTo::Paper,
        1 => RelTo::Page,
        2 => RelTo::Column,
        _ => RelTo::Para,
    }
}

pub fn horz_rel_code(r: RelTo) -> u32 {
    match r {
        RelTo::Paper => 0,
        RelTo::Page => 1,
        RelTo::Column => 2,
        RelTo::Para => 3,
    }
}

pub fn side(v: u32) -> Side {
    match v {
        1 => Side::Center,
        2 | 4 => Side::End,
        _ => Side::Start,
    }
}

pub fn side_code(s: Side) -> u32 {
    match s {
        Side::Start => 0,
        Side::Center => 1,
        Side::End => 2,
    }
}

pub fn wrap(v: u32) -> Wrap {
    match v {
        0 => Wrap::Square,
        2 => Wrap::Behind,
        3 => Wrap::InFront,
        _ => Wrap::TopAndBottom,
    }
}

pub fn flow(v: u32) -> firefly_model::TextFlow {
    use firefly_model::TextFlow;
    match v {
        1 => TextFlow::LeftOnly,
        2 => TextFlow::RightOnly,
        3 => TextFlow::Largest,
        _ => TextFlow::BothSides,
    }
}

pub fn flow_code(f: firefly_model::TextFlow) -> u32 {
    use firefly_model::TextFlow;
    match f {
        TextFlow::BothSides => 0,
        TextFlow::LeftOnly => 1,
        TextFlow::RightOnly => 2,
        TextFlow::Largest => 3,
    }
}

pub fn wrap_code(w: Wrap) -> u32 {
    match w {
        Wrap::Square => 0,
        Wrap::TopAndBottom => 1,
        Wrap::Behind => 2,
        Wrap::InFront => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colorref_round_trip() {
        assert_eq!(color(0x00332211), Some(Color(0x112233)));
        assert_eq!(color(0xFFFF_FFFF), None);
        assert_eq!(colorref(Color(0x112233)), 0x00332211);
        assert_eq!(line_width(1), mm(0.12));
        assert_eq!(line_width_code(mm(0.4)), 6);
        assert_eq!(border_shape(1), Some(LineShape::Solid));
        assert_eq!(border_shape_code(None), 0);
    }
}

pub fn section_view(attr: u32) -> firefly_model::SectionView {
    let bit = |n: u32| attr >> n & 1 != 0;
    firefly_model::SectionView {
        hide_first_header: bit(0),
        hide_first_footer: bit(1),
        hide_first_master: bit(2),
        hide_first_page_num: bit(5),
        hide_empty_line: bit(19),
    }
}

pub fn section_view_bits(v: &firefly_model::SectionView) -> u32 {
    u32::from(v.hide_first_header)
        | u32::from(v.hide_first_footer) << 1
        | u32::from(v.hide_first_master) << 2
        | u32::from(v.hide_first_page_num) << 5
        | u32::from(v.hide_empty_line) << 19
}
