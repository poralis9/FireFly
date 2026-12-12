use firefly_layout::{FontSystem, shape_label_styled};
use firefly_model::Align;

use crate::canvas::Canvas;
use crate::glyphs::GlyphCache;

pub const UI_FONT: &str = "맑은 고딕";

pub mod color {
    pub const BAR: u32 = 0xF7F8FA;
    pub const LINE: u32 = 0xDADDE2;
    pub const HOVER: u32 = 0xE7EAEE;
    pub const PRESS: u32 = 0xD5DAE1;
    pub const ACTIVE: u32 = 0xDCE6F8;
    pub const ACTIVE_TEXT: u32 = 0x1D4ED8;
    pub const TEXT: u32 = 0x23272E;
    pub const MUTED: u32 = 0x9AA1AB;
    pub const FIELD: u32 = 0xFFFFFF;
    pub const FIELD_LINE: u32 = 0xC9CED6;
    pub const POPUP_LINE: u32 = 0xBFC5CE;
    pub const ROW_HOVER: u32 = 0xE8EEF9;
    pub const PRIMARY: u32 = 0x2F6FEB;
    pub const WHITE: u32 = 0xFFFFFF;
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct R {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl R {
    pub fn new(x0: f32, y0: f32, x1: f32, y1: f32) -> Self {
        R { x0, y0, x1, y1 }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x0 && x < self.x1 && y >= self.y0 && y < self.y1
    }

    pub fn w(&self) -> f32 {
        self.x1 - self.x0
    }

    pub fn h(&self) -> f32 {
        self.y1 - self.y0
    }

    pub fn cx(&self) -> f32 {
        (self.x0 + self.x1) * 0.5
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HAlign {
    Left,
    Center,
    Right,
}

pub struct Painter<'a> {
    pub glyphs: &'a mut GlyphCache,
    pub fonts: &'a mut FontSystem,
}

impl Painter<'_> {
    pub fn measure(&mut self, text: &str, size: f32) -> f32 {
        shape_label_styled(self.fonts, text, UI_FONT, size, false, false).1
    }

    #[allow(clippy::too_many_arguments)]
    pub fn text_styled(
        &mut self,
        cv: &mut Canvas,
        text: &str,
        x: f32,
        baseline: f32,
        size: f32,
        color: u32,
        align: HAlign,
        bold: bool,
        italic: bool,
    ) -> f32 {
        let (gs, w) = shape_label_styled(self.fonts, text, UI_FONT, size, bold, italic);
        let x0 = match align {
            HAlign::Left => x,
            HAlign::Center => (x - w * 0.5).round(),
            HAlign::Right => x - w,
        };
        for g in gs {
            if let Some((ix, img)) = self.glyphs.get(self.fonts, g.font, g.id, size, 1.0, x0 + g.x) {
                let top = (baseline - g.y).round() as i32 + img.top;
                cv.blit_mask(ix + img.left, top, img.w, img.h, &img.alpha, color);
            }
        }
        w
    }

    pub fn text(&mut self, cv: &mut Canvas, text: &str, x: f32, baseline: f32, size: f32, color: u32, a: HAlign) -> f32 {
        self.text_styled(cv, text, x, baseline, size, color, a, false, false)
    }

    pub fn fit(&mut self, text: &str, size: f32, max_w: f32) -> String {
        if self.measure(text, size) <= max_w {
            return text.to_string();
        }
        let mut s: String = text.to_string();
        while !s.is_empty() {
            s.pop();
            let t = format!("{s}…");
            if self.measure(&t, size) <= max_w {
                return t;
            }
        }
        "…".into()
    }
}

fn mid_baseline(r: &R, size: f32) -> f32 {
    (r.y0 + r.h() * 0.5 + size * 0.36).round()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    New,
    Open,
    Save,
    Font,
    Size,
    SizeDown,
    SizeUp,
    Bold,
    Italic,
    Underline,
    Strike,
    Super,
    Sub,
    Color,
    Align(Align),
    Spacing,
    Page,
    Footnote,
    Table,
    Picture,
    Undo,
    Redo,
    More,
    Style,
}

impl Cmd {
    pub fn tip(self) -> &'static str {
        match self {
            Cmd::New => "새 문서 (Ctrl+N)",
            Cmd::Open => "열기 (Ctrl+O)",
            Cmd::Save => "저장 (Ctrl+S) · 다른 이름으로 저장 (Ctrl+Shift+S)",
            Cmd::Font => "글꼴 — 펼친 뒤 이름을 입력하면 찾습니다",
            Cmd::Size => "글자 크기 (pt)",
            Cmd::SizeDown => "글자 작게 (Ctrl+[)",
            Cmd::SizeUp => "글자 크게 (Ctrl+])",
            Cmd::Bold => "진하게 (Ctrl+B)",
            Cmd::Italic => "기울임 (Ctrl+I)",
            Cmd::Underline => "밑줄 (Ctrl+U)",
            Cmd::Strike => "취소선",
            Cmd::Super => "위 첨자",
            Cmd::Sub => "아래 첨자",
            Cmd::Color => "글자 색",
            Cmd::Align(Align::Justify) => "양쪽 정렬 (Ctrl+J)",
            Cmd::Align(Align::Left) => "왼쪽 정렬 (Ctrl+L)",
            Cmd::Align(Align::Center) => "가운데 정렬 (Ctrl+E)",
            Cmd::Align(Align::Right) => "오른쪽 정렬 (Ctrl+R)",
            Cmd::Align(Align::Distribute) => "배분 정렬",
            Cmd::Align(Align::DistributeSpace) => "나눔 정렬",
            Cmd::Spacing => "줄 간격",
            Cmd::Page => "쪽 설정 — 용지·여백, 머리말·꼬리말, 쪽 번호 (머리말 자리를 두 번 눌러도 고칩니다)",
            Cmd::Footnote => "각주 넣기 (Ctrl+Alt+F) — 각주에서 Esc를 누르면 본문으로 돌아갑니다",
            Cmd::Table => "표 (Ctrl+Alt+T) — 칸 수를 골라 넣기. 칸 안에서는 줄·칸 넣기·지우기, 합치기, 선·배경",
            Cmd::Picture => "그림 넣기 (Ctrl+Alt+I) — 그림·도형을 고른 채 누르면 그 메뉴(배치·크기·선·채우기), 손잡이를 끌면 크기 바꾸기",
            Cmd::Undo => "되돌리기 (Ctrl+Z)",
            Cmd::Redo => "다시 실행 (Ctrl+Y)",
            Cmd::More => "더 보기 — 창이 좁아 숨은 단추",
            Cmd::Style => "스타일 (F6)",
        }
    }

    fn opens_popup(self) -> bool {
        matches!(self, Cmd::Font | Cmd::Size | Cmd::Spacing | Cmd::Color | Cmd::Page | Cmd::Table | Cmd::More | Cmd::Picture | Cmd::Style)
    }
}

pub struct FormatState {
    pub font: String,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub sup: bool,
    pub sub: bool,
    pub color: u32,
    pub align: Align,
    pub spacing: Option<i32>,
    pub can_undo: bool,
    pub can_redo: bool,
}

pub struct ToolItem {
    pub cmd: Cmd,
    pub r: R,
}

#[derive(Default)]
pub struct Toolbar {
    pub items: Vec<ToolItem>,
    seps: Vec<f32>,
    pub hover: Option<Cmd>,
    pub pressed: Option<Cmd>,
    pub hidden: Vec<Cmd>,
    pub top: f32,
    laid_scale: f32,
    laid_width: f32,
    laid_top: f32,
}

pub fn toolbar_height(scale: f32) -> f32 {
    (40.0 * scale).round()
}

impl Toolbar {
    pub fn layout(&mut self, p: &mut Painter, scale: f32, width: f32) {
        if self.laid_scale == scale && self.laid_width == width && self.laid_top == self.top && !self.items.is_empty() {
            return;
        }
        self.laid_scale = scale;
        self.laid_width = width;
        self.laid_top = self.top;
        self.items.clear();
        self.seps.clear();
        self.hidden.clear();
        let bar_h = toolbar_height(scale);
        let ih = (28.0 * scale).round();
        let y0 = self.top + ((bar_h - ih) * 0.5).round();
        let font = 13.0 * scale;
        let text_w = |p: &mut Painter, t: &str| (p.measure(t, font) + 20.0 * scale).round() / scale;
        let b = 28.0;
        let groups: Vec<Vec<(Cmd, f32)>> = vec![
            [(Cmd::New, "새 문서"), (Cmd::Open, "열기"), (Cmd::Save, "저장")]
                .iter()
                .map(|&(c, t)| (c, text_w(p, t)))
                .collect(),
            vec![(Cmd::Undo, b), (Cmd::Redo, b)],
            vec![(Cmd::Font, 116.0), (Cmd::Size, 44.0), (Cmd::SizeDown, b), (Cmd::SizeUp, b)],
            vec![
                (Cmd::Bold, b),
                (Cmd::Italic, b),
                (Cmd::Underline, b),
                (Cmd::Strike, b),
                (Cmd::Super, b),
                (Cmd::Sub, b),
                (Cmd::Color, 32.0),
            ],
            vec![
                (Cmd::Align(Align::Justify), b),
                (Cmd::Align(Align::Left), b),
                (Cmd::Align(Align::Center), b),
                (Cmd::Align(Align::Right), b),
                (Cmd::Align(Align::Distribute), b),
                (Cmd::Spacing, 64.0),
            ],
            vec![
                (Cmd::Page, text_w(p, "쪽") + 10.0),
                (Cmd::Footnote, text_w(p, "각주")),
                (Cmd::Table, text_w(p, "표") + 10.0),
                (Cmd::Picture, text_w(p, "그림")),
            ],
        ];
        let mut x = (6.0 * scale).round();
        let gap = (2.0 * scale).round();
        for (gi, g) in groups.iter().enumerate() {
            if gi > 0 {
                x += (5.0 * scale).round();
                self.seps.push(x);
                x += (6.0 * scale).round();
            }
            for &(cmd, w) in g {
                let w = (w * scale).round();
                self.items.push(ToolItem { cmd, r: R::new(x, y0, x + w, y0 + ih) });
                x += w + gap;
            }
        }
        let limit = width - (6.0 * scale).round();
        if self.items.last().is_some_and(|it| it.r.x1 > limit) {
            let more_w = (30.0 * scale).round();
            let cut = limit - more_w - gap;
            let keep = self.items.iter().take_while(|it| it.r.x1 <= cut).count();
            self.hidden = self.items.drain(keep..).map(|it| it.cmd).collect();
            let x = self.items.last().map_or(cut, |it| it.r.x1 + gap);
            self.seps.retain(|&s| s < x);
            self.items.push(ToolItem { cmd: Cmd::More, r: R::new(x, y0, x + more_w, y0 + ih) });
        }
    }

