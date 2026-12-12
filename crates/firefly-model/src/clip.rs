use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use crate::{
    BinItem, BorderFill, CharShape, Document, Editor, Lang, OBJECT_CHAR, Object, ObjectKind, ParaShape, Paragraph, Pos,
    Selection, StoryId,
};

#[derive(Clone, Debug)]
pub struct RichPara {
    pub text: String,
    pub runs: Vec<(usize, usize, CharShape)>,
    pub shape: ParaShape,
    pub style: u16,
    pub objects: Vec<Arc<Object>>,
}

#[derive(Clone, Debug, Default)]
pub struct RichClip {
    pub paras: Vec<RichPara>,
    stories: Vec<(StoryId, Vec<RichPara>)>,
    fonts: [Vec<String>; Lang::COUNT],
    border_fills: Vec<BorderFill>,
    style_names: Vec<String>,
    bins: Vec<BinItem>,
    cell_text: Option<String>,
}

impl RichClip {
    pub fn plain(&self) -> String {
        if let Some(t) = &self.cell_text {
            return t.clone();
        }
        let texts: Vec<String> = self.paras.iter().map(|p| p.text.chars().filter(|&c| c != OBJECT_CHAR).collect()).collect();
        texts.join("\n")
    }

    pub fn has_objects(&self) -> bool {
        self.paras.iter().any(|p| !p.objects.is_empty())
    }

    pub fn cells(&self) -> Option<&crate::Table> {
        self.cell_text.as_ref()?;
        self.paras.first()?.objects.first()?.table.as_deref()
    }

    fn collect(doc: &Document, paras: Vec<RichPara>) -> RichClip {
        let mut clip = RichClip {
            paras,
            fonts: std::array::from_fn(|l| doc.fonts[l].iter().map(|f| f.name.clone()).collect()),
            border_fills: doc.border_fills.clone(),
            style_names: doc.styles.iter().map(|s| s.name.clone()).collect(),
            ..RichClip::default()
        };
        let mut seen = HashSet::new();
        let mut todo: Vec<StoryId> = clip.paras.iter().flat_map(|p| &p.objects).flat_map(|o| o.stories()).collect();
        while let Some(id) = todo.pop() {
            if id.0 as usize >= doc.stories.len() || !seen.insert(id) {
                continue;
            }
            let ps = &doc.story(id).paras;
            let links = paired_links(ps.iter().map(|p| (p, 0..p.len())));
            let rich: Vec<RichPara> = ps.iter().map(|p| rich_para(doc, p, 0..p.len(), &links)).collect();
            todo.extend(rich.iter().flat_map(|p| &p.objects).flat_map(|o| o.stories()));
            clip.stories.push((id, rich));
        }
        let mut bins: Vec<String> = Vec::new();
        for o in clip.paras.iter().chain(clip.stories.iter().flat_map(|s| &s.1)).flat_map(|p| &p.objects) {
            for bin in o.picture.as_ref().map(|p| &p.bin).into_iter().chain(o.ole.as_ref().map(|x| &x.bin)) {
                if !bins.contains(bin) {
                    bins.push(bin.clone());
                }
            }
        }
        clip.bins = bins.iter().filter_map(|id| doc.bin(id).cloned()).collect();
        clip
    }
}

fn movable(o: &Object, links: &HashSet<u32>) -> bool {
    match o.kind {
        ObjectKind::Table => o.table.is_some(),
        ObjectKind::Picture => o.picture.is_some(),
        ObjectKind::Drawing => o.drawing.is_some() || o.ole.is_some(),
        ObjectKind::Equation => o.equation.is_some(),
        ObjectKind::Note { .. } | ObjectKind::AutoNum { .. } => true,
        ObjectKind::Field { id, .. } => links.contains(&id),
        _ => false,
    }
}

