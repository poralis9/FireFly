use crate::HwpUnit;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Color(pub u32);

impl Color {
    pub const BLACK: Color = Color(0x000000);
    pub const WHITE: Color = Color(0xFFFFFF);

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Color((r as u32) << 16 | (g as u32) << 8 | b as u32)
    }
    pub const fn r(self) -> u8 {
        (self.0 >> 16) as u8
    }
    pub const fn g(self) -> u8 {
        (self.0 >> 8) as u8
    }
    pub const fn b(self) -> u8 {
        self.0 as u8
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lang {
    Hangul = 0,
    Latin = 1,
    Hanja = 2,
    Japanese = 3,
    Other = 4,
    Symbol = 5,
    User = 6,
}

impl Lang {
    pub const COUNT: usize = 7;
    pub const ALL: [Lang; Lang::COUNT] = [
        Lang::Hangul,
        Lang::Latin,
        Lang::Hanja,
        Lang::Japanese,
        Lang::Other,
        Lang::Symbol,
        Lang::User,
    ];

    pub const fn idx(self) -> usize {
        self as usize
    }

    pub fn classify(c: char) -> Option<Lang> {
        match c as u32 {
            0x1100..=0x11FF | 0x3130..=0x318F | 0xA960..=0xA97F | 0xAC00..=0xD7FF => Some(Lang::Hangul),
            0x3000..=0x303F | 0xFF01..=0xFF60 | 0xFFE0..=0xFFE6 => Some(Lang::Hangul),
            0x2E80..=0x2FDF
            | 0x31C0..=0x31EF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0x20000..=0x3FFFF => Some(Lang::Hanja),
            0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF61..=0xFF9F => Some(Lang::Japanese),
            0x30..=0x39 | 0x41..=0x5A | 0x61..=0x7A => Some(Lang::Latin),
            0x00..=0x7F | 0xA0 | 0x2000..=0x206F => None,
            0x80..=0x24F | 0x370..=0x52F | 0x1E00..=0x1FFF | 0x2070..=0x209F => Some(Lang::Latin),
            0x20A0..=0x2BFF | 0x3200..=0x33FF | 0x1F000..=0x1FAFF => Some(Lang::Symbol),
            _ => Some(Lang::Other),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LineShape {
    #[default]
    Solid,
    Dash,
    Dot,
    DashDot,
    DashDotDot,
    LongDash,
    Circle,
    DoubleSlim,
    SlimThick,
    ThickSlim,
    SlimThickSlim,
    Wave,
    DoubleWave,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnderlinePos {
    Bottom,
    Center,
    Top,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Underline {
    pub pos: UnderlinePos,
    pub shape: LineShape,
    pub color: Color,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Strikeout {
    pub shape: LineShape,
    pub color: Color,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Script {
    #[default]
    Normal,
    Super,
    Sub,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ShadowKind {
    #[default]
    None,
    Drop,
    Continuous,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Shadow {
    pub kind: ShadowKind,
    pub color: Color,
    pub x: i8,
    pub y: i8,
}

impl Default for Shadow {
    fn default() -> Self {
        Shadow { kind: ShadowKind::None, color: Color(0xB2B2B2), x: 10, y: 10 }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CharShape {
    pub height: i32,
    pub text_color: Color,
    pub shade_color: Option<Color>,
    pub fonts: [u16; Lang::COUNT],
    pub ratio: [u8; Lang::COUNT],
    pub spacing: [i8; Lang::COUNT],
    pub rel_size: [u8; Lang::COUNT],
    pub offset: [i8; Lang::COUNT],
    pub bold: bool,
    pub italic: bool,
    pub underline: Option<Underline>,
    pub strikeout: Option<Strikeout>,
    pub script: Script,
    pub outline: u8,
    pub shadow: Shadow,
    pub emboss: bool,
    pub engrave: bool,
    pub emphasis: u8,
    pub use_kerning: bool,
    pub use_font_space: bool,
    pub border_fill: u16,
}

impl Default for CharShape {
    fn default() -> Self {
        CharShape {
            height: 1000,
            text_color: Color::BLACK,
            shade_color: None,
            fonts: [0; Lang::COUNT],
            ratio: [100; Lang::COUNT],
            spacing: [0; Lang::COUNT],
            rel_size: [100; Lang::COUNT],
            offset: [0; Lang::COUNT],
            bold: false,
            italic: false,
            underline: None,
            strikeout: None,
            script: Script::Normal,
            outline: 0,
            shadow: Shadow::default(),
            emboss: false,
            engrave: false,
            emphasis: 0,
            use_kerning: false,
            use_font_space: false,
            border_fill: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Align {
    #[default]
    Justify,
    Left,
    Right,
    Center,
    Distribute,
    DistributeSpace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LineSpacing {
    Percent(i32),
    Fixed(HwpUnit),
    BetweenLines(HwpUnit),
    AtLeast(HwpUnit),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LatinBreak {
    #[default]
    KeepWord,
    Hyphenation,
    BreakWord,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum NonLatinBreak {
    Word,
    #[default]
    Char,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TabKind {
    #[default]
    Left,
    Right,
    Center,
    Decimal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TabStop {
    pub pos: HwpUnit,
    pub kind: TabKind,
    pub leader: Option<LineShape>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct TabDef {
    pub auto_right: bool,
    pub stops: Vec<TabStop>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum VAlign {
    #[default]
    Baseline,
    Top,
    Center,
    Bottom,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum HeadingKind {
    #[default]
    None,
    Outline,
    Number,
    Bullet,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Heading {
    pub kind: HeadingKind,
    pub id: u16,
    pub level: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ParaShape {
    pub align: Align,
    pub valign: VAlign,
    pub heading: Heading,
    pub indent: HwpUnit,
    pub margin_left: HwpUnit,
    pub margin_right: HwpUnit,
    pub space_before: HwpUnit,
    pub space_after: HwpUnit,
    pub line_spacing: LineSpacing,
    pub latin_break: LatinBreak,
    pub non_latin_break: NonLatinBreak,
    pub widow_orphan: bool,
    pub keep_with_next: bool,
    pub keep_lines: bool,
    pub page_break_before: bool,
    pub snap_to_grid: bool,
    pub auto_space_eng: bool,
    pub auto_space_num: bool,
    pub condense: u8,
    pub font_line_height: bool,
    pub line_wrap: u8,
    pub suppress_line_numbers: bool,
    pub checked: bool,
    pub tab_def: u16,
    pub border_fill: u16,
    pub border_offset: [HwpUnit; 4],
    pub border_connect: bool,
    pub border_ignore_margin: bool,
}

impl Default for ParaShape {
    fn default() -> Self {
        ParaShape {
            align: Align::Justify,
            valign: VAlign::Baseline,
            heading: Heading::default(),
            indent: 0,
            margin_left: 0,
            margin_right: 0,
            space_before: 0,
            space_after: 0,
            line_spacing: LineSpacing::Percent(160),
            latin_break: LatinBreak::KeepWord,
            non_latin_break: NonLatinBreak::Char,
            widow_orphan: false,
            keep_with_next: false,
            keep_lines: false,
            page_break_before: false,
            snap_to_grid: true,
            auto_space_eng: false,
            auto_space_num: false,
            condense: 0,
            font_line_height: false,
            line_wrap: 0,
            suppress_line_numbers: false,
            checked: false,
            tab_def: 0,
            border_fill: 0,
            border_offset: [0; 4],
            border_connect: false,
            border_ignore_margin: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StyleKind {
    Para,
    Char,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub name: String,
    pub eng_name: String,
    pub kind: StyleKind,
    pub para_shape: u16,
    pub char_shape: u16,
    pub next_style: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontFace {
    pub name: String,
}
