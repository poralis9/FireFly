use firefly_model::{
    Align, Arrow, ArrowKind, CellAlign, Color, HeadingKind, LatinBreak, LineShape, LineSpacing, NonLatinBreak, NumFormat,
    NumKind, PageNumPos, PageSide, RelTo, ShadowKind, Side, TableSplit, UnderlinePos, VAlign, Wrap,
};

const NUM_FORMATS: [(&str, NumFormat); 19] = [
    ("DIGIT", NumFormat::Digit),
    ("CIRCLED_DIGIT", NumFormat::CircledDigit),
    ("ROMAN_CAPITAL", NumFormat::RomanUpper),
    ("ROMAN_SMALL", NumFormat::RomanLower),
    ("LATIN_CAPITAL", NumFormat::LatinUpper),
    ("LATIN_SMALL", NumFormat::LatinLower),
    ("CIRCLED_LATIN_CAPITAL", NumFormat::CircledLatinUpper),
    ("CIRCLED_LATIN_SMALL", NumFormat::CircledLatinLower),
    ("HANGUL_SYLLABLE", NumFormat::HangulSyllable),
    ("CIRCLED_HANGUL_SYLLABLE", NumFormat::CircledHangulSyllable),
    ("HANGUL_JAMO", NumFormat::HangulJamo),
    ("CIRCLED_HANGUL_JAMO", NumFormat::CircledHangulJamo),
    ("HANGUL_PHONETIC", NumFormat::HangulPhonetic),
    ("IDEOGRAPH", NumFormat::Ideograph),
    ("CIRCLED_IDEOGRAPH", NumFormat::CircledIdeograph),
    ("DECAGON_CIRCLE", NumFormat::DecagonCircle),
    ("DECAGON_CIRCLE_HANJA", NumFormat::DecagonCircleHanja),
    ("SYMBOL", NumFormat::Symbol),
    ("USER_CHAR", NumFormat::UserChar),
];

pub fn num_format(s: &str) -> NumFormat {
    NUM_FORMATS.iter().find(|(n, _)| *n == s).map_or(NumFormat::Digit, |&(_, v)| v)
}

pub fn num_format_name(v: NumFormat) -> &'static str {
    NUM_FORMATS.iter().find(|(_, x)| *x == v).map_or("DIGIT", |&(n, _)| n)
}

const PAGE_NUM_POS: [(&str, PageNumPos); 11] = [
    ("NONE", PageNumPos::None),
    ("TOP_LEFT", PageNumPos::TopLeft),
    ("TOP_CENTER", PageNumPos::TopCenter),
    ("TOP_RIGHT", PageNumPos::TopRight),
    ("BOTTOM_LEFT", PageNumPos::BottomLeft),
    ("BOTTOM_CENTER", PageNumPos::BottomCenter),
    ("BOTTOM_RIGHT", PageNumPos::BottomRight),
    ("OUTSIDE_TOP", PageNumPos::OutsideTop),
    ("OUTSIDE_BOTTOM", PageNumPos::OutsideBottom),
    ("INSIDE_TOP", PageNumPos::InsideTop),
    ("INSIDE_BOTTOM", PageNumPos::InsideBottom),
];

pub fn page_num_pos(s: &str) -> PageNumPos {
    PAGE_NUM_POS.iter().find(|(n, _)| *n == s).map_or(PageNumPos::BottomCenter, |&(_, v)| v)
}

pub fn page_num_pos_name(v: PageNumPos) -> &'static str {
    PAGE_NUM_POS.iter().find(|(_, x)| *x == v).map_or("BOTTOM_CENTER", |&(n, _)| n)
}

pub fn page_side(s: &str) -> PageSide {
    match s {
        "EVEN" => PageSide::Even,
        "ODD" => PageSide::Odd,
        _ => PageSide::Both,
    }
}

pub fn page_side_name(v: PageSide) -> &'static str {
    match v {
        PageSide::Both => "BOTH",
        PageSide::Even => "EVEN",
        PageSide::Odd => "ODD",
    }
}

pub fn num_kind(s: &str) -> NumKind {
    match s {
        "PAGE" => NumKind::Page,
        "TOTAL_PAGE" => NumKind::TotalPages,
        "FOOTNOTE" => NumKind::Footnote,
        "ENDNOTE" => NumKind::Endnote,
        _ => NumKind::Other,
    }
}

pub fn num_kind_name(v: NumKind) -> &'static str {
    match v {
        NumKind::Page => "PAGE",
        NumKind::TotalPages => "TOTAL_PAGE",
        NumKind::Footnote => "FOOTNOTE",
        NumKind::Endnote => "ENDNOTE",
        NumKind::Other => "PICTURE",
    }
}