fn paired_links<'a>(parts: impl Iterator<Item = (&'a Paragraph, Range<usize>)>) -> HashSet<u32> {
    let (mut starts, mut ends) = (HashSet::new(), HashSet::new());
    for (p, r) in parts {
        for (off, o) in p.objects_with_offsets() {
            if let (true, ObjectKind::Field { end, id }) = (r.contains(&off), o.kind) {
                if end {
                    ends.insert(id);
                } else if o.field.is_some() {
                    starts.insert(id);
                }
            }
        }
    }
    starts.intersection(&ends).copied().collect()
}

impl Editor {
    pub fn copy_rich(&self) -> Option<RichClip> {
        let (a, b) = self.selection().ordered();
        if a == b {
            return None;
        }
        let mut parts: Vec<(&Paragraph, Range<usize>)> = Vec::new();
        for (flow, p0, p1) in self.spans(a, b) {
            let list = match flow.0 {
                Some(id) => &self.doc.story(id).paras,
                None => &self.doc.sections[flow.1].paras,
            };
            for (i, p) in list.iter().enumerate().take(p1 + 1).skip(p0) {
                parts.push((p, Self::sel_range(flow, i, p, a, b)));
            }
        }
        let links = paired_links(parts.iter().map(|(p, r)| (*p, r.clone())));
        let paras = parts.into_iter().map(|(p, r)| rich_para(&self.doc, p, r, &links)).collect();
        Some(RichClip::collect(&self.doc, paras))
    }

    pub fn copy_cells(&self, at: Pos, r0: u16, c0: u16, r1: u16, c1: u16) -> Option<RichClip> {
        let t = self.table_at(at)?;
        let sub = t.sub_table(r0, c0, r1, c1)?;
        let mut rows = vec![vec![String::new(); sub.cols as usize]; sub.rows as usize];
        for c in &sub.cells {
            let ps = &self.doc.story(c.story).paras;
            let text: Vec<String> =
                ps.iter().map(|p| p.text().chars().filter(|&ch| ch != OBJECT_CHAR).map(|ch| if ch.is_whitespace() { ' ' } else { ch }).collect()).collect();
            rows[c.row as usize][c.col as usize] = text.join(" ").trim().to_string();
        }
        let cell_text = rows.iter().map(|r| r.join("\t")).collect::<Vec<_>>().join("\n");
        let p = self.para_at(at);
        let mut text = String::new();
        text.push(OBJECT_CHAR);
        let para = RichPara {
            text,
            runs: vec![(0, OBJECT_CHAR.len_utf8(), self.doc.char_shape(p.shape_at(at.offset)).clone())],
            shape: self.doc.para_shape(p.para_shape).clone(),
            style: p.style,
            objects: vec![Arc::new(Object::new_table(sub))],
        };
        Some(RichClip { cell_text: Some(cell_text), ..RichClip::collect(&self.doc, vec![para]) })
    }

    pub fn paste_cells(&mut self, clip: &RichClip, at: Pos, row: u16, col: u16) -> usize {
        let (Some(src), Some(dst)) = (clip.cells().cloned(), self.table_at(at).cloned()) else { return 0 };
        let notes = dst.cells.first().is_some_and(|c| self.notes_allowed(Pos::in_story(c.story, 0, 0)));
        self.group(|ed| {
            ed.seal();
            let mut m = Remap::new(&ed.doc, clip, notes);
            ed.build_stories(&mut m, clip);
            let mut done = 0;
            let mut first = None;
            for c in &src.cells {
                let Some(ti) = dst.cell_at((row + c.row) as usize, (col + c.col) as usize) else { continue };
                let Some(&built) = m.stories.get(&c.story) else { continue };
                let target = dst.cells[ti].story;
                let paras = std::mem::replace(&mut ed.doc.stories[built.0 as usize].paras, vec![Paragraph::new(0, 0, 0)]);
                let caret = *first.get_or_insert(Pos::in_story(target, 0, 0));
                let n = ed.doc.story(target).paras.len();
                ed.commit((Some(target), 0), 0..n, paras, Selection::caret(caret), super::edit::Kind::Other);
                done += 1;
            }
            done
        })
    }

