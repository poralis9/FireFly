use crate::canvas::Canvas;
use crate::widgets::{HAlign, Painter, R, color};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    New,
    Open,
    Save,
    SaveAs,
    Print,
    ExportPdf,
    Quit,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    Find,
    Replace,
    FindNext,
    FindPrev,
    ZoomIn,
    ZoomOut,
    Zoom100,
    ZoomWidth,
    ZoomPage,
    InsertTable,
    InsertPicture,
    InsertShape(firefly_model::ShapeKind),
    DrawingMenu,
    InsertFootnote,
    InsertEquation,
    InsertPageNumCode,
    InsertTotalPagesCode,
    PageBreak,
    ColumnBreak,
    CharFormat,
    ParaFormat,
    Styles,
    PageSetup,
    IndentMore,
    IndentLess,
    ListNumber,
    ListBullet,
    ListOff,
    LevelDown,
    LevelUp,
    Columns(u8),
    ColumnLine,
    Sheet(crate::sheet::SheetKind),
    Caption(crate::ui::CaptionOp),
    WordCount,
    TableRowAbove,
    TableRowBelow,
    TableColLeft,
    TableColRight,
    TableDeleteRow,
    TableDeleteCol,
    TableMerge,
    TableSplit,
    CellBlock,
    TableDelete,
}

#[derive(Clone, Copy, Debug)]
pub enum Entry {
    Item(Act, &'static str, &'static str),
    Sep,
}

const fn item(act: Act, label: &'static str, key: &'static str) -> Entry {
    Entry::Item(act, label, key)
}

pub struct MenuDef {
    pub title: &'static str,
    pub entries: &'static [Entry],
}

