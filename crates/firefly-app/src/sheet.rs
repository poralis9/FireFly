use crate::canvas::Canvas;
use crate::widgets::{HAlign, Painter, R, color};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetKind {
    Para,
    Char,
    Border,
    Tabs,
    Numbering,
    Columns,
}

impl SheetKind {
    #[cfg(test)]
    pub const ALL: [SheetKind; 6] =
        [SheetKind::Para, SheetKind::Char, SheetKind::Border, SheetKind::Tabs, SheetKind::Numbering, SheetKind::Columns];
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Val {
    Pick(usize),
    Num(f32),
    Flag(bool),
}

#[derive(Clone, Copy, Debug)]
pub enum Item {
    Pick(&'static [&'static str]),
    Num { min: f32, max: f32, step: f32, dec: usize },
    Flag,
}

#[derive(Clone, Copy, Debug)]
pub struct ItemDef {
    pub id: u8,
    pub caption: &'static str,
    pub item: Item,
}

#[derive(Clone, Copy, Debug)]
pub struct RowDef {
    pub label: &'static str,
    pub items: &'static [ItemDef],
}

const fn num(id: u8, caption: &'static str, min: f32, max: f32, step: f32, dec: usize) -> ItemDef {
    ItemDef { id, caption, item: Item::Num { min, max, step, dec } }
}

const fn flag(id: u8, caption: &'static str) -> ItemDef {
    ItemDef { id, caption, item: Item::Flag }
}

const fn pick(id: u8, options: &'static [&'static str]) -> ItemDef {
    ItemDef { id, caption: "", item: Item::Pick(options) }
}

pub mod para {
    pub const ALIGN: u8 = 0;
    pub const LEFT: u8 = 1;
    pub const RIGHT: u8 = 2;
    pub const INDENT: u8 = 3;
    pub const BEFORE: u8 = 4;
    pub const AFTER: u8 = 5;
    pub const SPACING_KIND: u8 = 6;
    pub const SPACING_VALUE: u8 = 7;
    pub const BREAK_KO: u8 = 8;
    pub const BREAK_EN: u8 = 9;
    pub const WIDOW: u8 = 10;
    pub const KEEP_NEXT: u8 = 11;
    pub const KEEP_LINES: u8 = 12;
    pub const PAGE_BEFORE: u8 = 13;
}

pub mod chr {
    pub const SIZE: u8 = 0;
    pub const RATIO: u8 = 1;
    pub const SPACING: u8 = 2;
    pub const OFFSET: u8 = 3;
    pub const BOLD: u8 = 4;
    pub const ITALIC: u8 = 5;
    pub const UNDERLINE: u8 = 6;
    pub const STRIKE: u8 = 7;
    pub const SUPER: u8 = 8;
    pub const SUB: u8 = 9;
    pub const SHADOW: u8 = 10;
    pub const KERNING: u8 = 11;
}

pub mod border {
    pub const SCOPE: u8 = 0;
    pub const SHAPE: u8 = 1;
    pub const WIDTH: u8 = 2;
    pub const COLOR: u8 = 3;
    pub const APPLY: u8 = 4;
}

pub mod tabs {
    pub const STOPS: usize = 3;
    pub const AUTO: u8 = 9;
    pub const CLEAR: u8 = 10;
}

pub mod num {
    pub const KIND: u8 = 0;
    pub const LEVEL: u8 = 1;
    pub const FORMAT: u8 = 2;
    pub const AFFIX: u8 = 3;
    pub const START: u8 = 4;
    pub const ALIGN: u8 = 5;
}

pub mod cols {
    pub const COUNT: u8 = 0;
    pub const LINE: u8 = 1;
    pub const GAP: u8 = 2;
    pub const SAME: u8 = 3;
    pub const W0: u8 = 4;
    pub const SHOWN_WIDTHS: usize = 3;
}

pub const BORDER_SCOPES: [&str; 7] = ["모두", "바깥", "안쪽", "위", "아래", "왼쪽", "오른쪽"];
pub const BORDER_SHAPES: [&str; 6] = ["없음", "실선", "파선", "점선", "일점쇄선", "이중선"];
pub const BORDER_COLORS: [&str; 5] = ["검정", "회색", "빨강", "파랑", "초록"];
pub const TAB_KINDS: [&str; 4] = ["왼쪽", "오른쪽", "가운데", "소수점"];
pub const TAB_LEADERS: [&str; 3] = ["채움 없음", "점선 채움", "실선 채움"];
pub const HEAD_KINDS: [&str; 4] = ["없음", "문단 번호", "개요 번호", "글머리표"];
pub const NUM_FORMATS: [&str; 8] = ["1", "가", "①", "I", "i", "A", "a", "ㄱ"];
pub const NUM_AFFIXES: [&str; 4] = ["1.", "1)", "(1)", "1"];
pub const HEAD_ALIGNS: [&str; 3] = ["왼쪽", "가운데", "오른쪽"];