    fn build_stories(&mut self, m: &mut Remap, clip: &RichClip) {
        let fresh: Vec<StoryId> = clip.stories.iter().map(|(old, _)| m.story(&mut self.doc, *old)).collect();
        for ((_, paras), id) in clip.stories.iter().zip(fresh) {
            let built: Vec<Paragraph> = paras.iter().map(|rp| m.para(&mut self.doc, rp)).collect();
            if !built.is_empty() {
                self.doc.stories[id.0 as usize].paras = built;
            }
        }
    }

    pub fn paste_rich(&mut self, clip: &RichClip) {
        if clip.paras.is_empty() || (!clip.has_objects() && clip.plain().is_empty()) {
            return;
        }
        self.group(|ed| {
            ed.seal();
            ed.delete_selection();
            let a = ed.sel.ordered().0;
            let notes = ed.notes_allowed(a);
            let mut m = Remap::new(&ed.doc, clip, notes);
            ed.build_stories(&mut m, clip);
            let built: Vec<Paragraph> = clip.paras.iter().map(|rp| m.para(&mut ed.doc, rp)).collect();
            let flow = (a.story, a.section);
            let mut head = ed.para_at(a).clone();
            let dest_empty = head.is_empty();
            let tail = head.split_off(a.offset);
            let n = built.len();
            let mut built = built.into_iter();
            let Some(first) = built.next() else { return };
            if dest_empty {
                (head.para_shape, head.style) = (first.para_shape, first.style);
            }
            head.append(first);
            let mut out = vec![head];
            out.extend(built);
            let last = out.last_mut().expect("문단 하나는 있다");
            let caret = Pos { para: a.para + n - 1, offset: last.len(), ..a };
            last.append(tail);
            ed.commit(flow, a.para..a.para + 1, out, Selection::caret(caret), super::edit::Kind::Other);
        });
    }

    fn notes_allowed(&self, at: Pos) -> bool {
        let mut story = at.story;
        let mut hops = 0;
        while let Some(id) = story {
            let Some(anchor) = self.story_anchor(id) else { return false };
            let owner = self.para_at(anchor).object_at(anchor.offset).map(|o| o.kind);
            if matches!(owner, Some(ObjectKind::Note { .. } | ObjectKind::HeaderFooter { .. })) {
                return false;
            }
            story = anchor.story;
            hops += 1;
            if hops > 64 {
                return false;
            }
        }
        true
    }
}

fn rich_para(doc: &Document, p: &Paragraph, range: Range<usize>, links: &HashSet<u32>) -> RichPara {
    let mut text = String::new();
    let mut runs: Vec<(usize, usize, CharShape)> = Vec::new();
    let mut objects = Vec::new();
    for (s, e, shape) in p.segments_iter() {
        let (s, e) = (s.max(range.start), e.min(range.end));
        if s >= e {
            continue;
        }
        let start = text.len();
        let mut from = s;
        for (i, _) in p.text()[s..e].match_indices(OBJECT_CHAR) {
            text.push_str(&p.text()[from..s + i]);
            if let Some(o) = p.object_at(s + i).filter(|o| movable(o, links)) {
                text.push(OBJECT_CHAR);
                objects.push(o.clone());
            }
            from = s + i + OBJECT_CHAR.len_utf8();
        }
        text.push_str(&p.text()[from..e]);
        if text.len() > start {
            let cs = doc.char_shape(shape).clone();
            match runs.last_mut() {
                Some(last) if last.2 == cs && last.1 == start => last.1 = text.len(),
                _ => runs.push((start, text.len(), cs)),
            }
        }
    }
    if runs.is_empty() {
        let at = range.start.min(p.len());
        runs.push((0, 0, doc.char_shape(p.shape_at(at)).clone()));
    }
    RichPara { text, runs, shape: doc.para_shape(p.para_shape).clone(), style: p.style, objects }
}