pub const MENUS: &[MenuDef] = &[
    MenuDef {
        title: "파일",
        entries: &[
            item(Act::New, "새 문서", "Ctrl+N"),
            item(Act::Open, "열기…", "Ctrl+O"),
            item(Act::Save, "저장", "Ctrl+S"),
            item(Act::SaveAs, "다른 이름으로 저장…", "Ctrl+Shift+S"),
            Entry::Sep,
            item(Act::Print, "인쇄…", "Ctrl+P"),
            item(Act::ExportPdf, "PDF로 내보내기…", ""),
            Entry::Sep,
            item(Act::Quit, "끝내기", "Ctrl+Q"),
        ],
    },
    MenuDef {
        title: "편집",
        entries: &[
            item(Act::Undo, "되돌리기", "Ctrl+Z"),
            item(Act::Redo, "다시 실행", "Ctrl+Y"),
            Entry::Sep,
            item(Act::Cut, "오려 두기", "Ctrl+X"),
            item(Act::Copy, "복사", "Ctrl+C"),
            item(Act::Paste, "붙이기", "Ctrl+V"),
            item(Act::SelectAll, "모두 선택", "Ctrl+A"),
            Entry::Sep,
            item(Act::Find, "찾기", "Ctrl+F"),
            item(Act::Replace, "바꾸기", "Ctrl+H"),
            item(Act::FindNext, "다음 찾기", "F3"),
            item(Act::FindPrev, "이전 찾기", "Shift+F3"),
        ],
    },
    MenuDef {
        title: "보기",
        entries: &[
            item(Act::ZoomIn, "확대", "Ctrl+="),
            item(Act::ZoomOut, "축소", "Ctrl+-"),
            item(Act::Zoom100, "100%", "Ctrl+0"),
            Entry::Sep,
            item(Act::ZoomWidth, "쪽 너비에 맞춤", ""),
            item(Act::ZoomPage, "한 쪽 전체 보기", ""),
        ],
    },
    MenuDef {
        title: "입력",
        entries: &[
            item(Act::InsertTable, "표", "Ctrl+Alt+T"),
            item(Act::InsertPicture, "그림…", "Ctrl+Alt+I"),
            item(Act::InsertFootnote, "각주", "Ctrl+Alt+F"),
            item(Act::InsertEquation, "수식…", "Ctrl+Alt+M"),
            item(Act::InsertPageNumCode, "쪽 번호 (코드)", ""),
            item(Act::InsertTotalPagesCode, "전체 쪽 수 (코드)", ""),
            item(Act::Caption(crate::ui::CaptionOp::Insert), "캡션 (고른 표·그림·도형)", ""),
            Entry::Sep,
            item(Act::InsertShape(firefly_model::ShapeKind::TextBox), "글상자", ""),
            item(Act::InsertShape(firefly_model::ShapeKind::Rect), "도형: 사각형", ""),
            item(Act::InsertShape(firefly_model::ShapeKind::RoundRect), "도형: 둥근 사각형", ""),
            item(Act::InsertShape(firefly_model::ShapeKind::Ellipse), "도형: 타원", ""),
            item(Act::InsertShape(firefly_model::ShapeKind::Line), "도형: 선", ""),
            item(Act::InsertShape(firefly_model::ShapeKind::Arrow), "도형: 화살표", ""),
            Entry::Sep,
            item(Act::PageBreak, "쪽 나누기", "Ctrl+Enter"),
            item(Act::ColumnBreak, "단 나누기", "Ctrl+Shift+Enter"),
        ],
    },
    MenuDef {
        title: "서식",
        entries: &[
            item(Act::CharFormat, "글자 모양…", "Alt+L"),
            item(Act::ParaFormat, "문단 모양…", "Alt+T"),
            item(Act::Styles, "스타일…", "F6"),
            Entry::Sep,
            item(Act::IndentMore, "들여쓰기 늘리기", "Ctrl+Shift+]"),
            item(Act::IndentLess, "들여쓰기 줄이기", "Ctrl+Shift+["),
            Entry::Sep,
            item(Act::ListNumber, "문단 번호", "Ctrl+Shift+7"),
            item(Act::ListBullet, "글머리표", "Ctrl+Shift+8"),
            item(Act::ListOff, "번호·글머리표 없음", ""),
            item(Act::LevelDown, "수준 내리기", "Tab"),
            item(Act::LevelUp, "수준 올리기", "Shift+Tab"),
            item(Act::Sheet(crate::sheet::SheetKind::Numbering), "문단 번호 모양…", ""),
            item(Act::Sheet(crate::sheet::SheetKind::Tabs), "탭 설정…", ""),
            Entry::Sep,
            item(Act::Columns(1), "한 단", ""),
            item(Act::Columns(2), "두 단", ""),
            item(Act::Columns(3), "세 단", ""),
            item(Act::ColumnLine, "단 사이 선", ""),
            item(Act::Sheet(crate::sheet::SheetKind::Columns), "단 설정…", ""),
            Entry::Sep,
            item(Act::DrawingMenu, "도형 모양 (고른 도형)…", ""),
            item(Act::Caption(crate::ui::CaptionOp::Cycle), "캡션 자리 바꾸기 (아래·위·왼쪽·오른쪽)", ""),
            item(Act::Caption(crate::ui::CaptionOp::Remove), "캡션 지우기", ""),
            item(Act::PageSetup, "쪽 설정…", "F7"),
        ],
    },
    MenuDef {
        title: "표",
        entries: &[
            item(Act::TableRowAbove, "위에 줄 넣기", ""),
            item(Act::TableRowBelow, "아래에 줄 넣기", ""),
            item(Act::TableColLeft, "왼쪽에 칸 넣기", ""),
            item(Act::TableColRight, "오른쪽에 칸 넣기", ""),
            Entry::Sep,
            item(Act::TableDeleteRow, "줄 지우기", ""),
            item(Act::TableDeleteCol, "칸 지우기", ""),
            Entry::Sep,
            item(Act::CellBlock, "칸 블록 (Ctrl+화살표: 크기)", "F5"),
            item(Act::TableMerge, "칸 합치기", ""),
            item(Act::TableSplit, "합친 칸 나누기", ""),
            Entry::Sep,
            item(Act::Sheet(crate::sheet::SheetKind::Border), "칸 테두리…", ""),
            Entry::Sep,
            item(Act::TableDelete, "표 지우기", ""),
        ],
    },
    MenuDef { title: "도구", entries: &[item(Act::WordCount, "글자 수 세기", "")] },
];