const BORDER_ROWS: &[RowDef] = &[
    RowDef { label: "범위", items: &[pick(border::SCOPE, &BORDER_SCOPES)] },
    RowDef { label: "선 종류", items: &[pick(border::SHAPE, &BORDER_SHAPES)] },
    RowDef { label: "굵기·색", items: &[num(border::WIDTH, "굵기 mm", 0.1, 5.0, 0.1, 2), pick(border::COLOR, &BORDER_COLORS)] },
    RowDef { label: "", items: &[flag(border::APPLY, "고른 칸에 적용")] },
];

const TAB_ROWS: &[RowDef] = &[
    RowDef { label: "탭 1", items: &[num(0, "위치 mm", 0.0, 500.0, 1.0, 1), pick(1, &TAB_KINDS)] },
    RowDef { label: "", items: &[pick(2, &TAB_LEADERS)] },
    RowDef { label: "탭 2", items: &[num(3, "위치 mm", 0.0, 500.0, 1.0, 1), pick(4, &TAB_KINDS)] },
    RowDef { label: "", items: &[pick(5, &TAB_LEADERS)] },
    RowDef { label: "탭 3", items: &[num(6, "위치 mm", 0.0, 500.0, 1.0, 1), pick(7, &TAB_KINDS)] },
    RowDef { label: "", items: &[pick(8, &TAB_LEADERS)] },
    RowDef { label: "그 밖", items: &[flag(tabs::AUTO, "문단 끝 오른쪽 탭"), flag(tabs::CLEAR, "탭 모두 지우기")] },
];

const NUM_ROWS: &[RowDef] = &[
    RowDef { label: "종류", items: &[pick(num::KIND, &HEAD_KINDS)] },
    RowDef { label: "수준", items: &[num(num::LEVEL, "수준", 1.0, 10.0, 1.0, 0)] },
    RowDef { label: "번호 모양", items: &[pick(num::FORMAT, &NUM_FORMATS)] },
    RowDef { label: "앞뒤 글자", items: &[pick(num::AFFIX, &NUM_AFFIXES)] },
    RowDef { label: "시작·정렬", items: &[num(num::START, "시작", 0.0, 9999.0, 1.0, 0), pick(num::ALIGN, &HEAD_ALIGNS)] },
];

const COL_ROWS: &[RowDef] = &[
    RowDef { label: "단", items: &[num(cols::COUNT, "단 수", 1.0, 8.0, 1.0, 0), flag(cols::LINE, "구분선")] },
    RowDef { label: "간격", items: &[num(cols::GAP, "간격 mm", 0.0, 100.0, 0.5, 1)] },
    RowDef { label: "너비", items: &[pick(cols::SAME, &["같게", "다르게"])] },
    RowDef {
        label: "단 너비 mm",
        items: &[
            num(cols::W0, "1단", 5.0, 1000.0, 1.0, 1),
            num(cols::W0 + 1, "2단", 5.0, 1000.0, 1.0, 1),
            num(cols::W0 + 2, "3단", 5.0, 1000.0, 1.0, 1),
        ],
    },
];

pub const ALIGNS: [&str; 6] = ["양쪽", "왼쪽", "오른쪽", "가운데", "배분", "나눔"];
pub const SPACING_KINDS: [&str; 4] = ["비율 %", "고정 값", "여백만", "최소"];