struct Remap<'c> {
    clip: &'c RichClip,
    stories: HashMap<StoryId, StoryId>,
    fonts: HashMap<(usize, u16), u16>,
    borders: HashMap<u16, u16>,
    bins: HashMap<String, String>,
    links: HashMap<u32, u32>,
    next_link: u32,
    notes: bool,
}

impl<'c> Remap<'c> {
    fn new(doc: &Document, clip: &'c RichClip, notes: bool) -> Self {
        let paras = doc.sections.iter().flat_map(|s| &s.paras).chain(doc.stories.iter().flat_map(|s| &s.paras));
        let max_link = paras
            .flat_map(|p| p.objects())
            .filter_map(|o| match o.kind {
                ObjectKind::Field { id, .. } => Some(id),
                _ => None,
            })
            .max();
        Remap {
            clip,
            stories: HashMap::new(),
            fonts: HashMap::new(),
            borders: HashMap::new(),
            bins: HashMap::new(),
            links: HashMap::new(),
            next_link: max_link.map_or(1, |m| m.saturating_add(1)),
            notes,
        }
    }

    fn story(&mut self, doc: &mut Document, old: StoryId) -> StoryId {
        *self.stories.entry(old).or_insert_with(|| doc.add_story(vec![Paragraph::new(0, 0, 0)]))
    }

    fn border(&mut self, doc: &mut Document, id: u16) -> u16 {
        if id == 0 {
            return 0;
        }
        let Some(bf) = self.clip.border_fills.get(id as usize - 1) else { return id };
        *self.borders.entry(id).or_insert_with(|| doc.intern_border_fill(bf.clone()))
    }

    fn char_shape(&mut self, doc: &mut Document, cs: &CharShape) -> u16 {
        let mut cs = cs.clone();
        for (l, f) in cs.fonts.iter_mut().enumerate() {
            if let Some(name) = self.clip.fonts[l].get(*f as usize) {
                *f = *self.fonts.entry((l, *f)).or_insert_with(|| doc.intern_font(Lang::ALL[l], name));
            }
        }
        cs.border_fill = self.border(doc, cs.border_fill);
        doc.intern_char_shape(cs)
    }

    fn style(&self, doc: &Document, id: u16) -> u16 {
        let Some(name) = self.clip.style_names.get(id as usize) else { return 0 };
        doc.styles.iter().position(|s| s.name == *name).map_or(0, |i| i as u16)
    }

    fn para(&mut self, doc: &mut Document, rp: &RichPara) -> Paragraph {
        let mut ps = rp.shape.clone();
        ps.border_fill = self.border(doc, ps.border_fill);
        let ps = doc.intern_para_shape(ps);
        let first = match rp.runs.first() {
            Some((_, _, cs)) => self.char_shape(doc, cs),
            None => 0,
        };
        let mut p = Paragraph::new(first, ps, self.style(doc, rp.style));
        let mut objs = rp.objects.iter();
        for (s, e, cs) in &rp.runs {
            let id = self.char_shape(doc, cs);
            let mut rest = &rp.text[*s..*e];
            while let Some(k) = rest.find(OBJECT_CHAR) {
                if k > 0 {
                    p.push_str(&rest[..k], id);
                }
                if let Some(o) = objs.next().and_then(|o| self.object(doc, o)) {
                    p.push_object(Arc::new(o), id);
                }
                rest = &rest[k + OBJECT_CHAR.len_utf8()..];
            }
            if !rest.is_empty() {
                p.push_str(rest, id);
            }
        }
        p
    }