pub fn line_width(s: &str) -> Option<i32> {
    let v: f32 = s.trim().trim_end_matches("mm").trim().parse().ok()?;
    Some(firefly_model::mm(v))
}

pub const LANGS: [&str; 7] = ["HANGUL", "LATIN", "HANJA", "JAPANESE", "OTHER", "SYMBOL", "USER"];
pub const LANG_ATTRS: [&str; 7] = ["hangul", "latin", "hanja", "japanese", "other", "symbol", "user"];

const LINE_SHAPES: [(&str, LineShape); 13] = [
    ("SOLID", LineShape::Solid),
    ("DOT", LineShape::Dash),
    ("DASH", LineShape::Dot),
    ("DASH_DOT", LineShape::DashDot),
    ("DASH_DOT_DOT", LineShape::DashDotDot),
    ("LONG_DASH", LineShape::LongDash),
    ("CIRCLE", LineShape::Circle),
    ("DOUBLE_SLIM", LineShape::DoubleSlim),
    ("SLIM_THICK", LineShape::SlimThick),
    ("THICK_SLIM", LineShape::ThickSlim),
    ("SLIM_THICK_SLIM", LineShape::SlimThickSlim),
    ("WAVE", LineShape::Wave),
    ("DOUBLEWAVE", LineShape::DoubleWave),
];

pub fn line_shape(s: &str) -> LineShape {
    let s = if s == "DOUBLE_WAVE" { "DOUBLEWAVE" } else { s };
    LINE_SHAPES.iter().find(|(n, _)| *n == s).map_or(LineShape::Solid, |&(_, v)| v)
}

pub fn line_shape_name(v: LineShape) -> &'static str {
    LINE_SHAPES.iter().find(|(_, x)| *x == v).map_or("SOLID", |&(n, _)| n)
}

const ARROW_SIZES: [&str; 9] = [
    "SMALL_SMALL",
    "SMALL_MEDIUM",
    "SMALL_LARGE",
    "MEDIUM_SMALL",
    "MEDIUM_MEDIUM",
    "MEDIUM_LARGE",
    "LARGE_SMALL",
    "LARGE_MEDIUM",
    "LARGE_LARGE",
];

pub fn arrow(style: &str, size: &str, fill: bool) -> Arrow {
    let (kind, fill) = match style {
        "ARROW" => (ArrowKind::Arrow, fill),
        "SPEAR" => (ArrowKind::Spear, fill),
        "CONCAVE_ARROW" => (ArrowKind::Concave, fill),
        "EMPTY_DIAMOND" => (ArrowKind::Diamond, false),
        "EMPTY_CIRCLE" => (ArrowKind::Circle, false),
        "EMPTY_BOX" => (ArrowKind::Square, false),
        "FILLED_DIAMOND" => (ArrowKind::Diamond, true),
        "FILLED_CIRCLE" => (ArrowKind::Circle, true),
        "FILLED_BOX" => (ArrowKind::Square, true),
        _ => (ArrowKind::None, fill),
    };
    let size = ARROW_SIZES.iter().position(|n| *n == size).unwrap_or(0) as u8;
    Arrow { kind, size, fill }
}

pub fn arrow_names(a: Arrow) -> (&'static str, &'static str) {
    let style = match (a.kind, a.fill) {
        (ArrowKind::None, _) => "NORMAL",
        (ArrowKind::Arrow, _) => "ARROW",
        (ArrowKind::Spear, _) => "SPEAR",
        (ArrowKind::Concave, _) => "CONCAVE_ARROW",
        (ArrowKind::Diamond, false) => "EMPTY_DIAMOND",
        (ArrowKind::Circle, false) => "EMPTY_CIRCLE",
        (ArrowKind::Square, false) => "EMPTY_BOX",
        (ArrowKind::Diamond, true) => "FILLED_DIAMOND",
        (ArrowKind::Circle, true) => "FILLED_CIRCLE",
        (ArrowKind::Square, true) => "FILLED_BOX",
    };
    (style, ARROW_SIZES[(a.size as usize).min(8)])
}

pub const OUTLINES: [&str; 7] = ["NONE", "SOLID", "DOT", "THICK", "DASH", "DASH_DOT", "DASH_DOT_DOT"];