const PARA_ROWS: &[RowDef] = &[
    RowDef { label: "정렬", items: &[pick(para::ALIGN, &ALIGNS)] },
    RowDef {
        label: "여백 pt",
        items: &[
            num(para::LEFT, "왼쪽", 0.0, 1000.0, 1.0, 1),
            num(para::RIGHT, "오른쪽", 0.0, 1000.0, 1.0, 1),
            num(para::INDENT, "첫 줄", -1000.0, 1000.0, 1.0, 1),
        ],
    },
    RowDef {
        label: "간격 pt",
        items: &[num(para::BEFORE, "문단 위", 0.0, 1000.0, 1.0, 1), num(para::AFTER, "문단 아래", 0.0, 1000.0, 1.0, 1)],
    },
    RowDef { label: "줄 간격", items: &[pick(para::SPACING_KIND, &SPACING_KINDS)] },
    RowDef { label: "", items: &[num(para::SPACING_VALUE, "값", 0.0, 1000.0, 5.0, 0)] },
    RowDef { label: "한글 줄바꿈", items: &[pick(para::BREAK_KO, &["어절", "글자"])] },
    RowDef { label: "영문 줄바꿈", items: &[pick(para::BREAK_EN, &["단어", "하이픈", "글자"])] },
    RowDef { label: "쪽 나눔", items: &[flag(para::WIDOW, "외톨이줄 보호"), flag(para::KEEP_LINES, "문단 보호")] },
    RowDef { label: "", items: &[flag(para::KEEP_NEXT, "다음 문단과 함께"), flag(para::PAGE_BEFORE, "앞에서 쪽 나눔")] },
];

const CHAR_ROWS: &[RowDef] = &[
    RowDef {
        label: "크기·폭",
        items: &[
            num(chr::SIZE, "크기 pt", 1.0, 4096.0, 0.5, 1),
            num(chr::RATIO, "장평 %", 50.0, 200.0, 1.0, 0),
            num(chr::SPACING, "자간 %", -50.0, 50.0, 1.0, 0),
        ],
    },
    RowDef { label: "글자 위치", items: &[num(chr::OFFSET, "위치 %", -100.0, 100.0, 1.0, 0)] },
    RowDef {
        label: "꾸밈",
        items: &[flag(chr::BOLD, "진하게"), flag(chr::ITALIC, "기울임"), flag(chr::UNDERLINE, "밑줄"), flag(chr::STRIKE, "취소선")],
    },
    RowDef {
        label: "",
        items: &[flag(chr::SUPER, "위 첨자"), flag(chr::SUB, "아래 첨자"), flag(chr::SHADOW, "그림자"), flag(chr::KERNING, "커닝")],
    },
];

pub fn rows(kind: SheetKind) -> &'static [RowDef] {
    match kind {
        SheetKind::Para => PARA_ROWS,
        SheetKind::Char => CHAR_ROWS,
        SheetKind::Border => BORDER_ROWS,
        SheetKind::Tabs => TAB_ROWS,
        SheetKind::Numbering => NUM_ROWS,
        SheetKind::Columns => COL_ROWS,
    }
}

pub fn title(kind: SheetKind) -> &'static str {
    match kind {
        SheetKind::Para => "문단 모양",
        SheetKind::Char => "글자 모양",
        SheetKind::Border => "칸 테두리",
        SheetKind::Tabs => "탭 (지금 문단)",
        SheetKind::Numbering => "문단 번호 정의 (지금 문단의 수준)",
        SheetKind::Columns => "단 설정 (지금 문단부터)",
    }
}

pub fn def(kind: SheetKind, id: u8) -> Option<ItemDef> {
    rows(kind).iter().flat_map(|r| r.items.iter()).find(|d| d.id == id).copied()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub id: u8,
    pub option: usize,
}

struct Laid {
    frame: R,
    slots: Vec<(Slot, R)>,
    labels: Vec<(String, f32, f32, bool)>,
    rules: Vec<f32>,
    title_base: f32,
    fs: f32,
}

pub struct Sheet {
    pub kind: SheetKind,
    pub x: f32,
    pub y: f32,
    pub hover: Option<Slot>,
    pub editing: Option<(u8, String, bool)>,
}

pub fn format_num(v: f32, dec: usize) -> String {
    let s = format!("{v:.dec$}");
    if dec > 0 && s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
}

impl Sheet {
    pub fn new(kind: SheetKind, x: f32, y: f32) -> Self {
        Sheet { kind, x, y, hover: None, editing: None }
    }

