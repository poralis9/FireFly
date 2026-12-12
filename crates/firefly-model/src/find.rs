use crate::{Editor, LINE_BREAK, OBJECT_CHAR, Paragraph, Pos, Selection, StoryId};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FindOpts {
    pub case: bool,
}

pub type Found = (Pos, Pos);

fn same_char(a: char, b: char, case: bool) -> bool {
    a == b || (!case && a.to_lowercase().eq(b.to_lowercase()))
}

fn find_in_text(text: &str, query: &[char], case: bool) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    if query.is_empty() {
        return out;
    }
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut i = 0;
    while i + query.len() <= chars.len() {
        if query.iter().enumerate().all(|(k, &q)| same_char(chars[i + k].1, q, case)) {
            let end = chars.get(i + query.len()).map_or(text.len(), |c| c.0);
            out.push((chars[i].0, end));
            i += query.len();
        } else {
            i += 1;
        }
    }
    out
}

fn clean_query(query: &str) -> Vec<char> {
    query
        .chars()
        .filter(|&c| c != OBJECT_CHAR && c != '\r' && (c == '\t' || c == '\n' || !c.is_control()))
        .map(|c| if c == '\n' { LINE_BREAK } else { c })
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextCount {
    pub chars: usize,
    pub chars_no_space: usize,
    pub words: usize,
    pub paragraphs: usize,
}

impl Editor {
    pub fn count_text(&self) -> TextCount {
        let mut c = TextCount::default();
        for sec in &self.doc.sections {
            for p in &sec.paras {
                self.count_para(p, &mut c, 0);
            }
        }
        c
    }

    fn count_para(&self, p: &Paragraph, c: &mut TextCount, depth: u32) {
        c.paragraphs += 1;
        for ch in p.text().chars() {
            if ch == OBJECT_CHAR || ch == LINE_BREAK {
                continue;
            }
            c.chars += 1;
            if !ch.is_whitespace() {
                c.chars_no_space += 1;
            }
        }
        c.words += p.text().split(|ch: char| ch.is_whitespace() || ch == OBJECT_CHAR).filter(|w| !w.is_empty()).count();
        if depth < 16 {
            for (_, o) in p.objects_with_offsets() {
                for id in o.stories() {
                    if let Some(st) = self.doc.stories.get(id.0 as usize) {
                        for q in &st.paras {
                            self.count_para(q, c, depth + 1);
                        }
                    }
                }
            }
        }
    }

    pub fn find_all(&self, query: &str, opts: FindOpts) -> Vec<Found> {
        let q = clean_query(query);
        let mut out = Vec::new();
        if q.is_empty() {
            return out;
        }
        for (si, sec) in self.doc.sections.iter().enumerate() {
            for (pi, p) in sec.paras.iter().enumerate() {
                self.find_in_para(p, |off| Pos::new(si, pi, off), &q, opts.case, &mut out, 0);
            }
        }
        out
    }

    fn find_in_para(
        &self,
        p: &Paragraph,
        pos: impl Fn(usize) -> Pos + Copy,
        q: &[char],
        case: bool,
        out: &mut Vec<Found>,
        depth: u32,
    ) {
        let found = find_in_text(p.text(), q, case);
        let mut objects = p.objects_with_offsets().peekable();
        let mut visit = |upto: usize, out: &mut Vec<Found>| {
            while let Some((off, o)) = objects.peek().map(|(off, o)| (*off, (*o).clone())) {
                if off >= upto {
                    break;
                }
                objects.next();
                if depth < 16 {
                    for id in o.stories() {
                        self.find_in_story(id, q, case, out, depth + 1);
                    }
                }
            }
        };
        for (s, e) in found {
            visit(s, out);
            out.push((pos(s), pos(e)));
        }
        visit(usize::MAX, out);
    }

    fn find_in_story(&self, id: StoryId, q: &[char], case: bool, out: &mut Vec<Found>, depth: u32) {
        let Some(story) = self.doc.stories.get(id.0 as usize) else { return };
        for (pi, p) in story.paras.iter().enumerate() {
            self.find_in_para(p, |off| Pos::in_story(id, pi, off), q, case, out, depth);
        }
    }

    pub fn replace_range(&mut self, start: Pos, end: Pos, with: &str) {
        let with: String = with
            .chars()
            .filter(|&c| c != OBJECT_CHAR && c != '\r' && (c == '\t' || c == '\n' || !c.is_control()))
            .collect();
        self.replace_with(start, end, &with);
    }

    pub fn replace_all(&mut self, query: &str, with: &str, opts: FindOpts) -> usize {
        let found = self.find_all(query, opts);
        if found.is_empty() {
            return 0;
        }
        let n = found.len();
        let caret = self.selection().ordered().0;
        let mut at = caret;
        for &(s, e) in &found {
            let same = |p: Pos| p.story == caret.story && p.section == caret.section && p.para == caret.para;
            if !(same(s) && same(e)) || s.offset >= caret.offset {
                continue;
            }
            at.offset = if e.offset <= caret.offset {
                at.offset + with.len() - (e.offset - s.offset)
            } else {
                at.offset - (caret.offset - s.offset) + with.len()
            };
        }
        self.group(|ed| {
            for (s, e) in found.into_iter().rev() {
                ed.replace_range(s, e, with);
            }
        });
        self.set_selection(Selection::caret(at));
        n
    }
}
