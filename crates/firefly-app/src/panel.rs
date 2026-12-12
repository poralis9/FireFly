use firefly_model::{NumFormat, PageDef, PageNumPos, PageNumber, mm};

use crate::canvas::Canvas;
use crate::widgets::{HAlign, Painter, R, color};

pub const PAPERS: [(&str, f32, f32); 7] = [
    ("A4", 210.0, 297.0),
    ("A3", 297.0, 420.0),
    ("A5", 148.0, 210.0),
    ("B4", 257.0, 364.0),
    ("B5", 182.0, 257.0),
    ("Letter", 215.9, 279.4),
    ("Legal", 215.9, 355.6),
];

pub const MARGINS: [&str; 7] = ["위", "아래", "왼쪽", "오른쪽", "머리말", "꼬리말", "제본"];

pub const NUM_POS: [(PageNumPos, &str); 7] = [
    (PageNumPos::None, "없음"),
    (PageNumPos::TopLeft, "위 왼쪽"),
    (PageNumPos::TopCenter, "위 가운데"),
    (PageNumPos::TopRight, "위 오른쪽"),
    (PageNumPos::BottomLeft, "아래 왼쪽"),
    (PageNumPos::BottomCenter, "아래 가운데"),
    (PageNumPos::BottomRight, "아래 오른쪽"),
];

pub const NUM_STYLES: [(&str, NumFormat, Option<char>); 5] = [
    ("1 2 3", NumFormat::Digit, None),
    ("- 1 -", NumFormat::Digit, Some('-')),
    ("i ii iii", NumFormat::RomanLower, None),
    ("I II III", NumFormat::RomanUpper, None),
    ("가 나 다", NumFormat::HangulSyllable, None),
];

pub fn margin_value(page: &PageDef, i: usize) -> i32 {
    let m = &page.margin;
    [m.top, m.bottom, m.left, m.right, m.header, m.footer, m.gutter][i]
}

pub fn set_margin(page: &mut PageDef, i: usize, v: i32) {
    let m = &mut page.margin;
    *[&mut m.top, &mut m.bottom, &mut m.left, &mut m.right, &mut m.header, &mut m.footer, &mut m.gutter][i] = v;
}

fn to_mm(v: i32) -> f32 {
    v as f32 * 25.4 / 7200.0
}

pub fn fmt_mm(v: i32) -> String {
    format!("{:.1}", to_mm(v))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Edit,
    Remove,
    Side(u8),
}

pub const SIDES: [&str; 3] = ["양쪽", "홀수 쪽", "짝수 쪽"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Paper(usize),
    Landscape(bool),
    Margin(usize),
    Header(Act),
    Footer(Act),
    NumPos(usize),
    NumStyle(usize),
}

pub struct PanelState {
    pub page: PageDef,
    pub header: bool,
    pub footer: bool,
    pub header_sides: [bool; 3],
    pub footer_sides: [bool; 3],
    pub page_num: Option<PageNumber>,
}

pub struct PagePanel {
    pub x: f32,
    pub y: f32,
    pub hover: Option<Item>,
    pub editing: Option<(usize, String, bool)>,
}

struct Label {
    text: String,
    x: f32,
    base: f32,
    muted: bool,
}

struct Laid {
    frame: R,
    items: Vec<(Item, R, String)>,
    labels: Vec<Label>,
    rules: Vec<f32>,
}

impl PagePanel {
    pub fn new(x: f32, y: f32) -> Self {
        PagePanel { x, y, hover: None, editing: None }
    }