    fn layout(&self, scale: f32, win_w: f32, spacing_pct: bool) -> Laid {
        let s = |v: f32| (v * scale).round();
        let width = s(460.0);
        let x0 = self.x.min(win_w - width - s(4.0)).max(0.0);
        let pad = s(14.0);
        let label_w = s(78.0);
        let col = x0 + pad + label_w;
        let right = x0 + width - pad;
        let row_h = s(26.0);
        let gap = s(5.0);
        let fs = (12.5 * scale).round();
        let mut slots = Vec::new();
        let mut labels = Vec::new();
        let mut rules = Vec::new();
        let mut y = self.y + pad;
        let title_base = (y + fs).round();
        labels.push((title(self.kind).to_string(), x0 + pad, title_base, false));
        y += fs * 1.6;
        rules.push(y);
        y += gap * 2.0;
        for row in rows(self.kind) {
            if !row.label.is_empty() {
                labels.push((row.label.to_string(), x0 + pad, (y + row_h * 0.5 + fs * 0.36).round(), true));
            }
            let n = row.items.len();
            let picks: usize = row.items.iter().map(|d| if let Item::Pick(o) = d.item { o.len() } else { 0 }).sum();
            let fixed = row.items.iter().filter(|d| !matches!(d.item, Item::Pick(_))).count();
            let fixed_w = if picks > 0 && fixed > 0 { s(130.0) } else { ((right - col - gap * (n as f32 - 1.0)) / n as f32).floor() };
            let chips_left = right - col - fixed as f32 * (fixed_w + gap);
            let chip_w = if picks > 0 { ((chips_left - gap * (picks as f32 - 1.0)) / picks as f32).floor() } else { 0.0 };
            let mut x = col;
            for d in row.items {
                match d.item {
                    Item::Pick(opts) => {
                        for k in 0..opts.len() {
                            slots.push((Slot { id: d.id, option: k }, R::new(x, y, x + chip_w, y + row_h)));
                            x += chip_w + gap;
                        }
                    }
                    Item::Num { .. } | Item::Flag => {
                        slots.push((Slot { id: d.id, option: 0 }, R::new(x, y, x + fixed_w, y + row_h)));
                        x += fixed_w + gap;
                    }
                }
            }
            y += row_h + gap;
        }
        let _ = spacing_pct;
        y += gap;
        labels.push(("값 칸 위에서 휠·↑↓: 바꾸기 · Tab: 다음 칸 · Esc: 닫기".to_string(), x0 + pad, (y + fs * 0.8).round(), false));
        y += fs * 1.6 + pad * 0.5;
        Laid { frame: R::new(x0, self.y, x0 + width, y), slots, labels, rules, title_base, fs }
    }

    pub fn frame(&self, scale: f32, win_w: f32) -> R {
        self.layout(scale, win_w, false).frame
    }

    pub fn slot_at(&self, scale: f32, win_w: f32, x: f32, y: f32) -> Option<Slot> {
        self.layout(scale, win_w, false).slots.into_iter().find(|(_, r)| r.contains(x, y)).map(|(s, _)| s)
    }

    pub fn num_ids(&self) -> Vec<u8> {
        rows(self.kind)
            .iter()
            .flat_map(|r| r.items.iter())
            .filter(|d| matches!(d.item, Item::Num { .. }))
            .map(|d| d.id)
            .collect()
    }

    pub fn edited_value(&self) -> Option<(u8, f32)> {
        let (id, buf, fresh) = self.editing.as_ref()?;
        if *fresh {
            return None;
        }
        let v: f32 = buf.trim().replace(',', ".").parse().ok()?;
        v.is_finite().then_some((*id, v))
    }