pub const EMPHASIS: [&str; 13] = [
    "NONE",
    "DOT_ABOVE",
    "RING_ABOVE",
    "TILDE",
    "CARON",
    "SIDE",
    "COLON",
    "GRAVE_ACCENT",
    "ACUTE_ACCENT",
    "CIRCUMFLEX",
    "MACRON",
    "HOOK_ABOVE",
    "DOT_BELOW",
];

pub const LINE_WRAPS: [&str; 3] = ["BREAK", "SQUEEZE", "KEEP"];

pub fn index_of(table: &[&str], s: &str) -> u8 {
    table.iter().position(|n| *n == s).unwrap_or(0) as u8
}

pub fn name_at(table: &[&'static str], i: u8) -> &'static str {
    table.get(i as usize).copied().unwrap_or(table[0])
}

pub fn underline_pos(s: &str) -> Option<UnderlinePos> {
    match s {
        "BOTTOM" => Some(UnderlinePos::Bottom),
        "CENTER" => Some(UnderlinePos::Center),
        "TOP" => Some(UnderlinePos::Top),
        _ => None,
    }
}

pub fn underline_pos_name(v: Option<UnderlinePos>) -> &'static str {
    match v {
        None => "NONE",
        Some(UnderlinePos::Bottom) => "BOTTOM",
        Some(UnderlinePos::Center) => "CENTER",
        Some(UnderlinePos::Top) => "TOP",
    }
}

pub fn shadow_kind(s: &str) -> ShadowKind {
    match s {
        "DROP" => ShadowKind::Drop,
        "CONTINUOUS" => ShadowKind::Continuous,
        _ => ShadowKind::None,
    }
}

pub fn shadow_kind_name(v: ShadowKind) -> &'static str {
    match v {
        ShadowKind::None => "NONE",
        ShadowKind::Drop => "DROP",
        ShadowKind::Continuous => "CONTINUOUS",
    }
}

pub fn align(s: &str) -> Align {
    match s {
        "LEFT" => Align::Left,
        "RIGHT" => Align::Right,
        "CENTER" => Align::Center,
        "DISTRIBUTE" => Align::Distribute,
        "DISTRIBUTE_SPACE" => Align::DistributeSpace,
        _ => Align::Justify,
    }
}

pub fn align_name(v: Align) -> &'static str {
    match v {
        Align::Justify => "JUSTIFY",
        Align::Left => "LEFT",
        Align::Right => "RIGHT",
        Align::Center => "CENTER",
        Align::Distribute => "DISTRIBUTE",
        Align::DistributeSpace => "DISTRIBUTE_SPACE",
    }
}

pub fn valign(s: &str) -> VAlign {
    match s {
        "TOP" => VAlign::Top,
        "CENTER" => VAlign::Center,
        "BOTTOM" => VAlign::Bottom,
        _ => VAlign::Baseline,
    }
}

pub fn valign_name(v: VAlign) -> &'static str {
    match v {
        VAlign::Baseline => "BASELINE",
        VAlign::Top => "TOP",
        VAlign::Center => "CENTER",
        VAlign::Bottom => "BOTTOM",
    }
}

pub fn heading_kind(s: &str) -> HeadingKind {
    match s {
        "OUTLINE" => HeadingKind::Outline,
        "NUMBER" => HeadingKind::Number,
        "BULLET" => HeadingKind::Bullet,
        _ => HeadingKind::None,
    }
}

pub fn heading_kind_name(v: HeadingKind) -> &'static str {
    match v {
        HeadingKind::None => "NONE",
        HeadingKind::Outline => "OUTLINE",
        HeadingKind::Number => "NUMBER",
        HeadingKind::Bullet => "BULLET",
    }
}

pub fn latin_break(s: &str) -> LatinBreak {
    match s {
        "HYPHENATION" => LatinBreak::Hyphenation,
        "BREAK_WORD" => LatinBreak::BreakWord,
        _ => LatinBreak::KeepWord,
    }
}

pub fn latin_break_name(v: LatinBreak) -> &'static str {
    match v {
        LatinBreak::KeepWord => "KEEP_WORD",
        LatinBreak::Hyphenation => "HYPHENATION",
        LatinBreak::BreakWord => "BREAK_WORD",
    }
}

pub fn non_latin_break(s: &str) -> NonLatinBreak {
    if s == "BREAK_WORD" { NonLatinBreak::Word } else { NonLatinBreak::Char }
}

pub fn non_latin_break_name(v: NonLatinBreak) -> &'static str {
    match v {
        NonLatinBreak::Char => "KEEP_WORD",
        NonLatinBreak::Word => "BREAK_WORD",
    }
}