    fn layout(&self, st: &PanelState, scale: f32, win_w: f32) -> Laid {
        let s = |v: f32| (v * scale).round();
        let width = s(408.0);
        let x0 = self.x.min(win_w - width - s(4.0)).max(0.0);
        let pad = s(14.0);
        let col = x0 + pad + s(64.0);
        let right = x0 + width - pad;
        let row_h = s(26.0);
        let gap = s(4.0);
        let fs = (12.5 * scale).round();
        let mut items = Vec::new();
        let mut labels = Vec::new();
        let mut rules = Vec::new();
        let mut y = self.y + pad;
        let label = |labels: &mut Vec<Label>, text: &str, y: f32| {
            labels.push(Label { text: text.into(), x: x0 + pad, base: (y + row_h * 0.5 + fs * 0.36).round(), muted: false });
        };
        let chips = |items: &mut Vec<(Item, R, String)>, y: f32, list: Vec<(Item, String)>, n: usize| {
            let w = ((right - col - gap * (n as f32 - 1.0)) / n as f32).floor();
            for (k, (item, text)) in list.into_iter().enumerate() {
                let x = col + k as f32 * (w + gap);
                items.push((item, R::new(x, y, x + w, y + row_h), text));
            }
        };

        label(&mut labels, "용지", y);
        chips(&mut items, y, PAPERS.iter().enumerate().map(|(i, p)| (Item::Paper(i), p.0.to_string())).collect(), 7);
        y += row_h + gap * 2.0;

        label(&mut labels, "방향", y);
        let ow = s(64.0);
        for (k, (land, text)) in [(false, "세로"), (true, "가로")].into_iter().enumerate() {
            let x = col + k as f32 * (ow + gap);
            items.push((Item::Landscape(land), R::new(x, y, x + ow, y + row_h), text.into()));
        }
        let (w, h) = st.page.size();
        labels.push(Label {
            text: format!("{} × {} mm", fmt_mm(w).trim_end_matches(".0"), fmt_mm(h).trim_end_matches(".0")),
            x: col + 2.0 * (ow + gap) + s(8.0),
            base: (y + row_h * 0.5 + fs * 0.36).round(),
            muted: true,
        });
        y += row_h + gap * 3.0;

        label(&mut labels, "여백 mm", y);
        let cell = (right - col - s(12.0)) / 2.0;
        let lw = s(46.0);
        for (i, name) in MARGINS.iter().enumerate() {
            let cx = col + (i % 2) as f32 * (cell + s(12.0));
            let cy = y + (i / 2) as f32 * (row_h + gap);
            labels.push(Label {
                text: name.to_string(),
                x: cx,
                base: (cy + row_h * 0.5 + fs * 0.36).round(),
                muted: true,
            });
            items.push((Item::Margin(i), R::new(cx + lw, cy, cx + cell, cy + row_h), fmt_mm(margin_value(&st.page, i))));
        }
        y += 4.0 * (row_h + gap) + gap;
        rules.push(y);
        y += gap * 3.0;

        for (footer, exists) in [(false, st.header), (true, st.footer)] {
            label(&mut labels, if footer { "꼬리말" } else { "머리말" }, y);
            let mk = |a: Act| if footer { Item::Footer(a) } else { Item::Header(a) };
            let bw = s(84.0);
            let edit = if exists { "고치기" } else { "만들기" };
            items.push((mk(Act::Edit), R::new(col, y, col + bw, y + row_h), edit.into()));
            if exists {
                items.push((mk(Act::Remove), R::new(col + bw + gap, y, col + 2.0 * bw + gap, y + row_h), "지우기".into()));
            }
            y += row_h + gap;
            let sw = ((right - col - gap * 2.0) / 3.0).floor();
            for (k, name) in SIDES.iter().enumerate() {
                let x = col + k as f32 * (sw + gap);
                items.push((mk(Act::Side(k as u8)), R::new(x, y, x + sw, y + row_h), format!("이 구역 {name}")));
            }
            y += row_h + gap;
        }
        y += gap * 2.0;
        rules.push(y);
        y += gap * 3.0;

        label(&mut labels, "쪽 번호", y);
        let top: Vec<(Item, String)> = (0..4).map(|i| (Item::NumPos(i), NUM_POS[i].1.to_string())).collect();
        chips(&mut items, y, top, 4);
        y += row_h + gap;
        let w4 = ((right - col - gap * 3.0) / 4.0).floor();
        for (k, i) in (4..7).enumerate() {
            let x = col + (k + 1) as f32 * (w4 + gap);
            items.push((Item::NumPos(i), R::new(x, y, x + w4, y + row_h), NUM_POS[i].1.to_string()));
        }
        y += row_h + gap * 2.0;
        label(&mut labels, "번호 모양", y);
        chips(&mut items, y, NUM_STYLES.iter().enumerate().map(|(i, n)| (Item::NumStyle(i), n.0.to_string())).collect(), 5);
        y += row_h + gap * 2.0;

        labels.push(Label {
            text: "여백 칸 위에서 휠: 1mm씩 (Ctrl: 0.1mm) · Esc: 닫기".into(),
            x: x0 + pad,
            base: (y + fs).round(),
            muted: true,
        });
        y += fs + pad;
        Laid { frame: R::new(x0, self.y, x0 + width, y), items, labels, rules }
    }