    pub fn anchor(&self, cmd: Cmd) -> Option<R> {
        self.rect(cmd).or_else(|| self.rect(Cmd::More))
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Cmd> {
        self.items.iter().find(|i| i.r.contains(x, y)).map(|i| i.cmd)
    }

    pub fn rect(&self, cmd: Cmd) -> Option<R> {
        self.items.iter().find(|i| i.cmd == cmd).map(|i| i.r)
    }

    pub fn draw(&self, cv: &mut Canvas, p: &mut Painter, st: &FormatState, width: f32, scale: f32, open: Option<Cmd>) {
        let bar_h = toolbar_height(scale);
        let top = self.top;
        cv.fill(0.0, top, width, top + bar_h, color::BAR);
        cv.fill(0.0, top + bar_h - 1.0, width, top + bar_h, color::LINE);
        let line = scale.max(1.0).round();
        for &x in &self.seps {
            let h = 20.0 * scale;
            cv.fill(x, top + ((bar_h - h) * 0.5).round(), x + line, top + ((bar_h + h) * 0.5).round(), color::LINE);
        }
        let fs = (13.0 * scale).round();
        for it in &self.items {
            let r = it.r;
            if r.x1 > width {
                break;
            }
            let field = matches!(it.cmd, Cmd::Font | Cmd::Size | Cmd::Spacing);
            let active = match it.cmd {
                Cmd::Bold => st.bold,
                Cmd::Italic => st.italic,
                Cmd::Underline => st.underline,
                Cmd::Strike => st.strike,
                Cmd::Super => st.sup,
                Cmd::Sub => st.sub,
                Cmd::Align(a) => st.align == a,
                _ => false,
            } || open == Some(it.cmd);
            let enabled = match it.cmd {
                Cmd::Undo => st.can_undo,
                Cmd::Redo => st.can_redo,
                _ => true,
            };
            let hovered = self.hover == Some(it.cmd) && enabled;
            if field {
                cv.fill(r.x0, r.y0, r.x1, r.y1, color::FIELD);
                let edge = if hovered || open == Some(it.cmd) { color::PRIMARY } else { color::FIELD_LINE };
                cv.stroke(r.x0, r.y0, r.x1, r.y1, line, edge);
            } else {
                let bg = if self.pressed == Some(it.cmd) && hovered {
                    Some(color::PRESS)
                } else if active {
                    Some(color::ACTIVE)
                } else if hovered {
                    Some(color::HOVER)
                } else {
                    None
                };
                if let Some(bg) = bg {
                    cv.fill(r.x0, r.y0, r.x1, r.y1, bg);
                }
            }
            let fg = if !enabled {
                color::MUTED
            } else if active && !field {
                color::ACTIVE_TEXT
            } else {
                color::TEXT
            };
            let base = mid_baseline(&r, fs);
            let cx = r.cx();
            match it.cmd {
                Cmd::New => _ = p.text(cv, "새 문서", cx, base, fs, fg, HAlign::Center),
                Cmd::Open => _ = p.text(cv, "열기", cx, base, fs, fg, HAlign::Center),
                Cmd::Save => _ = p.text(cv, "저장", cx, base, fs, fg, HAlign::Center),
                Cmd::Font | Cmd::Size | Cmd::Spacing => {
                    let label = match it.cmd {
                        Cmd::Font => st.font.clone(),
                        Cmd::Size => fmt_size(st.size),
                        _ => st.spacing.map_or_else(|| "고정".to_string(), |v| format!("{v}%")),
                    };
                    let pad = 8.0 * scale;
                    let arrow_w = 14.0 * scale;
                    let shown = p.fit(&label, fs, r.w() - pad - arrow_w - 4.0 * scale);
                    p.text(cv, &shown, r.x0 + pad, base, fs, fg, HAlign::Left);
                    draw_caret_down(cv, r.x1 - arrow_w * 0.5 - 4.0 * scale, r.y0 + r.h() * 0.5, scale, color::MUTED);
                }
                Cmd::SizeDown | Cmd::SizeUp => {
                    let up = it.cmd == Cmd::SizeUp;
                    let s = if up { 15.0 } else { 11.0 } * scale;
                    p.text(cv, "가", cx - 2.0 * scale, base, s.round(), fg, HAlign::Center);
                    let mark = if up { "+" } else { "−" };
                    let ms = (10.0 * scale).round();
                    p.text(cv, mark, r.x1 - 6.0 * scale, r.y0 + 12.0 * scale, ms, fg, HAlign::Center);
                }
                Cmd::Bold => _ = p.text_styled(cv, "가", cx, base, fs + scale, fg, HAlign::Center, true, false),
                Cmd::Italic => _ = p.text_styled(cv, "가", cx, base, fs + scale, fg, HAlign::Center, false, true),
                Cmd::Underline | Cmd::Strike => {
                    let w = p.text(cv, "가", cx, base, fs + scale, fg, HAlign::Center);
                    let y = if it.cmd == Cmd::Underline { base + 2.0 * scale } else { base - fs * 0.33 };
                    cv.fill((cx - w * 0.6).round(), y.round(), (cx + w * 0.6).round(), y.round() + line, fg);
                }
                Cmd::Super | Cmd::Sub => {
                    let w = p.text(cv, "x", cx - 3.0 * scale, base, fs, fg, HAlign::Center);
                    let small = (fs * 0.7).round();
                    let y = if it.cmd == Cmd::Super { base - fs * 0.45 } else { base + fs * 0.2 };
                    p.text(cv, "2", cx - 3.0 * scale + w * 0.5 + 1.0, y.round(), small, fg, HAlign::Left);
                }
                Cmd::Color => {
                    let left = r.x0 + 4.0 * scale;
                    let gx = left + 10.0 * scale;
                    p.text(cv, "가", gx, base - 2.0 * scale, fs, fg, HAlign::Center);
                    let by = r.y1 - 7.0 * scale;
                    cv.fill(gx - 7.0 * scale, by, gx + 7.0 * scale, by + 3.0 * scale, st.color);
                    draw_caret_down(cv, r.x1 - 7.0 * scale, r.y0 + r.h() * 0.5, scale, color::MUTED);
                }
                Cmd::Align(a) => draw_align_icon(cv, &r, a, scale, fg),
                Cmd::Page => {
                    p.text(cv, "쪽", cx - 5.0 * scale, base, fs, fg, HAlign::Center);
                    draw_caret_down(cv, r.x1 - 9.0 * scale, r.y0 + r.h() * 0.5, scale, color::MUTED);
                }
                Cmd::Footnote => _ = p.text(cv, "각주", cx, base, fs, fg, HAlign::Center),
                Cmd::Table => {
                    p.text(cv, "표", cx - 5.0 * scale, base, fs, fg, HAlign::Center);
                    draw_caret_down(cv, r.x1 - 9.0 * scale, r.y0 + r.h() * 0.5, scale, color::MUTED);
                }
                Cmd::Picture => _ = p.text(cv, "그림", cx, base, fs, fg, HAlign::Center),
                Cmd::Undo => _ = p.text(cv, "↶", cx, base + scale, fs + 3.0 * scale, fg, HAlign::Center),
                Cmd::Redo => _ = p.text(cv, "↷", cx, base + scale, fs + 3.0 * scale, fg, HAlign::Center),
                Cmd::More => _ = p.text(cv, "»", cx, base, fs + 2.0 * scale, fg, HAlign::Center),
                Cmd::Style => {}
            }
        }
    }
}

pub fn fmt_size(pt: f32) -> String {
    if (pt - pt.round()).abs() < 0.05 { format!("{}", pt.round()) } else { format!("{pt:.1}") }
}

fn draw_caret_down(cv: &mut Canvas, cx: f32, cy: f32, scale: f32, color: u32) {
    let h = (3.0 * scale).round().max(2.0);
    for i in 0..h as i32 {
        let half = (h - i as f32).max(0.5);
        let y = (cy - h * 0.5).round() + i as f32;
        cv.fill(cx - half, y, cx + half, y + 1.0, color);
    }
}

fn draw_align_icon(cv: &mut Canvas, r: &R, a: Align, scale: f32, color: u32) {
    let w = 14.0 * scale;
    let t = scale.max(1.0).round();
    let gap = 3.0 * scale;
    let x0 = (r.cx() - w * 0.5).round();
    let y0 = (r.y0 + r.h() * 0.5 - gap * 1.5).round();
    let lens: [f32; 4] = match a {
        Align::Justify => [1.0, 1.0, 1.0, 0.55],
        Align::Distribute | Align::DistributeSpace => [1.0, 1.0, 1.0, 1.0],
        _ => [1.0, 0.6, 0.85, 0.5],
    };
    for (i, l) in lens.iter().enumerate() {
        let lw = (w * l).round();
        let x = match a {
            Align::Center => x0 + ((w - lw) * 0.5).round(),
            Align::Right => x0 + w - lw,
            _ => x0,
        };
        let y = y0 + (i as f32 * gap).round();
        cv.fill(x, y, x + lw, y + t, color);
    }
    if matches!(a, Align::Distribute | Align::DistributeSpace) {
        let y = y0 + (3.0 * gap).round();
        cv.fill(x0 + w * 0.3, y - t, x0 + w * 0.3 + t, y + 2.0 * t, color);
        cv.fill(x0 + w * 0.65, y - t, x0 + w * 0.65 + t, y + 2.0 * t, color);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopupKind {
    Fonts,
    Sizes,
    Spacing,
    Colors,
    TableGrid,
    TableMenu,
    CellColors,
    More,
    PictureMenu,
    Styles,
    DrawingMenu,
    LineColors,
    FillColors,
}

impl PopupKind {
    pub fn for_cmd(cmd: Cmd) -> Option<PopupKind> {
        match cmd {
            Cmd::Font => Some(PopupKind::Fonts),
            Cmd::Size => Some(PopupKind::Sizes),
            Cmd::Spacing => Some(PopupKind::Spacing),
            Cmd::Color => Some(PopupKind::Colors),
            Cmd::Table => Some(PopupKind::TableGrid),
            Cmd::More => Some(PopupKind::More),
            Cmd::Picture => Some(PopupKind::PictureMenu),
            Cmd::Style => Some(PopupKind::Styles),
            _ => None,
        }
    }

    pub fn cmd(self) -> Cmd {
        match self {
            PopupKind::Fonts => Cmd::Font,
            PopupKind::Sizes => Cmd::Size,
            PopupKind::Spacing => Cmd::Spacing,
            PopupKind::Colors => Cmd::Color,
            PopupKind::TableGrid | PopupKind::TableMenu | PopupKind::CellColors => Cmd::Table,
            PopupKind::More => Cmd::More,
            PopupKind::PictureMenu | PopupKind::DrawingMenu | PopupKind::LineColors | PopupKind::FillColors => Cmd::Picture,
            PopupKind::Styles => Cmd::Style,
        }
    }

    pub fn is_palette(self) -> bool {
        matches!(self, PopupKind::Colors | PopupKind::CellColors | PopupKind::LineColors | PopupKind::FillColors)
    }

    pub fn is_grid(self) -> bool {
        self.is_palette() || self == PopupKind::TableGrid
    }

    pub fn grid(self) -> (usize, usize) {
        match self {
            PopupKind::TableGrid => (TABLE_COLS, TABLE_COLS * TABLE_ROWS),
            _ => (COLOR_COLS, PALETTE.len()),
        }
    }
}

pub const TABLE_COLS: usize = 10;
pub const TABLE_ROWS: usize = 8;

pub const SIZES: [f32; 22] =
    [8.0, 9.0, 10.0, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0, 18.0, 20.0, 22.0, 24.0, 26.0, 28.0, 32.0, 36.0, 40.0, 48.0, 54.0, 60.0, 72.0];
pub const SPACINGS: [i32; 10] = [100, 115, 130, 145, 160, 180, 200, 250, 300, 400];
pub const PALETTE: [u32; 40] = [
    0x000000, 0x404040, 0x666666, 0x999999, 0xBFBFBF, 0xD9D9D9, 0xF2F2F2, 0xFFFFFF,
    0xC00000, 0xE03C31, 0xF08A24, 0xF2C200, 0x2E9E4F, 0x1C7FBF, 0x2F4FB0, 0x7030A0,
    0x8C0000, 0xA32B22, 0xB0601A, 0xA88600, 0x1F6E37, 0x135A87, 0x1F357A, 0x4E2170,
    0xF4CCCC, 0xFAD7D3, 0xFCE5CD, 0xFFF2CC, 0xD9EAD3, 0xCFE2F3, 0xD9DEF5, 0xE6D9F2,
    0x2E74B5, 0x5B9BD5, 0x70AD47, 0xFFC000, 0xED7D31, 0xA5A5A5, 0x264478, 0x9E480E,
];

pub struct Popup {
    pub kind: PopupKind,
    pub x: f32,
    pub y: f32,
    pub scroll: usize,
    pub hover: Option<usize>,
    pub filter: String,
    pub preedit: String,
}

pub struct ListView<'a> {
    pub rows: &'a [String],
    pub selected: Option<usize>,
    pub header: Option<String>,
}

pub struct PopupGeom {
    pub frame: R,
    pub rows_top: f32,
    pub row_h: f32,
    pub visible: usize,
    pub cell: f32,
    pub cell_gap: f32,
    pub inset: f32,
}

const COLOR_COLS: usize = 8;

impl Popup {
    pub fn new(kind: PopupKind, x: f32, y: f32) -> Self {
        Popup { kind, x, y, scroll: 0, hover: None, filter: String::new(), preedit: String::new() }
    }

    pub fn geom(&self, rows: usize, has_header: bool, scale: f32, win_h: f32) -> PopupGeom {
        let row_h = (24.0 * scale).round();
        let pad = (4.0 * scale).round();
        if self.kind.is_grid() {
            let table = self.kind == PopupKind::TableGrid;
            let cell = (if table { 18.0 } else { 20.0 } * scale).round();
            let cell_gap = (if table { 3.0 } else { 4.0 } * scale).round();
            let (cols, n) = self.kind.grid();
            let n_rows = n.div_ceil(cols) as f32;
            let head = if table { row_h } else { 0.0 };
            let w = cols as f32 * (cell + cell_gap) - cell_gap + 2.0 * pad * 2.0;
            let h = head + n_rows * (cell + cell_gap) - cell_gap + 2.0 * pad * 2.0;
            let frame = R::new(self.x, self.y, self.x + w, self.y + h);
            let rows_top = frame.y0 + pad * 2.0 + head;
            return PopupGeom { frame, rows_top, row_h, visible: 0, cell, cell_gap, inset: pad * 2.0 };
        }
        let width = match self.kind {
            PopupKind::Fonts => 260.0,
            PopupKind::Sizes => 80.0,
            PopupKind::TableMenu => 200.0,
            PopupKind::More => 220.0,
            PopupKind::PictureMenu => 210.0,
            PopupKind::DrawingMenu => 210.0,
            PopupKind::Styles => 200.0,
            _ => 90.0,
        } * scale;
        let max_rows = match self.kind {
            PopupKind::Fonts => 16,
            PopupKind::DrawingMenu => 19,
            _ => 14,
        };
        let header_h = if has_header { row_h + pad } else { 0.0 };
        let fit = (((win_h - self.y - header_h - 2.0 * pad) / row_h).floor().max(3.0)) as usize;
        let visible = rows.min(max_rows).min(fit).max(1);
        let h = header_h + visible as f32 * row_h + 2.0 * pad;
        let frame = R::new(self.x, self.y, self.x + width.round(), self.y + h);
        PopupGeom { frame, rows_top: frame.y0 + pad + header_h, row_h, visible, cell: 0.0, cell_gap: 0.0, inset: pad }
    }

    pub fn item_at(&self, g: &PopupGeom, x: f32, y: f32, rows: usize) -> Option<usize> {
        if !g.frame.contains(x, y) {
            return None;
        }
        if self.kind.is_grid() {
            let (cols, n) = self.kind.grid();
            let step = g.cell + g.cell_gap;
            let cx = ((x - g.frame.x0 - g.inset) / step).floor();
            let cy = ((y - g.rows_top) / step).floor();
            if cx < 0.0 || cy < 0.0 || cx as usize >= cols {
                return None;
            }
            let i = cy as usize * cols + cx as usize;
            return (i < n).then_some(i);
        }
        if y < g.rows_top {
            return None;
        }
        let k = ((y - g.rows_top) / g.row_h) as usize;
        (k < g.visible && self.scroll + k < rows).then_some(self.scroll + k)
    }

    pub fn scroll_by(&mut self, lines: i32, rows: usize, visible: usize) {
        let max = rows.saturating_sub(visible) as i32;
        self.scroll = (self.scroll as i32 + lines).clamp(0, max) as usize;
    }

    pub fn draw(&self, cv: &mut Canvas, p: &mut Painter, view: &ListView, current_color: u32, scale: f32, win_h: f32) {
        let g = self.geom(view.rows.len(), view.header.is_some(), scale, win_h);
        let f = g.frame;
        let line = scale.max(1.0).round();
        cv.fill_alpha(f.x0 + 2.0 * scale, f.y0 + 3.0 * scale, f.x1 + 3.0 * scale, f.y1 + 4.0 * scale, 0, 30);
        cv.fill(f.x0, f.y0, f.x1, f.y1, color::FIELD);
        cv.stroke(f.x0, f.y0, f.x1, f.y1, line, color::POPUP_LINE);
        let fs = (13.0 * scale).round();
        if self.kind == PopupKind::TableGrid {
            let pad = g.inset;
            let step = g.cell + g.cell_gap;
            let (rows, cols) = self.hover.map_or((0, 0), |i| (i / TABLE_COLS + 1, i % TABLE_COLS + 1));
            let head = R::new(f.x0 + pad, f.y0 + pad * 0.5, f.x1 - pad, g.rows_top - 2.0 * scale);
            let label = if rows > 0 { format!("{rows} × {cols} 표 넣기") } else { "줄 × 칸을 고르세요".to_string() };
            p.text(cv, &label, head.x0, mid_baseline(&head, fs), fs, if rows > 0 { color::TEXT } else { color::MUTED }, HAlign::Left);
            for i in 0..TABLE_COLS * TABLE_ROWS {
                let (r, c) = (i / TABLE_COLS, i % TABLE_COLS);
                let x = f.x0 + pad + c as f32 * step;
                let y = g.rows_top + r as f32 * step;
                let on = r < rows && c < cols;
                cv.fill(x, y, x + g.cell, y + g.cell, if on { color::ACTIVE } else { color::FIELD });
                cv.stroke(x, y, x + g.cell, y + g.cell, line, if on { color::PRIMARY } else { color::FIELD_LINE });
            }
            return;
        }
        if self.kind.is_palette() {
            let pad = g.inset;
            let step = g.cell + g.cell_gap;
            for (i, &c) in PALETTE.iter().enumerate() {
                let x = f.x0 + pad + (i % COLOR_COLS) as f32 * step;
                let y = g.rows_top + (i / COLOR_COLS) as f32 * step;
                cv.fill(x, y, x + g.cell, y + g.cell, c);
                let edge = if self.hover == Some(i) || c == current_color { color::PRIMARY } else { color::FIELD_LINE };
                let t = if self.hover == Some(i) || c == current_color { 2.0 * line } else { line };
                cv.stroke(x, y, x + g.cell, y + g.cell, t, edge);
            }
            return;
        }
        let pad = (8.0 * scale).round();
        if let Some(h) = &view.header {
            let r = R::new(f.x0 + 4.0 * scale, f.y0 + 4.0 * scale, f.x1 - 4.0 * scale, g.rows_top - 4.0 * scale);
            cv.fill(r.x0, r.y0, r.x1, r.y1, 0xF3F5F8);
            let muted = self.filter.is_empty() && self.preedit.is_empty();
            p.text(cv, h, r.x0 + pad * 0.5, mid_baseline(&r, fs), fs, if muted { color::MUTED } else { color::TEXT }, HAlign::Left);
        }
        cv.set_clip(f.x0 as i32, g.rows_top as i32, f.x1 as i32, (g.rows_top + g.visible as f32 * g.row_h) as i32);
        for k in 0..g.visible {
            let i = self.scroll + k;
            let Some(text) = view.rows.get(i) else { break };
            let r = R::new(f.x0 + line, g.rows_top + k as f32 * g.row_h, f.x1 - line, g.rows_top + (k + 1) as f32 * g.row_h);
            if self.hover == Some(i) {
                cv.fill(r.x0, r.y0, r.x1, r.y1, color::ROW_HOVER);
            }
            let sel = view.selected == Some(i);
            let fg = if sel { color::ACTIVE_TEXT } else { color::TEXT };
            let shown = p.fit(text, fs, r.w() - 2.0 * pad);
            p.text_styled(cv, &shown, r.x0 + pad, mid_baseline(&r, fs), fs, fg, HAlign::Left, sel, false);
        }
        cv.reset_clip();
        if view.rows.len() > g.visible {
            let track = g.visible as f32 * g.row_h;
            let th = (track * g.visible as f32 / view.rows.len() as f32).max(12.0 * scale);
            let ty = g.rows_top + (track - th) * self.scroll as f32 / (view.rows.len() - g.visible) as f32;
            cv.fill(f.x1 - 5.0 * scale, ty, f.x1 - 2.0 * scale, ty + th, 0xC4C9D0);
        }
    }
}

pub struct Dialog {
    pub message: String,
    pub detail: String,
    pub buttons: Vec<&'static str>,
    pub hover: Option<usize>,
}

impl Dialog {
    fn geom(&self, p: &mut Painter, w: f32, h: f32, scale: f32) -> (R, Vec<R>) {
        let pw = (420.0 * scale).round();
        let ph = (150.0 * scale).round();
        let frame = R::new(((w - pw) * 0.5).round(), ((h - ph) * 0.4).round(), 0.0, 0.0);
        let frame = R::new(frame.x0, frame.y0, frame.x0 + pw, frame.y0 + ph);
        let bh = (30.0 * scale).round();
        let gap = (8.0 * scale).round();
        let fs = (13.0 * scale).round();
        let mut x = frame.x1 - (16.0 * scale).round();
        let y1 = frame.y1 - (16.0 * scale).round();
        let mut rects: Vec<R> = Vec::new();
        for b in self.buttons.iter().rev() {
            let bw = (p.measure(b, fs) + 28.0 * scale).round().max(72.0 * scale);
            rects.push(R::new(x - bw, y1 - bh, x, y1));
            x -= bw + gap;
        }
        rects.reverse();
        (frame, rects)
    }

    pub fn button_at(&self, p: &mut Painter, w: f32, h: f32, scale: f32, x: f32, y: f32) -> Option<usize> {
        self.geom(p, w, h, scale).1.iter().position(|r| r.contains(x, y))
    }

    pub fn draw(&self, cv: &mut Canvas, p: &mut Painter, w: f32, h: f32, scale: f32) {
        cv.reset_clip();
        cv.fill_alpha(0.0, 0.0, w, h, 0x000000, 70);
        let (f, buttons) = self.geom(p, w, h, scale);
        let line = scale.max(1.0).round();
        cv.fill_alpha(f.x0 + 3.0 * scale, f.y0 + 4.0 * scale, f.x1 + 4.0 * scale, f.y1 + 6.0 * scale, 0, 40);
        cv.fill(f.x0, f.y0, f.x1, f.y1, color::FIELD);
        cv.stroke(f.x0, f.y0, f.x1, f.y1, line, color::POPUP_LINE);
        let pad = (20.0 * scale).round();
        let fs = (14.0 * scale).round();
        p.text_styled(cv, &self.message, f.x0 + pad, f.y0 + pad + fs, fs, color::TEXT, HAlign::Left, true, false);
        let ds = (13.0 * scale).round();
        let detail = p.fit(&self.detail, ds, f.w() - 2.0 * pad);
        p.text(cv, &detail, f.x0 + pad, f.y0 + pad + fs + ds * 1.9, ds, 0x5A616B, HAlign::Left);
        for (i, r) in buttons.iter().enumerate() {
            let primary = i == 0;
            let hovered = self.hover == Some(i);
            let bg = match (primary, hovered) {
                (true, false) => color::PRIMARY,
                (true, true) => 0x245FD6,
                (false, true) => color::HOVER,
                (false, false) => color::FIELD,
            };
            cv.fill(r.x0, r.y0, r.x1, r.y1, bg);
            if !primary {
                cv.stroke(r.x0, r.y0, r.x1, r.y1, line, color::FIELD_LINE);
            }
            let fg = if primary { color::WHITE } else { color::TEXT };
            p.text(cv, self.buttons[i], r.cx(), mid_baseline(r, ds), ds, fg, HAlign::Center);
        }
    }
}

impl Toolbar {
    pub fn is_popup(cmd: Cmd) -> bool {
        cmd.opens_popup()
    }
}