pub fn line_spacing(kind: &str, value: i32) -> LineSpacing {
    match kind {
        "FIXED" => LineSpacing::Fixed(value),
        "BETWEEN_LINES" => LineSpacing::BetweenLines(value),
        "AT_LEAST" => LineSpacing::AtLeast(value),
        _ => LineSpacing::Percent(value),
    }
}

pub fn line_spacing_parts(v: LineSpacing) -> (&'static str, i32) {
    match v {
        LineSpacing::Percent(p) => ("PERCENT", p),
        LineSpacing::Fixed(x) => ("FIXED", x),
        LineSpacing::BetweenLines(x) => ("BETWEEN_LINES", x),
        LineSpacing::AtLeast(x) => ("AT_LEAST", x),
    }
}

pub fn table_split(s: &str) -> TableSplit {
    match s {
        "NONE" => TableSplit::None,
        "TABLE" => TableSplit::Rows,
        _ => TableSplit::Cell,
    }
}

pub fn table_split_name(v: TableSplit) -> &'static str {
    match v {
        TableSplit::None => "NONE",
        TableSplit::Cell => "CELL",
        TableSplit::Rows => "TABLE",
    }
}

pub fn rel_to(s: &str) -> RelTo {
    match s {
        "PAPER" => RelTo::Paper,
        "PAGE" => RelTo::Page,
        "COLUMN" => RelTo::Column,
        _ => RelTo::Para,
    }
}

pub fn rel_to_name(v: RelTo) -> &'static str {
    match v {
        RelTo::Paper => "PAPER",
        RelTo::Page => "PAGE",
        RelTo::Column => "COLUMN",
        RelTo::Para => "PARA",
    }
}

pub fn wrap(s: &str) -> Wrap {
    match s {
        "SQUARE" | "TIGHT" | "THROUGH" => Wrap::Square,
        "BEHIND_TEXT" => Wrap::Behind,
        "IN_FRONT_OF_TEXT" => Wrap::InFront,
        _ => Wrap::TopAndBottom,
    }
}

pub fn flow(s: &str) -> firefly_model::TextFlow {
    use firefly_model::TextFlow;
    match s {
        "LEFT_ONLY" => TextFlow::LeftOnly,
        "RIGHT_ONLY" => TextFlow::RightOnly,
        "LARGEST_ONLY" => TextFlow::Largest,
        _ => TextFlow::BothSides,
    }
}

pub fn flow_name(f: firefly_model::TextFlow) -> &'static str {
    use firefly_model::TextFlow;
    match f {
        TextFlow::BothSides => "BOTH_SIDES",
        TextFlow::LeftOnly => "LEFT_ONLY",
        TextFlow::RightOnly => "RIGHT_ONLY",
        TextFlow::Largest => "LARGEST_ONLY",
    }
}

pub fn wrap_name(v: Wrap) -> &'static str {
    match v {
        Wrap::TopAndBottom => "TOP_AND_BOTTOM",
        Wrap::Square => "SQUARE",
        Wrap::Behind => "BEHIND_TEXT",
        Wrap::InFront => "IN_FRONT_OF_TEXT",
    }
}

pub fn side(s: &str) -> Side {
    match s {
        "CENTER" => Side::Center,
        "BOTTOM" | "RIGHT" | "OUTSIDE" => Side::End,
        _ => Side::Start,
    }
}

pub fn side_name(v: Side, vertical: bool) -> &'static str {
    match (v, vertical) {
        (Side::Start, true) => "TOP",
        (Side::Start, false) => "LEFT",
        (Side::Center, _) => "CENTER",
        (Side::End, true) => "BOTTOM",
        (Side::End, false) => "RIGHT",
    }
}

pub fn cell_align(s: &str) -> CellAlign {
    match s {
        "TOP" => CellAlign::Top,
        "BOTTOM" => CellAlign::Bottom,
        _ => CellAlign::Center,
    }
}

pub fn cell_align_name(v: CellAlign) -> &'static str {
    match v {
        CellAlign::Top => "TOP",
        CellAlign::Center => "CENTER",
        CellAlign::Bottom => "BOTTOM",
    }
}

pub fn border_shape(s: &str) -> Option<LineShape> {
    (s != "NONE" && !s.is_empty()).then(|| line_shape(s))
}

pub fn color(s: &str) -> Option<Color> {
    let hex = s.strip_prefix('#')?;
    let v = u32::from_str_radix(hex, 16).ok()?;
    Some(Color(v & 0xFF_FFFF))
}

pub fn color_name(c: Color) -> String {
    format!("#{:06X}", c.0 & 0xFF_FFFF)
}