    fn object(&mut self, doc: &mut Document, o: &Object) -> Option<Object> {
        let kind = match o.kind {
            ObjectKind::Note { .. } if !self.notes => return None,
            ObjectKind::Note { endnote, story } => ObjectKind::Note { endnote, story: self.story(doc, story) },
            ObjectKind::Field { end, id } => {
                let next = &mut self.next_link;
                let id = *self.links.entry(id).or_insert_with(|| {
                    let n = *next;
                    *next = next.saturating_add(1);
                    n
                });
                ObjectKind::Field { end, id }
            }
            k => k,
        };
        let mut n = Object::new(kind);
        n.inline_size = o.inline_size;
        n.field = o.field.clone();
        n.equation = o.equation.clone();
        if let Some(t) = &o.table {
            let mut t = (**t).clone();
            t.border_fill = self.border(doc, t.border_fill);
            for c in &mut t.cells {
                c.story = self.story(doc, c.story);
                c.border_fill = self.border(doc, c.border_fill);
            }
            n.table = Some(Box::new(t));
        }
        if let Some(pic) = &o.picture {
            let mut pic = (**pic).clone();
            pic.bin = self.bin(doc, &pic.bin);
            n.picture = Some(Box::new(pic));
        }
        if let Some(x) = &o.ole {
            let mut x = (**x).clone();
            x.bin = self.bin(doc, &x.bin);
            n.ole = Some(Box::new(x));
        }
        if let Some(d) = &o.drawing {
            let mut d = (**d).clone();
            for s in &mut d.shapes {
                if let Some(t) = s.text.as_mut() {
                    t.story = self.story(doc, t.story);
                }
            }
            n.drawing = Some(Box::new(d));
        }
        if let Some(c) = &o.caption {
            let mut c = (**c).clone();
            c.story = self.story(doc, c.story);
            n.caption = Some(Box::new(c));
        }
        Some(n)
    }

    fn bin(&mut self, doc: &mut Document, id: &str) -> String {
        if let Some(n) = self.bins.get(id) {
            return n.clone();
        }
        let Some(item) = self.clip.bins.iter().find(|b| b.id == id) else { return id.to_string() };
        let ext = item.path.rsplit_once('.').map_or("bin", |x| x.1);
        let new = doc.add_bin(item.data.clone(), ext, &item.media_type);
        self.bins.insert(id.to_string(), new.clone());
        new
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Align, BorderFill, Document, Field, LINK_WEB, Picture, Pos, Table};

    fn editor() -> Editor {
        let mut ed = Editor::new(Document::new());
        ed.insert_text("가나다\n라마바");
        ed.set_selection(Selection { anchor: Pos::new(0, 0, "가".len()), focus: Pos::new(0, 0, "가나".len()) });
        ed.apply_char_shape(|c| c.bold = true);
        ed.set_selection(Selection::caret(Pos::new(0, 1, 0)));
        ed.apply_para_shape(|p| p.align = Align::Center);
        ed.mark_saved();
        ed
    }

    #[test]
    fn copy_keeps_char_and_para_shapes_by_value() {
        let ed = editor();
        let mut ed2 = Editor::new(ed.doc.clone());
        ed2.set_selection(Selection { anchor: Pos::new(0, 0, 0), focus: Pos::new(0, 1, "라마바".len()) });
        let clip = ed2.copy_rich().unwrap();
        assert_eq!(clip.plain(), "가나다\n라마바");
        assert_eq!(clip.paras.len(), 2);
        let bold: Vec<_> = clip.paras[0].runs.iter().map(|r| (r.0, r.1, r.2.bold)).collect();
        assert_eq!(bold, vec![(0, 3, false), (3, 6, true), (6, 9, false)]);
        assert_eq!(clip.paras[1].shape.align, Align::Center);
        assert!(ed2.copy_rich().is_some());
        ed2.set_selection(Selection::caret(Pos::new(0, 0, 0)));
        assert!(ed2.copy_rich().is_none());
    }

