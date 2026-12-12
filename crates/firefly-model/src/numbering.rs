use std::collections::HashMap;

use crate::{Align, Document, HeadingKind, HwpUnit, NumFormat, ObjectKind, ParaId, Paragraph};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadGap {
    Percent(i32),
    Unit(HwpUnit),
}

impl Default for HeadGap {
    fn default() -> Self {
        HeadGap::Percent(50)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ParaHead {
    pub start: u32,
    pub align: Align,
    pub inst_width: bool,
    pub auto_indent: bool,
    pub width_adjust: HwpUnit,
    pub gap: HeadGap,
    pub format: NumFormat,
    pub char_shape: Option<u16>,
    pub checkable: bool,
    pub text: String,
}

impl ParaHead {
    pub fn new(format: NumFormat, text: &str) -> ParaHead {
        ParaHead {
            start: 1,
            align: Align::Left,
            inst_width: true,
            auto_indent: true,
            width_adjust: 0,
            gap: HeadGap::default(),
            format,
            char_shape: None,
            checkable: false,
            text: text.to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Numbering {
    pub start: u32,
    pub levels: Vec<ParaHead>,
}

impl Numbering {
    pub fn outline() -> Numbering {
        use NumFormat::*;
        let defs: [(NumFormat, &str, bool); 10] = [
            (Digit, "^1.", false),
            (HangulSyllable, "^2.", false),
            (Digit, "^3)", false),
            (HangulSyllable, "^4)", false),
            (Digit, "(^5)", false),
            (HangulSyllable, "(^6)", false),
            (CircledDigit, "^7", true),
            (Digit, "", false),
            (Digit, "", false),
            (Digit, "", false),
        ];
        let levels = defs
            .iter()
            .map(|&(f, t, checkable)| ParaHead { checkable, ..ParaHead::new(f, t) })
            .collect();
        Numbering { start: 0, levels }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bullet {
    pub head: ParaHead,
    pub checked: Option<char>,
}

pub fn bullet_char(c: char) -> char {
    match c as u32 {
        0xF09E | 0xF0B7 | 0xF06C => '●',
        0xF0A7 | 0xF06E => '■',
        0xF0A8 | 0xF071 => '□',
        0xF0D8 | 0xF0E0 => '➢',
        0xF0FC | 0xF0FB => '✔',
        0xF076 | 0xF075 => '◆',
        0xF0A4 => '◦',
        0xF09F | 0xF0A0 => '○',
        0xF0E8 => '➔',
        0xF02D | 0xF0AD => '-',
        0xE000..=0xF8FF => '●',
        _ => c,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HeadLabel {
    pub text: String,
    pub head: ParaHead,
}

const MAX_LEVELS: usize = 10;

#[derive(Default)]
struct Counters {
    cur: HashMap<u16, [Option<u32>; MAX_LEVELS]>,
}

impl Counters {
    fn bump(&mut self, id: u16, def: &Numbering, level: usize) -> String {
        let cur = self.cur.entry(id).or_insert([None; MAX_LEVELS]);
        for slot in cur.iter_mut().skip(level + 1) {
            *slot = None;
        }
        let start = def.levels[level].start;
        cur[level] = Some(cur[level].map_or(start, |n| n.saturating_add(1)));
        let head = &def.levels[level];
        let mut out = String::new();
        let mut chars = head.text.chars().peekable();
        while let Some(c) = chars.next() {
            let digit = (c == '^').then(|| chars.peek().and_then(|d| d.to_digit(10))).flatten();
            match digit {
                Some(d) if (1..=MAX_LEVELS as u32).contains(&d) => {
                    chars.next();
                    let k = d as usize - 1;
                    let (n, fmt) = match def.levels.get(k) {
                        Some(h) => (cur[k.min(MAX_LEVELS - 1)].unwrap_or(h.start), h.format),
                        None => (cur[k.min(MAX_LEVELS - 1)].unwrap_or(1), NumFormat::Digit),
                    };
                    out.push_str(&fmt.format(n, None));
                }
                _ => out.push(c),
            }
        }
        out
    }
}

impl Document {
    pub fn numbering(&self, id: u16) -> Option<&Numbering> {
        (id as usize).checked_sub(1).and_then(|i| self.numberings.get(i))
    }

    pub fn bullet(&self, id: u16) -> Option<&Bullet> {
        (id as usize).checked_sub(1).and_then(|i| self.bullets.get(i))
    }

    pub fn head_labels(&self) -> HashMap<ParaId, HeadLabel> {
        let mut out = HashMap::new();
        if !self.para_shapes.iter().any(|p| p.heading.kind != HeadingKind::None) {
            return out;
        }
        let mut counters = Counters::default();
        for sec in &self.sections {
            self.label_paras(&sec.paras, &mut counters, &mut out, 0);
        }
        out
    }

    fn label_paras(&self, paras: &[Paragraph], counters: &mut Counters, out: &mut HashMap<ParaId, HeadLabel>, depth: usize) {
        for p in paras {
            if let Some(label) = self.head_label_of(p, counters) {
                out.insert(p.id(), label);
            }
            if depth >= 8 {
                continue;
            }
            for o in p.objects() {
                let Some(t) = o.table.as_deref() else { continue };
                if !matches!(o.kind, ObjectKind::Table) {
                    continue;
                }
                for c in t.cells.iter().filter(|c| (c.story.0 as usize) < self.stories.len()) {
                    self.label_paras(&self.story(c.story).paras, counters, out, depth + 1);
                }
            }
        }
    }

    fn head_label_of(&self, p: &Paragraph, counters: &mut Counters) -> Option<HeadLabel> {
        let ps = self.para_shape(p.para_shape);
        let h = ps.heading;
        let level = (h.level as usize).min(MAX_LEVELS - 1);
        match h.kind {
            HeadingKind::None => None,
            HeadingKind::Outline | HeadingKind::Number => {
                let id = if h.kind == HeadingKind::Outline { self.outline.max(1) } else { h.id };
                let def = self.numbering(id)?;
                let level = level.min(def.levels.len().checked_sub(1)?);
                let key = if h.kind == HeadingKind::Outline { 0 } else { id };
                let text = counters.bump(key, def, level);
                (!def.levels[level].text.is_empty()).then(|| HeadLabel { text, head: def.levels[level].clone() })
            }
            HeadingKind::Bullet => {
                let b = self.bullet(h.id)?;
                let ch = b.head.text.chars().next().map(bullet_char)?;
                Some(HeadLabel { text: ch.to_string(), head: b.head.clone() })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Heading, ParaShape};

    fn doc_with(kinds: &[(HeadingKind, u16, u8)]) -> Document {
        let mut doc = Document::new();
        let mut paras = Vec::new();
        for &(kind, id, level) in kinds {
            let ps = doc.intern_para_shape(ParaShape { heading: Heading { kind, id, level }, ..ParaShape::default() });
            paras.push(Paragraph::from_text("가", 0, ps, 0));
        }
        doc.sections[0].paras = paras;
        doc
    }

    fn labels(doc: &Document) -> Vec<String> {
        let map = doc.head_labels();
        doc.sections[0].paras.iter().map(|p| map.get(&p.id()).map(|l| l.text.clone()).unwrap_or_default()).collect()
    }

    #[test]
    fn outline_numbers_follow_levels_and_reset_below() {
        use HeadingKind::Outline as O;
        let doc = doc_with(&[(O, 0, 0), (O, 0, 1), (O, 0, 1), (O, 0, 2), (O, 0, 0), (O, 0, 1), (O, 0, 6)]);
        assert_eq!(labels(&doc), ["1.", "가.", "나.", "1)", "2.", "가.", "①"]);
    }

    #[test]
    fn plain_paragraphs_in_between_do_not_restart_the_count() {
        use HeadingKind::{None as N, Number};
        let doc = doc_with(&[(Number, 1, 0), (N, 0, 0), (Number, 1, 0)]);
        assert_eq!(labels(&doc), ["1.", "", "2."]);
    }

    #[test]
    fn a_new_numbering_definition_starts_over() {
        use HeadingKind::Number;
        let mut doc = doc_with(&[(Number, 1, 0), (Number, 1, 0), (Number, 2, 0)]);
        let mut second = Numbering::outline();
        second.levels[0].start = 5;
        doc.numberings.push(second);
        assert_eq!(labels(&doc), ["1.", "2.", "5."]);
    }

    #[test]
    fn deeper_level_labels_can_quote_upper_levels() {
        use HeadingKind::Outline as O;
        let mut doc = doc_with(&[(O, 0, 0), (O, 0, 0), (O, 0, 1)]);
        doc.numberings[0].levels[1].text = "^1-^2".into();
        doc.numberings[0].levels[1].format = NumFormat::Digit;
        assert_eq!(labels(&doc), ["1.", "2.", "2-1"]);
    }

    #[test]
    fn bullets_use_the_bullet_character_and_map_private_use_glyphs() {
        use HeadingKind::Bullet as B;
        let mut doc = doc_with(&[(B, 1, 0), (B, 2, 0), (B, 9, 0)]);
        doc.bullets.push(Bullet { head: ParaHead::new(NumFormat::Symbol, "◦"), checked: None });
        doc.bullets.push(Bullet { head: ParaHead::new(NumFormat::Symbol, "\u{F0A7}"), checked: None });
        assert_eq!(labels(&doc), ["◦", "■", ""]);
    }

    #[test]
    fn missing_definitions_show_nothing() {
        use HeadingKind::Number;
        let doc = doc_with(&[(Number, 7, 0)]);
        assert_eq!(labels(&doc), [""]);
    }
}