    pub fn frame(&self, st: &PanelState, scale: f32, win_w: f32) -> R {
        self.layout(st, scale, win_w).frame
    }

    pub fn item_at(&self, st: &PanelState, scale: f32, win_w: f32, x: f32, y: f32) -> Option<Item> {
        self.layout(st, scale, win_w).items.into_iter().find(|(_, r, _)| r.contains(x, y)).map(|(i, ..)| i)
    }

    fn active(&self, item: Item, st: &PanelState) -> bool {
        let near = |a: i32, b: f32| (a - mm(b)).abs() <= mm(1.0);
        match item {
            Item::Paper(i) => near(st.page.width, PAPERS[i].1) && near(st.page.height, PAPERS[i].2),
            Item::Landscape(l) => st.page.landscape == l,
            Item::NumPos(i) => st.page_num.map_or(PageNumPos::None, |p| p.pos) == NUM_POS[i].0,
            Item::NumStyle(i) => {
                st.page_num.is_some_and(|p| p.pos != PageNumPos::None && (p.format, p.side) == (NUM_STYLES[i].1, NUM_STYLES[i].2))
            }
            Item::Header(Act::Side(k)) => st.header_sides[k as usize],
            Item::Footer(Act::Side(k)) => st.footer_sides[k as usize],
            _ => false,
        }
    }

    pub fn draw(&self, cv: &mut Canvas, p: &mut Painter, st: &PanelState, scale: f32, win_w: f32) {
        let l = self.layout(st, scale, win_w);
        let f = l.frame;
        let line = scale.max(1.0).round();
        cv.reset_clip();
        cv.fill_alpha(f.x0 + 2.0 * scale, f.y0 + 3.0 * scale, f.x1 + 3.0 * scale, f.y1 + 4.0 * scale, 0, 30);
        cv.fill(f.x0, f.y0, f.x1, f.y1, color::FIELD);
        cv.stroke(f.x0, f.y0, f.x1, f.y1, line, color::POPUP_LINE);
        let fs = (12.5 * scale).round();
        for lb in &l.labels {
            let fg = if lb.muted { 0x6B727C } else { color::TEXT };
            p.text(cv, &lb.text, lb.x, lb.base, fs, fg, HAlign::Left);
        }
        for &y in &l.rules {
            cv.fill(f.x0 + 14.0 * scale, y, f.x1 - 14.0 * scale, y + line, color::LINE);
        }
        for (item, r, text) in &l.items {
            let hovered = self.hover == Some(*item);
            let base = (r.y0 + r.h() * 0.5 + fs * 0.36).round();
            if let Item::Margin(i) = item {
                let editing = self.editing.as_ref().filter(|e| e.0 == *i);
                cv.fill(r.x0, r.y0, r.x1, r.y1, color::FIELD);
                let edge = if editing.is_some() || hovered { color::PRIMARY } else { color::FIELD_LINE };
                cv.stroke(r.x0, r.y0, r.x1, r.y1, if editing.is_some() { 2.0 * line } else { line }, edge);
                let pad = 8.0 * scale;
                match editing {
                    Some((_, buf, fresh)) => {
                        let shown = if *fresh { text.as_str() } else { buf.as_str() };
                        if *fresh {
                            let w = p.measure(shown, fs);
                            cv.fill_alpha(r.x1 - pad - w - 2.0, r.y0 + 4.0 * scale, r.x1 - pad + 2.0, r.y1 - 4.0 * scale, color::PRIMARY, 50);
                        }
                        p.text(cv, shown, r.x1 - pad, base, fs, color::TEXT, HAlign::Right);
                        let cx = (r.x1 - pad + 1.0).round();
                        cv.fill(cx, r.y0 + 5.0 * scale, cx + line, r.y1 - 5.0 * scale, color::TEXT);
                    }
                    None => _ = p.text(cv, text, r.x1 - pad, base, fs, color::TEXT, HAlign::Right),
                }
                continue;
            }
            let active = self.active(*item, st);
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
    }

    pub fn edited_value(&self) -> Option<(usize, i32)> {
        let (i, buf, fresh) = self.editing.as_ref()?;
        if *fresh {
            return None;
        }
        let v: f32 = buf.trim().replace(',', ".").parse().ok()?;
        (v.is_finite() && v >= 0.0).then(|| (*i, mm(v)))
    }
}