    #[test]
    fn paste_into_another_document_applies_formatting_in_one_undo_step() {
        let src = editor();
        let mut s = Editor::new(src.doc.clone());
        s.select_all();
        let clip = s.copy_rich().unwrap();
        let mut dst = Editor::new(Document::new());
        dst.insert_text("앞 뒤");
        dst.mark_saved();
        dst.set_selection(Selection::caret(Pos::new(0, 0, "앞 ".len())));
        dst.paste_rich(&clip);
        let texts: Vec<_> = dst.doc.sections[0].paras.iter().map(|p| p.text().to_string()).collect();
        assert_eq!(texts, vec!["앞 가나다", "라마바뒤"]);
        let bold_at = |p: usize, off: usize| dst.doc.char_shape(dst.para(0, p).shape_at(off)).bold;
        assert!(bold_at(0, "앞 가".len()) && !bold_at(0, "앞 ".len()) && !bold_at(0, "앞 가나".len()));
        assert_eq!(dst.doc.para_shape(dst.para(0, 0).para_shape).align, Align::Justify);
        assert_eq!(dst.doc.para_shape(dst.para(0, 1).para_shape).align, Align::Center);
        assert_eq!(dst.caret(), Pos::new(0, 1, "라마바".len()));
        assert!(dst.undo());
        let texts: Vec<_> = dst.doc.sections[0].paras.iter().map(|p| p.text().to_string()).collect();
        assert_eq!(texts, vec!["앞 뒤"]);
        assert!(!dst.is_modified());
    }

    #[test]
    fn pasting_into_an_empty_paragraph_adopts_its_paragraph_shape() {
        let src = editor();
        let mut s = Editor::new(src.doc.clone());
        s.set_selection(Selection { anchor: Pos::new(0, 1, 0), focus: Pos::new(0, 1, "라마바".len()) });
        let clip = s.copy_rich().unwrap();
        let mut dst = Editor::new(Document::new());
        dst.paste_rich(&clip);
        assert_eq!(dst.para(0, 0).text(), "라마바");
        assert_eq!(dst.doc.para_shape(dst.para(0, 0).para_shape).align, Align::Center);
    }

    fn doc_with_table() -> (Editor, Pos) {
        let mut ed = Editor::new(Document::new());
        ed.insert_text("앞");
        let bf = ed.doc.intern_border_fill(BorderFill::grid());
        let inner_story = ed.new_story(vec![Paragraph::from_text("속", 0, 0, 0)]);
        let inner = Table::new(1, 1, 5000, bf, || inner_story);
        let mut cell0 = Paragraph::from_text("칸", 0, 0, 0);
        cell0.push_object(Arc::new(Object::new_table(inner)), 0);
        let first = ed.new_story(vec![cell0]);
        let mut stories = vec![first].into_iter();
        let t = Table::new(2, 2, 20000, bf, || stories.next().unwrap_or_else(|| ed.new_story(Vec::new())));
        ed.insert_object(Arc::new(Object::new_table(t)));
        ed.insert_text("뒤\n끝");
        ed.mark_saved();
        (ed, Pos::new(0, 0, "앞".len()))
    }

    fn cell_texts(ed: &Editor, at: Pos) -> Vec<String> {
        let t = ed.table_at(at).unwrap();
        t.cells.iter().map(|c| ed.doc.story(c.story).paras.iter().map(|p| p.text().to_string()).collect::<Vec<_>>().join("/")).collect()
    }