    pub fn draw(&self, cv: &mut Canvas, p: &mut Painter, values: &dyn Fn(u8) -> Option<Val>, scale: f32, win_w: f32) {
        let l = self.layout(scale, win_w, false);
        let f = l.frame;
        let line = scale.max(1.0).round();
        cv.reset_clip();
        cv.fill_alpha(f.x0 + 2.0 * scale, f.y0 + 3.0 * scale, f.x1 + 3.0 * scale, f.y1 + 4.0 * scale, 0, 30);
        cv.fill(f.x0, f.y0, f.x1, f.y1, color::FIELD);
        cv.stroke(f.x0, f.y0, f.x1, f.y1, line, color::POPUP_LINE);
        let fs = l.fs;
        for (i, (text, x, base, muted)) in l.labels.iter().enumerate() {
            let fg = if *muted || i + 1 == l.labels.len() { 0x6B727C } else { color::TEXT };
            if i == 0 {
                p.text_styled(cv, text, *x, *base, fs, fg, HAlign::Left, true, false);
            } else {
                p.text(cv, text, *x, *base, fs, fg, HAlign::Left);
            }
        }
        for &y in &l.rules {
            cv.fill(f.x0 + 14.0 * scale, y, f.x1 - 14.0 * scale, y + line, color::LINE);
        }
        let _ = l.title_base;
        for (slot, r) in &l.slots {
            let Some(d) = def(self.kind, slot.id) else { continue };
            let hovered = self.hover == Some(*slot);
            let base = (r.y0 + r.h() * 0.5 + fs * 0.36).round();
            let val = values(slot.id);
            match d.item {
                Item::Num { dec, .. } => {
                    let editing = self.editing.as_ref().filter(|e| e.0 == slot.id);
                    cv.fill(r.x0, r.y0, r.x1, r.y1, color::FIELD);
                    let edge = if editing.is_some() || hovered { color::PRIMARY } else { color::FIELD_LINE };
                    cv.stroke(r.x0, r.y0, r.x1, r.y1, if editing.is_some() { 2.0 * line } else { line }, edge);
                    let pad = 8.0 * scale;
                    p.text(cv, d.caption, r.x0 + pad, base, fs * 0.92, 0x6B727C, HAlign::Left);
                    let shown = match (editing, val) {
                        (Some((_, buf, fresh)), Some(Val::Num(v))) => {
                            if *fresh { format_num(v, dec) } else { buf.clone() }
                        }
                        (_, Some(Val::Num(v))) => format_num(v, dec),
                        _ => String::new(),
                    };
                    if let Some((_, _, true)) = editing {
                        let w = p.measure(&shown, fs);
                        cv.fill_alpha(r.x1 - pad - w - 2.0, r.y0 + 4.0 * scale, r.x1 - pad + 2.0, r.y1 - 4.0 * scale, color::PRIMARY, 50);
                    }
                    p.text(cv, &shown, r.x1 - pad, base, fs, color::TEXT, HAlign::Right);
                    if let Some((_, _, false)) = editing {
                        let cx = (r.x1 - pad + 1.0).round();
                        cv.fill(cx, r.y0 + 5.0 * scale, cx + line, r.y1 - 5.0 * scale, color::TEXT);
                    }
                }
                Item::Pick(opts) => {
                    let active = val == Some(Val::Pick(slot.option));
                    chip(cv, p, *r, opts[slot.option], active, hovered, fs, line, scale, base);
                }
                Item::Flag => {
                    let active = val == Some(Val::Flag(true));
                    chip(cv, p, *r, d.caption, active, hovered, fs, line, scale, base);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn chip(cv: &mut Canvas, p: &mut Painter, r: R, text: &str, active: bool, hovered: bool, fs: f32, line: f32, scale: f32, base: f32) {
    let bg = if active {
        color::ACTIVE
    } else if hovered {
        color::HOVER
    } else {
        color::FIELD
    };
    cv.fill(r.x0, r.y0, r.x1, r.y1, bg);
    if !active {
        cv.stroke(r.x0, r.y0, r.x1, r.y1, line, if hovered { color::POPUP_LINE } else { color::FIELD_LINE });
    }
    let fg = if active { color::ACTIVE_TEXT } else { color::TEXT };
    let shown = p.fit(text, fs, r.w() - 6.0 * scale);
    p.text_styled(cv, &shown, r.cx(), base, fs, fg, HAlign::Center, active, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_item_has_one_definition_and_ids_are_unique() {
        for kind in SheetKind::ALL {
            let mut ids: Vec<u8> = rows(kind).iter().flat_map(|r| r.items.iter()).map(|d| d.id).collect();
            let n = ids.len();
            ids.sort_unstable();
            ids.dedup();
            assert_eq!(ids.len(), n, "{kind:?}");
            for id in ids {
                assert!(def(kind, id).is_some());
            }
        }
    }

    #[test]
    fn numbers_trim_trailing_zeros() {
        assert_eq!(format_num(10.0, 1), "10");
        assert_eq!(format_num(10.5, 1), "10.5");
        assert_eq!(format_num(-3.0, 0), "-3");
        assert_eq!(format_num(160.0, 0), "160");
    }

    #[test]
    fn slots_cover_every_option_and_fit_in_the_frame() {
        for kind in SheetKind::ALL {
            let sh = Sheet::new(kind, 10.0, 40.0);
            let l = sh.layout(1.0, 900.0, false);
            let want: usize = rows(kind)
                .iter()
                .flat_map(|r| r.items.iter())
                .map(|d| if let Item::Pick(o) = d.item { o.len() } else { 1 })
                .sum();
            assert_eq!(l.slots.len(), want);
            for (_, r) in &l.slots {
                assert!(r.x0 >= l.frame.x0 && r.x1 <= l.frame.x1 && r.y1 <= l.frame.y1, "{r:?} {:?}", l.frame);
            }
        }
    }
}
