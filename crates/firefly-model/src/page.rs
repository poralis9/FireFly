use crate::HwpUnit;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PageSide {
    #[default]
    Both,
    Even,
    Odd,
}

impl PageSide {
    pub fn matches(self, number: u32) -> bool {
        match self {
            PageSide::Both => true,
            PageSide::Even => number % 2 == 0,
            PageSide::Odd => number % 2 == 1,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NumFormat {
    #[default]
    Digit,
    CircledDigit,
    RomanUpper,
    RomanLower,
    LatinUpper,
    LatinLower,
    CircledLatinUpper,
    CircledLatinLower,
    HangulSyllable,
    CircledHangulSyllable,
    HangulJamo,
    CircledHangulJamo,
    HangulPhonetic,
    Ideograph,
    CircledIdeograph,
    DecagonCircle,
    DecagonCircleHanja,
    Symbol,
    UserChar,
}

const SYLLABLES: [char; 14] = ['가', '나', '다', '라', '마', '바', '사', '아', '자', '차', '카', '타', '파', '하'];
const JAMO: [char; 14] = ['ㄱ', 'ㄴ', 'ㄷ', 'ㄹ', 'ㅁ', 'ㅂ', 'ㅅ', 'ㅇ', 'ㅈ', 'ㅊ', 'ㅋ', 'ㅌ', 'ㅍ', 'ㅎ'];
const PHONETIC: [&str; 10] = ["일", "이", "삼", "사", "오", "육", "칠", "팔", "구", "십"];
const IDEOGRAPH: [char; 10] = ['一', '二', '三', '四', '五', '六', '七', '八', '九', '十'];

fn roman(mut n: u32) -> String {
    const TABLE: [(u32, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut out = String::new();
    for (v, s) in TABLE {
        while n >= v {
            out.push_str(s);
            n -= v;
        }
    }
    out
}

fn latin(n: u32, base: u8) -> String {
    let mut n = n;
    let mut out = Vec::new();
    while n > 0 {
        n -= 1;
        out.push((base + (n % 26) as u8) as char);
        n /= 26;
    }
    out.iter().rev().collect()
}

impl NumFormat {
    pub fn circled(self) -> bool {
        matches!(
            self,
            NumFormat::CircledDigit
                | NumFormat::CircledLatinUpper
                | NumFormat::CircledLatinLower
                | NumFormat::CircledHangulSyllable
                | NumFormat::CircledHangulJamo
                | NumFormat::CircledIdeograph
        )
    }

    pub fn format(self, n: u32, user: Option<char>) -> String {
        let cycle = |table: &[char]| table[(n.max(1) as usize - 1) % table.len()].to_string();
        let circled = |first: u32, count: u32| {
            if (1..=count).contains(&n) { char::from_u32(first + n - 1).map(String::from) } else { None }
        };
        let out = match self {
            NumFormat::Digit => None,
            NumFormat::CircledDigit | NumFormat::DecagonCircle => circled(0x2460, 20),
            NumFormat::RomanUpper if n > 0 => Some(roman(n)),
            NumFormat::RomanLower if n > 0 => Some(roman(n).to_lowercase()),
            NumFormat::LatinUpper if n > 0 => Some(latin(n, b'A')),
            NumFormat::LatinLower if n > 0 => Some(latin(n, b'a')),
            NumFormat::CircledLatinUpper => circled(0x24B6, 26),
            NumFormat::CircledLatinLower => circled(0x24D0, 26),
            NumFormat::HangulSyllable => Some(cycle(&SYLLABLES)),
            NumFormat::CircledHangulSyllable => circled(0x326E, 14),
            NumFormat::HangulJamo => Some(cycle(&JAMO)),
            NumFormat::CircledHangulJamo => circled(0x3260, 14),
            NumFormat::HangulPhonetic if (1..=10).contains(&n) => Some(PHONETIC[n as usize - 1].to_string()),
            NumFormat::Ideograph | NumFormat::DecagonCircleHanja if (1..=10).contains(&n) => {
                Some(IDEOGRAPH[n as usize - 1].to_string())
            }
            NumFormat::CircledIdeograph => circled(0x3280, 10),
            NumFormat::Symbol | NumFormat::UserChar => user.map(String::from),
            _ => None,
        };
        out.unwrap_or_else(|| n.to_string())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NumStyle {
    pub format: NumFormat,
    pub user: Option<char>,
    pub prefix: Option<char>,
    pub suffix: Option<char>,
    pub superscript: bool,
}

impl NumStyle {
    pub const NOTE: NumStyle =
        NumStyle { format: NumFormat::Digit, user: None, prefix: None, suffix: Some(')'), superscript: false };

    pub fn text(&self, n: u32) -> String {
        let mut s = String::new();
        s.extend(self.prefix);
        s.push_str(&self.format.format(n, self.user));
        s.extend(self.suffix);
        s
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PageNumPos {
    None,
    TopLeft,
    TopCenter,
    TopRight,
    BottomLeft,
    #[default]
    BottomCenter,
    BottomRight,
    OutsideTop,
    OutsideBottom,
    InsideTop,
    InsideBottom,
}

impl PageNumPos {
    pub fn is_top(self) -> bool {
        matches!(
            self,
            PageNumPos::TopLeft
                | PageNumPos::TopCenter
                | PageNumPos::TopRight
                | PageNumPos::OutsideTop
                | PageNumPos::InsideTop
        )
    }

    pub fn side(self, number: u32) -> i32 {
        let odd = number % 2 == 1;
        match self {
            PageNumPos::TopLeft | PageNumPos::BottomLeft => -1,
            PageNumPos::TopRight | PageNumPos::BottomRight => 1,
            PageNumPos::OutsideTop | PageNumPos::OutsideBottom => {
                if odd {
                    1
                } else {
                    -1
                }
            }
            PageNumPos::InsideTop | PageNumPos::InsideBottom => {
                if odd {
                    -1
                } else {
                    1
                }
            }
            _ => 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PageNumber {
    pub pos: PageNumPos,
    pub format: NumFormat,
    pub side: Option<char>,
}

impl PageNumber {
    pub fn text(&self, n: u32) -> String {
        let num = self.format.format(n, None);
        match self.side {
            Some(c) => format!("{c} {num} {c}"),
            None => num,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumKind {
    Page,
    TotalPages,
    Footnote,
    Endnote,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoteDef {
    pub style: NumStyle,
    pub line_length: HwpUnit,
    pub line_width: HwpUnit,
    pub above_line: HwpUnit,
    pub below_line: HwpUnit,
    pub between: HwpUnit,
    pub numbering: NoteNumbering,
    pub start: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NoteNumbering {
    #[default]
    Continuous,
    PerSection,
    PerPage,
}

impl Default for NoteDef {
    fn default() -> Self {
        NoteDef {
            style: NumStyle::NOTE,
            line_length: -1,
            line_width: 34,
            above_line: 850,
            below_line: 567,
            between: 283,
            numbering: NoteNumbering::Continuous,
            start: 1,
        }
    }
}

impl NoteDef {
    pub fn line_len(&self, body_width: HwpUnit) -> HwpUnit {
        if self.line_length < 0 { body_width / 3 } else { self.line_length.min(body_width) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_formats() {
        assert_eq!(NumFormat::RomanUpper.format(14, None), "XIV");
        assert_eq!(NumFormat::RomanLower.format(9, None), "ix");
        assert_eq!(NumFormat::LatinUpper.format(28, None), "AB");
        assert_eq!(NumFormat::HangulSyllable.format(15, None), "가");
        assert_eq!(NumFormat::CircledDigit.format(3, None), "③");
        assert_eq!(NumFormat::CircledDigit.format(21, None), "21");
        assert_eq!(PageNumber { side: Some('-'), ..Default::default() }.text(7), "- 7 -");
        assert_eq!(NumStyle::NOTE.text(2), "2)");
        assert_eq!(PageNumPos::OutsideBottom.side(3), 1);
        assert_eq!(PageNumPos::OutsideBottom.side(4), -1);
    }
}