    #[test]
    fn tables_are_copied_with_their_cells_into_new_stories() {
        let (mut ed, at) = doc_with_table();
        ed.set_selection(Selection { anchor: Pos::new(0, 0, 0), focus: Pos::new(0, 0, ed.para(0, 0).len()) });
        let clip = ed.copy_rich().unwrap();
        assert_eq!(clip.plain(), "앞뒤");
        assert!(clip.has_objects());
        ed.set_selection(Selection::caret(Pos::new(0, 1, "끝".len())));
        ed.paste_rich(&clip);
        assert_eq!(ed.para(0, 1).text(), format!("끝앞{OBJECT_CHAR}뒤"));
        let copy = Pos::new(0, 1, "끝앞".len());
        let (orig, new) = (ed.table_at(at).unwrap().clone(), ed.table_at(copy).unwrap().clone());
        assert_eq!((new.rows, new.cols), (2, 2));
        assert_eq!(cell_texts(&ed, copy), cell_texts(&ed, at));
        let (o, n): (HashSet<_>, HashSet<_>) = (orig.stories().collect(), new.stories().collect());
        assert!(o.is_disjoint(&n));
        let inner_of = |t: &Table| ed.doc.story(t.cells[0].story).paras[0].objects()[0].table.as_ref().unwrap().cells[0].story;
        let (oi, ni) = (inner_of(&orig), inner_of(&new));
        assert_ne!(oi, ni);
        assert_eq!(ed.doc.story(ni).paras[0].text(), "속");
        let obj = ed.para(0, 1).object_at(copy.offset).unwrap();
        assert!(obj.raw.downcast_ref::<()>().is_some());
        assert!(ed.undo());
        assert_eq!(ed.para(0, 1).text(), "끝");
        assert!(!ed.is_modified());
    }

    #[test]
    fn cell_blocks_paste_as_a_new_table_outside_and_over_cells_inside() {
        let (mut ed, at) = doc_with_table();
        let t = ed.table_at(at).unwrap().clone();
        for (k, s) in [(1, "둘"), (2, "셋"), (3, "넷")] {
            ed.doc.stories[t.cells[k].story.0 as usize].paras = vec![Paragraph::from_text(s, 0, 0, 0)];
        }
        let clip = ed.copy_cells(at, 0, 0, 0, 1).unwrap();
        assert_eq!(clip.plain(), "칸\t둘");
        let sub = clip.cells().unwrap();
        assert_eq!((sub.rows, sub.cols, sub.cells.len()), (1, 2, 2));
        ed.set_selection(Selection::caret(Pos::new(0, 1, "끝".len())));
        ed.paste_rich(&clip);
        let new_at = Pos::new(0, 1, "끝".len());
        assert_eq!((ed.table_at(new_at).unwrap().rows, ed.table_at(new_at).unwrap().cols), (1, 2));
        assert_eq!(cell_texts(&ed, new_at), vec![format!("칸{OBJECT_CHAR}"), "둘".into()]);
        let before = cell_texts(&ed, at);
        let n = ed.paste_cells(&clip, at, 1, 0);
        assert_eq!(n, 2);
        let after = cell_texts(&ed, at);
        assert_eq!(after, vec![before[0].clone(), "둘".into(), before[0].clone(), "둘".into()]);
        assert_eq!(ed.caret(), Pos::in_story(t.cells[2].story, 0, 0));
        let inner = |k: usize| ed.doc.story(t.cells[k].story).paras[0].objects()[0].table.as_ref().unwrap().cells[0].story;
        assert_ne!(inner(0), inner(2));
        assert_eq!(ed.paste_cells(&clip, at, 0, 1), 1);
        assert!(ed.undo());
        assert!(ed.undo());
        assert_eq!(cell_texts(&ed, at), before);
    }

