use crate::{Color, HwpUnit, LineShape, StoryId};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Margins {
    pub left: HwpUnit,
    pub right: HwpUnit,
    pub top: HwpUnit,
    pub bottom: HwpUnit,
}

impl Margins {
    pub const fn all(v: HwpUnit) -> Self {
        Margins { left: v, right: v, top: v, bottom: v }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CellAlign {
    Top,
    #[default]
    Center,
    Bottom,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TableSplit {
    None,
    Rows,
    #[default]
    Cell,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RelTo {
    Paper,
    Page,
    Column,
    #[default]
    Para,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Wrap {
    #[default]
    TopAndBottom,
    Square,
    Behind,
    InFront,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextFlow {
    #[default]
    BothSides,
    LeftOnly,
    RightOnly,
    Largest,
}

impl TextFlow {
    pub fn next(self) -> Self {
        match self {
            TextFlow::BothSides => TextFlow::LeftOnly,
            TextFlow::LeftOnly => TextFlow::RightOnly,
            TextFlow::RightOnly => TextFlow::Largest,
            TextFlow::Largest => TextFlow::BothSides,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TextFlow::BothSides => "양쪽",
            TextFlow::LeftOnly => "왼쪽만",
            TextFlow::RightOnly => "오른쪽만",
            TextFlow::Largest => "넓은 쪽만",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Side {
    #[default]
    Start,
    Center,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Placement {
    pub inline: bool,
    pub wrap: Wrap,
    pub flow: TextFlow,
    pub vert_rel: RelTo,
    pub horz_rel: RelTo,
    pub vert_align: Side,
    pub horz_align: Side,
    pub vert_offset: HwpUnit,
    pub horz_offset: HwpUnit,
    pub flow_with_text: bool,
    pub allow_overlap: bool,
    pub z_order: i32,
}

impl Default for Placement {
    fn default() -> Self {
        Placement {
            inline: true,
            wrap: Wrap::TopAndBottom,
            flow: TextFlow::BothSides,
            vert_rel: RelTo::Para,
            horz_rel: RelTo::Para,
            vert_align: Side::Start,
            horz_align: Side::Start,
            vert_offset: 0,
            horz_offset: 0,
            flow_with_text: true,
            allow_overlap: false,
            z_order: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub row: u16,
    pub col: u16,
    pub row_span: u16,
    pub col_span: u16,
    pub width: HwpUnit,
    pub height: HwpUnit,
    pub margin: Margins,
    pub has_margin: bool,
    pub border_fill: u16,
    pub valign: CellAlign,
    pub header: bool,
    pub story: StoryId,
}

impl Cell {
    pub fn rows(&self) -> std::ops::Range<usize> {
        self.row as usize..(self.row + self.row_span) as usize
    }

    pub fn cols(&self) -> std::ops::Range<usize> {
        self.col as usize..(self.col + self.col_span) as usize
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub rows: u16,
    pub cols: u16,
    pub cells: Vec<Cell>,
    pub spacing: HwpUnit,
    pub border_fill: u16,
    pub in_margin: Margins,
    pub out_margin: Margins,
    pub split: TableSplit,
    pub repeat_header: bool,
    pub place: Placement,
}

const NEW_CELL_HEIGHT: HwpUnit = 141 * 2 + 1000;

impl Table {
    pub fn new(rows: u16, cols: u16, width: HwpUnit, border_fill: u16, mut story: impl FnMut() -> StoryId) -> Self {
        let in_margin = Margins { left: 510, right: 510, top: 141, bottom: 141 };
        let widths = split_evenly(width, cols as usize);
        let mut cells = Vec::with_capacity(rows as usize * cols as usize);
        for r in 0..rows {
            for c in 0..cols {
                cells.push(Cell {
                    row: r,
                    col: c,
                    row_span: 1,
                    col_span: 1,
                    width: widths[c as usize],
                    height: NEW_CELL_HEIGHT,
                    margin: in_margin,
                    has_margin: false,
                    border_fill,
                    valign: CellAlign::Center,
                    header: false,
                    story: story(),
                });
            }
        }
        Table {
            rows,
            cols,
            cells,
            spacing: 0,
            border_fill,
            in_margin,
            out_margin: Margins::all(283),
            split: TableSplit::Cell,
            repeat_header: true,
            place: Placement::default(),
        }
    }

    pub fn cell_margin(&self, c: &Cell) -> Margins {
        if c.has_margin { c.margin } else { self.in_margin }
    }

    pub fn stories(&self) -> impl Iterator<Item = StoryId> + '_ {
        self.cells.iter().map(|c| c.story)
    }

    pub fn cell_of(&self, story: StoryId) -> Option<usize> {
        self.cells.iter().position(|c| c.story == story)
    }

    pub fn sub_table(&self, r0: u16, c0: u16, r1: u16, c1: u16) -> Option<Table> {
        let inside = |c: &Cell| c.row >= r0 && c.row + c.row_span <= r1 + 1 && c.col >= c0 && c.col + c.col_span <= c1 + 1;
        let cells: Vec<Cell> =
            self.cells.iter().filter(|c| inside(c)).map(|c| Cell { row: c.row - r0, col: c.col - c0, ..c.clone() }).collect();
        if cells.is_empty() || r1 < r0 || c1 < c0 {
            return None;
        }
        Some(Table { rows: r1 - r0 + 1, cols: c1 - c0 + 1, cells, ..self.clone() })
    }

    pub fn cell_at(&self, row: usize, col: usize) -> Option<usize> {
        self.cells.iter().position(|c| c.rows().contains(&row) && c.cols().contains(&col))
    }

    pub fn col_bounds(&self) -> Vec<HwpUnit> {
        bounds(self.cols as usize, self.cells.iter().map(|c| (c.col as usize, c.col_span as usize, c.width)))
    }

    pub fn row_bounds(&self) -> Vec<HwpUnit> {
        let n = self.rows as usize;
        let mut h = vec![0; n];
        for c in self.cells.iter().filter(|c| c.row_span == 1 && (c.row as usize) < n) {
            h[c.row as usize] = h[c.row as usize].max(c.height);
        }
        for c in self.cells.iter().filter(|c| c.row_span > 1) {
            let rs = c.rows();
            let end = rs.end.min(n);
            if rs.start >= end {
                continue;
            }
            let sum: HwpUnit = h[rs.start..end].iter().sum();
            if sum < c.height {
                h[end - 1] += c.height - sum;
            }
        }
        let mut out = Vec::with_capacity(n + 1);
        let mut y = 0;
        out.push(0);
        for v in h {
            y += v;
            out.push(y);
        }
        out
    }

    pub fn width(&self) -> HwpUnit {
        *self.col_bounds().last().unwrap_or(&0)
    }

    fn sort_cells(&mut self) {
        self.cells.sort_by_key(|c| (c.row, c.col));
    }

    fn set_col_widths(&mut self, widths: &[HwpUnit]) {
        for c in &mut self.cells {
            c.width = c.cols().map(|i| widths.get(i).copied().unwrap_or(0)).sum();
        }
    }

    pub fn col_widths(&self) -> Vec<HwpUnit> {
        widths_of(&self.col_bounds())
    }

    pub fn with_col_widths(&self, widths: &[HwpUnit]) -> Table {
        let mut t = self.clone();
        t.set_col_widths(widths);
        t
    }

    pub fn move_cell_edge(&self, r0: u16, r1: u16, x: HwpUnit, d: HwpUnit, min: HwpUnit) -> Option<Table> {
        let b = self.col_bounds();
        let span = |c: &Cell| {
            let at = |k: usize| b.get(k.min(b.len().saturating_sub(1))).copied().unwrap_or(0);
            (at(c.col as usize), at((c.col + c.col_span) as usize))
        };
        let (mut lo, mut hi) = (r0, r1);
        loop {
            let mut grown = false;
            for c in &self.cells {
                let (x0, x1) = span(c);
                if (x0 == x || x1 == x) && c.row <= hi && c.row + c.row_span > lo {
                    let last = c.row + c.row_span - 1;
                    grown |= c.row < lo || last > hi;
                    (lo, hi) = (lo.min(c.row), hi.max(last));
                }
            }
            if !grown {
                break;
            }
        }
        let inside = |c: &Cell| c.row >= lo && c.row + c.row_span - 1 <= hi;
        let left: Vec<usize> = (0..self.cells.len()).filter(|&i| inside(&self.cells[i]) && span(&self.cells[i]).1 == x).collect();
        let right: Vec<usize> = (0..self.cells.len()).filter(|&i| inside(&self.cells[i]) && span(&self.cells[i]).0 == x).collect();
        if left.is_empty() || right.is_empty() {
            return None;
        }
        let mut d = d;
        for &i in &left {
            let (x0, x1) = span(&self.cells[i]);
            d = d.max(min.min(x1 - x0) - (x1 - x0));
        }
        for &i in &right {
            let (x0, x1) = span(&self.cells[i]);
            d = d.min((x1 - x0) - min.min(x1 - x0));
        }
        if d == 0 {
            return None;
        }
        let mut iv: Vec<(HwpUnit, HwpUnit)> = self.cells.iter().map(span).collect();
        for &i in &left {
            iv[i].1 += d;
        }
        for &i in &right {
            iv[i].0 += d;
        }
        Some(self.with_intervals(&iv))
    }

    fn with_intervals(&self, iv: &[(HwpUnit, HwpUnit)]) -> Table {
        let mut xs: Vec<HwpUnit> = iv.iter().flat_map(|&(a, b)| [a, b]).collect();
        xs.sort_unstable();
        xs.dedup();
        let idx = |v: HwpUnit| xs.binary_search(&v).unwrap_or(0);
        let mut t = self.clone();
        for (c, &(a, b)) in t.cells.iter_mut().zip(iv) {
            c.col = idx(a) as u16;
            c.col_span = (idx(b).saturating_sub(idx(a))).max(1) as u16;
            c.width = b - a;
        }
        t.cols = xs.len().saturating_sub(1).max(1) as u16;
        t.sort_cells();
        t
    }

    pub fn move_col_bound(&self, k: usize, x: HwpUnit) -> Table {
        let b = self.col_bounds();
        let mut w = widths_of(&b);
        let mut t = self.clone();
        if k == 0 || k >= b.len() {
            return t;
        }
        w[k - 1] = x - b[k - 1];
        if k < w.len() {
            w[k] = b[k + 1] - x;
        }
        t.set_col_widths(&w);
        t
    }

    pub fn set_row_height(&self, r: usize, h: HwpUnit) -> Table {
        let rb = self.row_bounds();
        let mut t = self.clone();
        let Some(old) = rb.get(r + 1).map(|e| e - rb[r]) else { return t };
        for c in &mut t.cells {
            if c.row as usize == r && c.row_span == 1 {
                c.height = h;
            } else if c.rows().end == r + 1 {
                c.height = (c.height + h - old).max(0);
            }
        }
        t
    }

    pub fn insert_row(&self, at: u16, from: u16, mut story: impl FnMut() -> StoryId) -> Table {
        let mut t = self.clone();
        let at = at.min(self.rows);
        let from = from.min(self.rows.saturating_sub(1)) as usize;
        let mut covered = vec![false; self.cols as usize];
        for c in &mut t.cells {
            if c.row >= at {
                c.row += 1;
            } else if c.row + c.row_span > at {
                c.row_span += 1;
                for i in c.cols() {
                    covered[i] = true;
                }
            }
        }
        let mut col = 0;
        while col < self.cols as usize {
            if covered[col] {
                col += 1;
                continue;
            }
            let Some(src) = self.cell_at(from, col).map(|i| &self.cells[i]) else {
                col += 1;
                continue;
            };
            let span = (src.col as usize + src.col_span as usize).saturating_sub(col).max(1);
            let span = (col..col + span).take_while(|&i| i < covered.len() && !covered[i]).count().max(1);
            let height = if src.row_span == 1 { src.height } else { NEW_CELL_HEIGHT };
            t.cells.push(Cell {
                row: at,
                col: col as u16,
                row_span: 1,
                col_span: span as u16,
                height,
                header: false,
                story: story(),
                ..src.clone()
            });
            col += span;
        }
        t.rows += 1;
        t.set_col_widths(&widths_of(&self.col_bounds()));
        t.sort_cells();
        t
    }

    pub fn delete_rows(&self, r0: u16, r1: u16) -> Option<Table> {
        let (r0, r1) = (r0.min(r1), r1.max(r0).min(self.rows.saturating_sub(1)));
        let n = r1 - r0 + 1;
        if n >= self.rows {
            return None;
        }
        let mut t = self.clone();
        t.cells.retain_mut(|c| {
            let (s, e) = (c.row, c.row + c.row_span);
            let cut = e.min(r1 + 1).saturating_sub(s.max(r0));
            if cut >= c.row_span {
                return false;
            }
            c.row_span -= cut;
            if s > r1 {
                c.row -= n;
            } else if s >= r0 {
                c.row = r0;
            }
            true
        });
        t.rows -= n;
        t.sort_cells();
        Some(t)
    }

    pub fn insert_col(&self, at: u16, from: u16, mut story: impl FnMut() -> StoryId) -> Table {
        let mut t = self.clone();
        let at = at.min(self.cols);
        let from = from.min(self.cols.saturating_sub(1)) as usize;
        let mut widths = widths_of(&self.col_bounds());
        let total: HwpUnit = widths.iter().sum();
        widths.insert(at as usize, widths.get(from).copied().unwrap_or(total / self.cols.max(1) as HwpUnit));
        let mut covered = vec![false; self.rows as usize];
        for c in &mut t.cells {
            if c.col >= at {
                c.col += 1;
            } else if c.col + c.col_span > at {
                c.col_span += 1;
                for i in c.rows() {
                    covered[i] = true;
                }
            }
        }
        let mut row = 0;
        while row < self.rows as usize {
            if covered[row] {
                row += 1;
                continue;
            }
            let Some(src) = self.cell_at(row, from).map(|i| &self.cells[i]) else {
                row += 1;
                continue;
            };
            let span = (src.row as usize + src.row_span as usize).saturating_sub(row).max(1);
            let span = (row..row + span).take_while(|&i| i < covered.len() && !covered[i]).count().max(1);
            t.cells.push(Cell {
                row: row as u16,
                col: at,
                row_span: span as u16,
                col_span: 1,
                header: src.header && src.row as usize == row,
                story: story(),
                ..src.clone()
            });
            row += span;
        }
        t.cols += 1;
        t.set_col_widths(&scale_to(&widths, total));
        t.sort_cells();
        t
    }

    pub fn delete_cols(&self, c0: u16, c1: u16) -> Option<Table> {
        let (c0, c1) = (c0.min(c1), c1.max(c0).min(self.cols.saturating_sub(1)));
        let n = c1 - c0 + 1;
        if n >= self.cols {
            return None;
        }
        let mut widths = widths_of(&self.col_bounds());
        let total: HwpUnit = widths.iter().sum();
        widths.drain(c0 as usize..=c1 as usize);
        let mut t = self.clone();
        t.cells.retain_mut(|c| {
            let (s, e) = (c.col, c.col + c.col_span);
            let cut = e.min(c1 + 1).saturating_sub(s.max(c0));
            if cut >= c.col_span {
                return false;
            }
            c.col_span -= cut;
            if s > c1 {
                c.col -= n;
            } else if s >= c0 {
                c.col = c0;
            }
            true
        });
        t.cols -= n;
        t.set_col_widths(&scale_to(&widths, total));
        t.sort_cells();
        Some(t)
    }

    pub fn merge(&self, r0: u16, c0: u16, r1: u16, c1: u16) -> Option<(Table, Vec<StoryId>)> {
        let (r0, r1) = (r0.min(r1), r0.max(r1));
        let (c0, c1) = (c0.min(c1), c0.max(c1));
        let inside = |c: &Cell| c.row >= r0 && c.row + c.row_span <= r1 + 1 && c.col >= c0 && c.col + c.col_span <= c1 + 1;
        let overlaps =
            |c: &Cell| c.row <= r1 && c.row + c.row_span > r0 && c.col <= c1 && c.col + c.col_span > c0;
        if self.cells.iter().any(|c| overlaps(c) && !inside(c)) {
            return None;
        }
        let keep = self.cell_at(r0 as usize, c0 as usize)?;
        if self.cells.iter().filter(|c| inside(c)).count() < 2 {
            return None;
        }
        let rb = self.row_bounds();
        let mut t = self.clone();
        let mut gone = Vec::new();
        t.cells.retain(|c| {
            if !inside(c) || c.story == self.cells[keep].story {
                return true;
            }
            gone.push(c.story);
            false
        });
        let k = t.cell_of(self.cells[keep].story)?;
        let c = &mut t.cells[k];
        c.row_span = r1 - r0 + 1;
        c.col_span = c1 - c0 + 1;
        c.height = rb[r1 as usize + 1] - rb[r0 as usize];
        t.set_col_widths(&widths_of(&self.col_bounds()));
        Some((t, gone))
    }

    pub fn unmerge(&self, cell: usize, mut story: impl FnMut() -> StoryId) -> Table {
        let mut t = self.clone();
        let src = self.cells[cell].clone();
        if src.row_span == 1 && src.col_span == 1 {
            return t;
        }
        let rb = self.row_bounds();
        for r in src.rows() {
            for c in src.cols() {
                let height = rb[r + 1] - rb[r];
                if (r, c) == (src.row as usize, src.col as usize) {
                    let k = &mut t.cells[cell];
                    (k.row_span, k.col_span, k.height) = (1, 1, height);
                } else {
                    t.cells.push(Cell {
                        row: r as u16,
                        col: c as u16,
                        row_span: 1,
                        col_span: 1,
                        height,
                        story: story(),
                        ..src.clone()
                    });
                }
            }
        }
        t.set_col_widths(&widths_of(&self.col_bounds()));
        t.sort_cells();
        t
    }

    pub fn range_edges(&self, r0: u16, c0: u16, r1: u16, c1: u16) -> Vec<(usize, [Option<bool>; 4])> {
        let rows = |c: &Cell| c.row <= r1 && c.row + c.row_span > r0;
        let cols = |c: &Cell| c.col <= c1 && c.col + c.col_span > c0;
        let mut out = Vec::new();
        for (i, c) in self.cells.iter().enumerate() {
            let (last_row, last_col) = (c.row + c.row_span - 1, c.col + c.col_span - 1);
            let sides = if rows(c) && cols(c) {
                [Some(c.col <= c0), Some(last_col >= c1), Some(c.row <= r0), Some(last_row >= r1)]
            } else {
                [
                    (rows(c) && c.col == c1 + 1).then_some(true),
                    (rows(c) && last_col + 1 == c0).then_some(true),
                    (cols(c) && c.row == r1 + 1).then_some(true),
                    (cols(c) && last_row + 1 == r0).then_some(true),
                ]
            };
            if sides.iter().any(Option::is_some) {
                out.push((i, sides));
            }
        }
        out
    }
}

fn split_evenly(total: HwpUnit, n: usize) -> Vec<HwpUnit> {
    let n = n.max(1);
    (0..n).map(|i| total * (i as HwpUnit + 1) / n as HwpUnit - total * i as HwpUnit / n as HwpUnit).collect()
}

fn widths_of(bounds: &[HwpUnit]) -> Vec<HwpUnit> {
    bounds.windows(2).map(|w| w[1] - w[0]).collect()
}

fn scale_to(widths: &[HwpUnit], total: HwpUnit) -> Vec<HwpUnit> {
    let sum: i64 = widths.iter().map(|&w| w as i64).sum();
    if sum <= 0 {
        return split_evenly(total, widths.len());
    }
    let mut acc = 0i64;
    let mut prev = 0;
    widths
        .iter()
        .map(|&w| {
            acc += w as i64;
            let x = (acc * total as i64 / sum) as HwpUnit;
            let v = x - prev;
            prev = x;
            v
        })
        .collect()
}

pub fn bounds(n: usize, spans: impl Iterator<Item = (usize, usize, HwpUnit)> + Clone) -> Vec<HwpUnit> {
    let mut b: Vec<Option<HwpUnit>> = vec![None; n + 1];
    b[0] = Some(0);
    loop {
        let mut changed = false;
        for (s, k, w) in spans.clone() {
            let e = s + k;
            if e > n || k == 0 {
                continue;
            }
            match (b[s], b[e]) {
                (Some(x), None) => {
                    b[e] = Some(x + w);
                    changed = true;
                }
                (None, Some(x)) => {
                    b[s] = Some(x - w);
                    changed = true;
                }
                _ => {}
            }
        }
        if !changed {
            break;
        }
    }
    let mut out = Vec::with_capacity(n + 1);
    let mut last = 0;
    for (i, v) in b.iter().enumerate() {
        let x = match v {
            Some(x) => *x,
            None => {
                let next = b[i..].iter().position(Option::is_some).map(|j| (j, b[i + j].unwrap()));
                match next {
                    Some((j, x)) => last + (x - last) / (j as HwpUnit + 1),
                    None => last + 1000,
                }
            }
        };
        let x = x.max(last);
        out.push(x);
        last = x;
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Border {
    pub shape: Option<LineShape>,
    pub width: HwpUnit,
    pub color: Color,
}

impl Border {
    pub const NONE: Border = Border { shape: None, width: 34, color: Color::BLACK };

    pub const fn solid(width: HwpUnit) -> Border {
        Border { shape: Some(LineShape::Solid), width, color: Color::BLACK }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BorderFill {
    pub left: Border,
    pub right: Border,
    pub top: Border,
    pub bottom: Border,
    pub fill: Option<Color>,
}

impl BorderFill {
    pub const EMPTY: BorderFill =
        BorderFill { left: Border::NONE, right: Border::NONE, top: Border::NONE, bottom: Border::NONE, fill: None };

    pub const fn grid() -> BorderFill {
        let b = Border::solid(34);
        BorderFill { left: b, right: b, top: b, bottom: b, fill: None }
    }

    pub fn side_mut(&mut self, k: usize) -> &mut Border {
        match k {
            0 => &mut self.left,
            1 => &mut self.right,
            2 => &mut self.top,
            _ => &mut self.bottom,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(rows: u16, cols: u16) -> Table {
        let mut n = 0;
        Table::new(rows, cols, 30000, 1, || {
            n += 1;
            StoryId(n)
        })
    }

    fn ids() -> impl FnMut() -> StoryId {
        let mut n = 100;
        move || {
            n += 1;
            StoryId(n)
        }
    }

    #[test]
    fn bounds_from_cells_with_spans() {
        let b = bounds(3, [(0, 3, 9000), (0, 1, 2000), (1, 1, 3000), (2, 1, 4000)].into_iter());
        assert_eq!(b, vec![0, 2000, 5000, 9000]);
        let b = bounds(3, [(0, 1, 2000), (1, 2, 7000), (0, 2, 5000)].into_iter());
        assert_eq!(b, vec![0, 2000, 5000, 9000]);
    }

    #[test]
    fn rows_and_cols_insert_and_delete() {
        let t = table(2, 3);
        assert_eq!(t.col_bounds(), vec![0, 10000, 20000, 30000]);
        let t2 = t.insert_row(1, 0, ids());
        assert_eq!((t2.rows, t2.cells.len()), (3, 9));
        assert!(t2.cells.windows(2).all(|w| (w[0].row, w[0].col) < (w[1].row, w[1].col)));
        let t3 = t2.insert_col(3, 2, ids());
        assert_eq!((t3.cols, t3.cells.len()), (4, 12));
        assert_eq!(t3.width(), 30000);
        let t4 = t3.delete_cols(0, 1).unwrap().delete_rows(2, 2).unwrap();
        assert_eq!((t4.rows, t4.cols, t4.cells.len()), (2, 2, 4));
        assert_eq!(t4.width(), 30000);
        assert!(t4.delete_rows(0, 1).is_none());
    }

    #[test]
    fn border_moves_keep_table_width() {
        let t = table(2, 3);
        let m = t.move_col_bound(1, 4000);
        assert_eq!(m.col_bounds(), vec![0, 4000, 20000, 30000]);
        assert_eq!(m.cells[0].width, 4000);
        let e = t.move_col_bound(3, 35000);
        assert_eq!(e.width(), 35000);
        let h = t.set_row_height(1, 5000);
        assert_eq!(h.row_bounds(), vec![0, NEW_CELL_HEIGHT, NEW_CELL_HEIGHT + 5000]);
    }

    #[test]
    fn merge_then_unmerge() {
        let t = table(3, 3);
        let (m, gone) = t.merge(0, 0, 1, 1).unwrap();
        assert_eq!(gone.len(), 3);
        assert_eq!(m.cells.len(), 6);
        let c = &m.cells[m.cell_at(1, 1).unwrap()];
        assert_eq!((c.row, c.col, c.row_span, c.col_span), (0, 0, 2, 2));
        assert_eq!(c.width, 20000);
        assert!(m.merge(1, 1, 2, 2).is_none());
        let r = m.insert_row(1, 0, ids());
        assert_eq!(r.cells[r.cell_at(0, 0).unwrap()].row_span, 3);
        let d = r.delete_rows(0, 0).unwrap();
        let c = &d.cells[d.cell_at(0, 0).unwrap()];
        assert_eq!((c.row, c.row_span), (0, 2));
        let u = m.unmerge(m.cell_at(0, 0).unwrap(), ids());
        assert_eq!(u.cells.len(), 9);
        assert_eq!(u.col_bounds(), t.col_bounds());
    }

    #[test]
    fn range_edges_cover_inner_outer_and_neighbours() {
        let t = table(3, 3);
        let at = |r, c| t.cell_at(r, c).unwrap();
        let e: std::collections::HashMap<usize, [Option<bool>; 4]> = t.range_edges(1, 1, 1, 2).into_iter().collect();
        assert_eq!(e[&at(1, 1)], [Some(true), Some(false), Some(true), Some(true)]);
        assert_eq!(e[&at(1, 2)], [Some(false), Some(true), Some(true), Some(true)]);
        assert_eq!(e[&at(1, 0)], [None, Some(true), None, None]);
        assert_eq!(e[&at(0, 2)], [None, None, None, Some(true)]);
        assert_eq!(e[&at(2, 1)], [None, None, Some(true), None]);
        assert!(!e.contains_key(&at(0, 0)));
        assert_eq!(e.len(), 7);
    }
}