const BAR_H: f32 = 28.0;

pub fn bar_height(scale: f32) -> f32 {
    (BAR_H * scale).round()
}

#[derive(Clone, Copy, Debug)]
struct Row {
    entry: Entry,
    r: R,
}

struct Laid {
    titles: Vec<R>,
    rows: Vec<Row>,
    frame: Option<R>,
}

#[derive(Default)]
pub struct MenuBar {
    pub open: Option<usize>,
    pub hover_title: Option<usize>,
    pub hover_item: Option<usize>,
}

impl MenuBar {
    fn layout(&self, p: &mut Painter, scale: f32, width: f32) -> Laid {
        let s = |v: f32| (v * scale).round();
        let fs = (13.0 * scale).round();
        let bar_h = bar_height(scale);
        let mut x = s(6.0);
        let mut titles = Vec::new();
        for m in MENUS {
            let w = (p.measure(m.title, fs) + s(22.0)).round();
            titles.push(R::new(x, 0.0, x + w, bar_h));
            x += w;
        }
        let mut rows = Vec::new();
        let mut frame = None;
        if let Some(i) = self.open {
            let def = &MENUS[i];
            let row_h = s(27.0);
            let sep_h = s(9.0);
            let pad = s(14.0);
            let label_w = def
                .entries
                .iter()
                .map(|e| if let Entry::Item(_, l, _) = e { p.measure(l, fs) } else { 0.0 })
                .fold(0.0, f32::max);
            let key_w = def
                .entries
                .iter()
                .map(|e| if let Entry::Item(_, _, k) = e { p.measure(k, fs * 0.9) } else { 0.0 })
                .fold(0.0, f32::max);
            let w = (pad * 2.0 + label_w + s(28.0) + key_w).max(s(200.0)).min(width - titles[i].x0).round();
            let x0 = titles[i].x0.min(width - w).max(0.0);
            let mut y = bar_h + s(2.0);
            let top = y;
            y += s(4.0);
            for e in def.entries {
                let h = if matches!(e, Entry::Sep) { sep_h } else { row_h };
                rows.push(Row { entry: *e, r: R::new(x0, y, x0 + w, y + h) });
                y += h;
            }
            frame = Some(R::new(x0, top, x0 + w, y + s(4.0)));
        }
        Laid { titles, rows, frame }
    }

    pub fn title_at(&self, p: &mut Painter, scale: f32, width: f32, x: f32, y: f32) -> Option<usize> {
        self.layout(p, scale, width).titles.iter().position(|r| r.contains(x, y))
    }

    pub fn item_at(&self, p: &mut Painter, scale: f32, width: f32, x: f32, y: f32) -> Option<(usize, Act)> {
        let l = self.layout(p, scale, width);
        l.rows.iter().enumerate().find_map(|(k, row)| match row.entry {
            Entry::Item(act, ..) if row.r.contains(x, y) => Some((k, act)),
            _ => None,
        })
    }

    pub fn in_dropdown(&self, p: &mut Painter, scale: f32, width: f32, x: f32, y: f32) -> bool {
        self.layout(p, scale, width).frame.is_some_and(|f| f.contains(x, y))
    }

    pub fn step(&self, dir: i32) -> Option<usize> {
        let def = &MENUS[self.open?];
        let n = def.entries.len() as i32;
        let mut k = self.hover_item.map_or(if dir > 0 { -1 } else { n }, |k| k as i32);
        for _ in 0..n {
            k = (k + dir).rem_euclid(n);
            if matches!(def.entries[k as usize], Entry::Item(..)) {
                return Some(k as usize);
            }
        }
        None
    }

    pub fn act_of(&self, entry: usize) -> Option<Act> {
        let def = &MENUS[self.open?];
        match def.entries.get(entry)? {
            Entry::Item(a, ..) => Some(*a),
            Entry::Sep => None,
        }
    }