    #[test]
    fn pictures_fonts_and_borders_move_to_another_document_by_value() {
        let mut ed = Editor::new(Document::new());
        let data: Arc<[u8]> = Arc::from(&b"\x89PNG fake"[..]);
        let bin = ed.doc.add_bin(data.clone(), "png", "image/png");
        ed.insert_object(Arc::new(Object::new_picture(Picture::new(bin, 1000, 1000, (1000, 1000)))));
        ed.insert_text("글");
        let f = ed.doc.intern_font(Lang::Hangul, "옮길글꼴");
        let mut thick = BorderFill::grid();
        thick.left.width = 7;
        let bf = ed.doc.intern_border_fill(thick);
        ed.select_all();
        ed.apply_char_shape(|c| (c.fonts[0], c.border_fill) = (f, bf));
        let clip = ed.copy_rich().unwrap();

        let mut dst = Editor::new(Document::new());
        dst.doc.add_bin(Arc::from(&b"other"[..]), "png", "image/png");
        dst.paste_rich(&clip);
        let p = dst.para(0, 0);
        let pic = p.objects()[0].picture.as_ref().unwrap();
        assert_eq!(dst.doc.bin(&pic.bin).unwrap().data, data);
        let cs = dst.doc.char_shape(p.shape_at(0));
        assert_eq!(dst.doc.fonts[0][cs.fonts[0] as usize].name, "옮길글꼴");
        assert_eq!(dst.doc.border_fill(cs.border_fill), Some(&thick));
        let n = ed.doc.bin_data.len();
        ed.set_selection(Selection::caret(Pos::new(0, 0, ed.para(0, 0).len())));
        ed.paste_rich(&clip);
        assert_eq!(ed.doc.bin_data.len(), n);
        assert_eq!(ed.para(0, 0).objects().len(), 2);
    }

    #[test]
    fn footnotes_and_links_get_fresh_numbers_and_notes_stay_out_of_notes() {
        let mut ed = Editor::new(Document::new());
        let note = ed.new_story(vec![Paragraph::from_text("주석", 0, 0, 0)]);
        ed.insert_text("가");
        ed.insert_object(Arc::new(Object::new(ObjectKind::Note { endnote: false, story: note })));
        ed.insert_object(Arc::new(Object::new_field_start(5, Field::hyperlink("https://example.com/", LINK_WEB))));
        ed.insert_text("링크");
        ed.insert_object(Arc::new(Object::new(ObjectKind::Field { end: true, id: 5 })));
        ed.insert_object(Arc::new(Object::new(ObjectKind::Field { end: true, id: 9 })));
        ed.select_all();
        let clip = ed.copy_rich().unwrap();
        assert_eq!(clip.paras[0].objects.len(), 3);
        ed.set_selection(Selection::caret(Pos::new(0, 0, ed.para(0, 0).len())));
        ed.paste_rich(&clip);
        let kinds: Vec<ObjectKind> = ed.para(0, 0).objects().iter().map(|o| o.kind).collect();
        let Some(ObjectKind::Note { story: copied, .. }) = kinds.get(4).copied() else { panic!("{kinds:?}") };
        assert_ne!(copied, note);
        assert_eq!(ed.doc.story(copied).paras[0].text(), "주석");
        assert_eq!(kinds[5], ObjectKind::Field { end: false, id: 10 });
        assert_eq!(kinds[6], ObjectKind::Field { end: true, id: 10 });
        assert_eq!(kinds.len(), 7);
        ed.set_selection(Selection::caret(Pos::in_story(note, 0, "주석".len())));
        ed.paste_rich(&clip);
        let inside: Vec<ObjectKind> = ed.doc.story(note).paras[0].objects().iter().map(|o| o.kind).collect();
        assert_eq!(inside.len(), 2);
        assert!(inside.iter().all(|k| matches!(k, ObjectKind::Field { .. })));
        assert_eq!(ed.doc.story(note).paras[0].text().replace(OBJECT_CHAR, ""), "주석가링크");
    }

    #[test]
    fn line_breaks_inside_a_paragraph_stay_line_breaks() {
        let mut ed = Editor::new(Document::new());
        ed.insert_text("위");
        ed.insert_line_break();
        ed.insert_text("아래\n다음");
        ed.select_all();
        let clip = ed.copy_rich().unwrap();
        let mut dst = Editor::new(Document::new());
        dst.paste_rich(&clip);
        let texts: Vec<_> = dst.doc.sections[0].paras.iter().map(|p| p.text().to_string()).collect();
        assert_eq!(texts, vec!["위\n아래", "다음"]);
    }
}