    pub fn draw(&self, cv: &mut Canvas, p: &mut Painter, scale: f32, width: f32, enabled: &dyn Fn(Act) -> bool) {
        let l = self.layout(p, scale, width);
        let line = scale.max(1.0).round();
        let fs = (13.0 * scale).round();
        let bar_h = bar_height(scale);
        cv.reset_clip();
        cv.fill(0.0, 0.0, width, bar_h, color::BAR);
        cv.fill(0.0, bar_h - line, width, bar_h, color::LINE);
        for (i, r) in l.titles.iter().enumerate() {
            let active = self.open == Some(i);
            let hovered = self.hover_title == Some(i);
            if active {
                cv.fill(r.x0, r.y0 + 3.0 * scale, r.x1, r.y1 - 3.0 * scale, color::ACTIVE);
            } else if hovered {
                cv.fill(r.x0, r.y0 + 3.0 * scale, r.x1, r.y1 - 3.0 * scale, color::HOVER);
            }
            let base = (r.y0 + r.h() * 0.5 + fs * 0.36).round();
            let fg = if active { color::ACTIVE_TEXT } else { color::TEXT };
            p.text(cv, MENUS[i].title, r.cx(), base, fs, fg, HAlign::Center);
        }
        let Some(f) = l.frame else { return };
        cv.fill_alpha(f.x0 + 2.0 * scale, f.y0 + 3.0 * scale, f.x1 + 3.0 * scale, f.y1 + 4.0 * scale, 0, 30);
        cv.fill(f.x0, f.y0, f.x1, f.y1, color::FIELD);
        cv.stroke(f.x0, f.y0, f.x1, f.y1, line, color::POPUP_LINE);
        let pad = 14.0 * scale;
        for (k, row) in l.rows.iter().enumerate() {
            let r = row.r;
            match row.entry {
                Entry::Sep => {
                    let y = (r.y0 + r.h() * 0.5).round();
                    cv.fill(r.x0 + pad * 0.5, y, r.x1 - pad * 0.5, y + line, color::LINE);
                }
                Entry::Item(act, label, key) => {
                    let ok = enabled(act);
                    if self.hover_item == Some(k) && ok {
                        cv.fill(r.x0 + line, r.y0, r.x1 - line, r.y1, color::ROW_HOVER);
                    }
                    let base = (r.y0 + r.h() * 0.5 + fs * 0.36).round();
                    let fg = if ok { color::TEXT } else { color::MUTED };
                    p.text(cv, label, r.x0 + pad, base, fs, fg, HAlign::Left);
                    if !key.is_empty() {
                        p.text(cv, key, r.x1 - pad, base, fs * 0.9, if ok { 0x6B727C } else { color::MUTED }, HAlign::Right);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_menu_has_items_and_no_adjacent_separators() {
        for m in MENUS {
            assert!(m.entries.iter().any(|e| matches!(e, Entry::Item(..))), "{}", m.title);
            assert!(!matches!(m.entries.first(), Some(Entry::Sep)) && !matches!(m.entries.last(), Some(Entry::Sep)));
            for w in m.entries.windows(2) {
                assert!(!(matches!(w[0], Entry::Sep) && matches!(w[1], Entry::Sep)), "{}", m.title);
            }
        }
    }

    #[test]
    fn each_act_appears_once_in_the_menus() {
        let mut seen = Vec::new();
        for m in MENUS {
            for e in m.entries {
                if let Entry::Item(a, ..) = e {
                    assert!(!seen.contains(a), "{a:?}");
                    seen.push(*a);
                }
            }
        }
    }

    #[test]
    fn stepping_skips_separators_and_wraps() {
        let mut bar = MenuBar { open: Some(0), ..Default::default() };
        assert_eq!(bar.step(1), Some(0));
        bar.hover_item = Some(3);
        assert_eq!(bar.step(1), Some(5));
        bar.hover_item = Some(8);
        assert_eq!(bar.step(1), Some(0));
        bar.hover_item = Some(0);
        assert_eq!(bar.step(-1), Some(8));
    }
}
