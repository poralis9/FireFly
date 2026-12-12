use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use unicode_segmentation::UnicodeSegmentation;

use crate::{CharShape, Document, OBJECT_CHAR, Object, ObjectKind, PageDef, ParaShape, Paragraph, StoryId};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pos {
    pub story: Option<StoryId>,
    pub section: usize,
    pub para: usize,
    pub offset: usize,
}

impl Pos {
    pub const fn new(section: usize, para: usize, offset: usize) -> Self {
        Pos { story: None, section, para, offset }
    }

    pub const fn in_story(story: StoryId, para: usize, offset: usize) -> Self {
        Pos { story: Some(story), section: 0, para, offset }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub anchor: Pos,
    pub focus: Pos,
}

impl Selection {
    pub const fn caret(p: Pos) -> Self {
        Selection { anchor: p, focus: p }
    }

    pub fn is_collapsed(&self) -> bool {
        self.anchor == self.focus
    }

    pub fn ordered(&self) -> (Pos, Pos) {
        if self.anchor <= self.focus { (self.anchor, self.focus) } else { (self.focus, self.anchor) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Typing,
    Page,
    Other,
}

pub(crate) type Flow = (Option<StoryId>, usize);

fn flow_of(p: Pos) -> Flow {
    (p.story, p.section)
}

fn paras_mut(doc: &mut Document, (story, section): Flow) -> &mut Vec<Paragraph> {
    match story {
        Some(id) => &mut doc.stories[id.0 as usize].paras,
        None => &mut doc.sections[section].paras,
    }
}

enum Op {
    Paras { flow: Flow, start: usize, count: usize, paras: Vec<Paragraph> },
    Page { section: usize, page: PageDef },
    Many(Vec<Op>),
    Sections { start: usize, count: usize, secs: Vec<crate::Section> },
    Outline(u16),
}

impl Op {
    fn swap(&mut self, doc: &mut Document) {
        match self {
            Op::Paras { flow, start, count, paras } => {
                let incoming = std::mem::take(paras);
                let n = incoming.len();
                *paras = paras_mut(doc, *flow).splice(*start..*start + *count, incoming).collect();
                *count = n;
            }
            Op::Page { section, page } => std::mem::swap(&mut doc.sections[*section].page, page),
            Op::Outline(id) => std::mem::swap(&mut doc.outline, id),
            Op::Sections { start, count, secs } => {
                let incoming = std::mem::take(secs);
                let n = incoming.len();
                *secs = doc.sections.splice(*start..*start + *count, incoming).collect();
                *count = n;
            }
            Op::Many(ops) => {
                for op in ops.iter_mut() {
                    op.swap(doc);
                }
                ops.reverse();
            }
        }
    }
}

struct Change {
    op: Op,
    sel_before: Selection,
    sel_after: Selection,
    kind: Kind,
    serial: u64,
}

impl Change {
    fn swap(&mut self, doc: &mut Document) {
        self.op.swap(doc);
    }
}

const UNDO_LIMIT: usize = 1000;

pub struct Editor {
    pub doc: Document,
    pub(crate) sel: Selection,
    undo: Vec<Change>,
    redo: Vec<Change>,
    coalesce: bool,
    serial: u64,
    saved_serial: u64,
    pending: Option<u16>,
}

impl Editor {
    pub fn new(doc: Document) -> Self {
        Editor {
            doc,
            sel: Selection::default(),
            undo: Vec::new(),
            redo: Vec::new(),
            coalesce: false,
            serial: 0,
            saved_serial: 0,
            pending: None,
        }
    }

    pub fn selection(&self) -> Selection {
        self.sel
    }

    pub fn set_selection(&mut self, sel: Selection) {
        let focus = self.clamp(sel.focus);
        let anchor = self.clamp(sel.anchor);
        let anchor = if anchor.story == focus.story { anchor } else { focus };
        let sel = Selection { anchor, focus };
        if sel != self.sel {
            self.pending = None;
        }
        self.sel = sel;
        self.coalesce = false;
    }

    pub fn caret(&self) -> Pos {
        self.sel.focus
    }

    pub fn para(&self, section: usize, para: usize) -> &Paragraph {
        &self.doc.sections[section].paras[para]
    }

    pub fn paras_of(&self, p: Pos) -> &[Paragraph] {
        match p.story {
            Some(id) => &self.doc.stories[id.0 as usize].paras,
            None => &self.doc.sections[p.section].paras,
        }
    }

    pub fn para_at(&self, p: Pos) -> &Paragraph {
        &self.paras_of(p)[p.para]
    }

    pub fn doc_start(&self) -> Pos {
        Pos::new(0, 0, 0)
    }

    pub fn doc_end(&self) -> Pos {
        let s = self.doc.sections.len() - 1;
        let p = self.doc.sections[s].paras.len() - 1;
        Pos::new(s, p, self.para(s, p).len())
    }

    pub fn flow_start(&self, p: Pos) -> Pos {
        match p.story {
            Some(id) => Pos::in_story(id, 0, 0),
            None => self.doc_start(),
        }
    }

    pub fn flow_end(&self, p: Pos) -> Pos {
        match p.story {
            Some(id) => {
                let paras = &self.doc.story(id).paras;
                Pos::in_story(id, paras.len() - 1, paras[paras.len() - 1].len())
            }
            None => self.doc_end(),
        }
    }

    pub fn clamp(&self, p: Pos) -> Pos {
        let (paras, base) = match p.story {
            Some(id) if (id.0 as usize) < self.doc.stories.len() => {
                (&self.doc.stories[id.0 as usize].paras, Pos::in_story(id, 0, 0))
            }
            Some(_) => return self.doc_start(),
            None => {
                let s = p.section.min(self.doc.sections.len() - 1);
                (&self.doc.sections[s].paras, Pos::new(s, 0, 0))
            }
        };
        let i = p.para.min(paras.len() - 1);
        let t = paras[i].text();
        let mut off = p.offset.min(t.len());
        while !t.is_char_boundary(off) {
            off -= 1;
        }
        Pos { para: i, offset: off, ..base }
    }

    fn state_serial(&self) -> u64 {
        self.undo.last().map_or(0, |c| c.serial)
    }

    pub fn is_modified(&self) -> bool {
        self.state_serial() != self.saved_serial
    }

    pub fn mark_unsaved(&mut self) {
        self.saved_serial = u64::MAX;
    }

    pub fn mark_saved(&mut self) {
        self.saved_serial = self.state_serial();
        self.coalesce = false;
    }

    pub fn seal(&mut self) {
        self.coalesce = false;
    }

    pub fn group<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let start = self.undo.len();
        let r = f(self);
        self.merge_undo(start);
        r
    }

    pub fn remap_para_shapes(&mut self, f: impl Fn(&ParaShape) -> Option<ParaShape>) {
        let undo_start = self.undo.len();
        let mut map: HashMap<u16, u16> = HashMap::new();
        let flows: Vec<Flow> = (0..self.doc.sections.len())
            .map(|s| (None, s))
            .chain((0..self.doc.stories.len()).map(|k| (Some(StoryId(k as u32)), 0)))
            .collect();
        for flow in flows {
            let n = paras_mut(&mut self.doc, flow).len();
            for k in 0..n {
                let id = paras_mut(&mut self.doc, flow)[k].para_shape;
                let new = match map.get(&id) {
                    Some(&v) => v,
                    None => {
                        let v = f(self.doc.para_shape(id)).map_or(id, |ps| self.doc.intern_para_shape(ps));
                        map.insert(id, v);
                        v
                    }
                };
                if new != id {
                    let mut p = paras_mut(&mut self.doc, flow)[k].clone();
                    p.para_shape = new;
                    self.commit(flow, k..k + 1, vec![p], self.sel, Kind::Other);
                }
            }
        }
        self.merge_undo(undo_start);
    }

    pub fn set_outline(&mut self, id: u16) {
        if self.doc.outline == id {
            return;
        }
        let old = std::mem::replace(&mut self.doc.outline, id);
        self.push(Op::Outline(old), self.sel, self.sel, Kind::Other);
    }

    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    pub fn merge_undo_from(&mut self, start: usize) {
        self.merge_undo(start);
    }

    fn merge_undo(&mut self, start: usize) {
        if self.undo.len() > start + 1 {
            let changes: Vec<Change> = self.undo.drain(start..).collect();
            let (sel_before, sel_after) = (changes[0].sel_before, changes[changes.len() - 1].sel_after);
            let ops: Vec<Op> = changes.into_iter().rev().map(|c| c.op).collect();
            self.serial += 1;
            self.undo.push(Change { op: Op::Many(ops), sel_before, sel_after, kind: Kind::Other, serial: self.serial });
            self.coalesce = false;
        }
    }

    pub fn history_serial(&self) -> u64 {
        self.serial
    }

    pub fn rollback_story(&mut self, mark: u64, created: u64, story: StoryId) -> bool {
        let tail = self.undo.iter().rposition(|c| c.serial <= mark).map_or(0, |i| i + 1);
        let changes = &self.undo[tail..];
        let ok = changes.first().is_some_and(|c| c.serial == mark + 1)
            && changes.iter().all(|c| {
                c.serial <= created || matches!(c.op, Op::Paras { flow: (Some(s), _), .. } if s == story)
            });
        if !ok {
            return false;
        }
        while self.undo.len() > tail {
            let mut c = self.undo.pop().unwrap();
            c.swap(&mut self.doc);
            self.sel = c.sel_before;
        }
        self.redo.clear();
        self.coalesce = false;
        self.pending = None;
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        let Some(mut c) = self.undo.pop() else { return false };
        c.swap(&mut self.doc);
        self.sel = c.sel_before;
        self.redo.push(c);
        self.coalesce = false;
        self.pending = None;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(mut c) = self.redo.pop() else { return false };
        c.swap(&mut self.doc);
        self.sel = c.sel_after;
        self.undo.push(c);
        self.coalesce = false;
        self.pending = None;
        true
    }

    fn push(&mut self, op: Op, sel_before: Selection, sel_after: Selection, kind: Kind) {
        self.redo.clear();
        self.serial += 1;
        self.undo.push(Change { op, sel_before, sel_after, kind, serial: self.serial });
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.coalesce = kind != Kind::Other;
    }

    pub(crate) fn commit(&mut self, flow: Flow, range: Range<usize>, new: Vec<Paragraph>, sel_after: Selection, kind: Kind) {
        let count = new.len();
        let old: Vec<Paragraph> = paras_mut(&mut self.doc, flow).splice(range.clone(), new).collect();
        let sel_before = self.sel;
        self.sel = sel_after;
        if kind == Kind::Typing && self.coalesce {
            if let Some(top) = self.undo.last_mut() {
                if let Op::Paras { flow: f, start, count: c, .. } = top.op {
                    if top.kind == Kind::Typing
                        && f == flow
                        && start == range.start
                        && c == 1
                        && range.len() == 1
                        && count == 1
                        && top.sel_after == sel_before
                    {
                        top.sel_after = sel_after;
                        self.redo.clear();
                        return;
                    }
                }
            }
        }
        self.push(Op::Paras { flow, start: range.start, count, paras: old }, sel_before, sel_after, kind);
    }

    fn replace(&mut self, start: Pos, end: Pos, pieces: &[&str], obj: Option<Arc<Object>>, kind: Kind) {
        let flow = flow_of(start);
        if start.story.is_none() && end.story.is_none() && end.section > start.section && end.section < self.doc.sections.len() {
            self.replace_across_sections(start, end, pieces, obj);
            return;
        }
        let end = if flow_of(end) != flow {
            let last = self.paras_of(start).len() - 1;
            Pos { para: last, offset: self.paras_of(start)[last].len(), ..start }
        } else {
            end
        };
        let pending = self.pending.take();
        let paras = self.paras_of(start);
        let first = &paras[start.para];
        let shape = if start == end {
            pending.unwrap_or_else(|| first.shape_before(start.offset))
        } else {
            first.shape_at(start.offset)
        };
        let mut head = first.clone();
        let mut last = paras[end.para].clone();
        let tail = last.split_off(end.offset);
        head.delete(start.offset..head.len());
        let (ps, st) = (head.para_shape, head.style);

        let mut out = Vec::with_capacity(pieces.len().max(1));
        let caret;
        match pieces {
            [] | [_] => {
                head.insert(head.len(), pieces.first().copied().unwrap_or(""), shape);
                if let Some(o) = obj {
                    head.insert_object(head.len(), o, shape);
                }
                caret = Pos { para: start.para, offset: head.len(), ..start };
                head.append(tail);
                out.push(head);
            }
            [first_piece, middle @ .., last_piece] => {
                head.insert(head.len(), first_piece, shape);
                if let Some(o) = obj {
                    head.insert_object(head.len(), o, shape);
                }
                out.push(head);
                for m in middle {
                    out.push(Paragraph::from_text(m, shape, ps, st));
                }
                let mut lp = Paragraph::from_text(last_piece, shape, ps, st);
                caret = Pos { para: start.para + out.len(), offset: lp.len(), ..start };
                lp.append(tail);
                out.push(lp);
            }
        }
        self.commit(flow, start.para..end.para + 1, out, Selection::caret(caret), kind);
    }

    fn replace_across_sections(&mut self, start: Pos, end: Pos, pieces: &[&str], obj: Option<Arc<Object>>) {
        let (s0, s1) = (start.section, end.section);
        self.pending = None;
        let first = &self.doc.sections[s0].paras[start.para];
        let shape = first.shape_at(start.offset);
        let mut head = first.clone();
        head.delete(start.offset..head.len());
        let (ps, st) = (head.para_shape, head.style);
        let end_paras = &self.doc.sections[s1].paras;
        let mut last = end_paras[end.para].clone();
        let tail = last.split_off(end.offset);
        let rest: Vec<Paragraph> = end_paras[end.para + 1..].to_vec();
        let mut out = Vec::new();
        let caret;
        match pieces {
            [] | [_] => {
                head.insert(head.len(), pieces.first().copied().unwrap_or(""), shape);
                if let Some(o) = obj {
                    head.insert_object(head.len(), o, shape);
                }
                caret = Pos { para: start.para, offset: head.len(), ..start };
                head.append(tail);
                out.push(head);
            }
            [first_piece, middle @ .., last_piece] => {
                head.insert(head.len(), first_piece, shape);
                if let Some(o) = obj {
                    head.insert_object(head.len(), o, shape);
                }
                out.push(head);
                for m in middle {
                    out.push(Paragraph::from_text(m, shape, ps, st));
                }
                let mut lp = Paragraph::from_text(last_piece, shape, ps, st);
                caret = Pos { para: start.para + out.len(), offset: lp.len(), ..start };
                lp.append(tail);
                out.push(lp);
            }
        }
        out.extend(rest);
        let sel_before = self.sel;
        let removed: Vec<crate::Section> = self.doc.sections.drain(s0 + 1..=s1).collect();
        let paras = &mut self.doc.sections[s0].paras;
        let n = paras.len();
        let count = out.len();
        let old: Vec<Paragraph> = paras.splice(start.para..n, out).collect();
        let op = Op::Many(vec![
            Op::Paras { flow: (None, s0), start: start.para, count, paras: old },
            Op::Sections { start: s0 + 1, count: 0, secs: removed },
        ]);
        self.sel = Selection::caret(caret);
        self.push(op, sel_before, self.sel, Kind::Other);
    }

    pub(crate) fn replace_with(&mut self, start: Pos, end: Pos, with: &str) {
        self.replace(start, end, &[with], None, Kind::Other);
    }

    pub fn insert_text(&mut self, text: &str) {
        let clean: String =
            text.chars().filter(|&c| c != OBJECT_CHAR && (c == '\n' || c == '\t' || !c.is_control())).collect();
        if clean.is_empty() {
            return;
        }
        let text = clean.as_str();
        let (a, b) = self.sel.ordered();
        let pieces: Vec<&str> = text.split('\n').collect();
        let kind = if pieces.len() == 1 && a == b { Kind::Typing } else { Kind::Other };
        self.replace(a, b, &pieces, None, kind);
        if text.chars().all(char::is_whitespace) {
            self.coalesce = false;
        }
    }

    pub fn insert_object(&mut self, obj: Arc<Object>) {
        let (a, b) = self.sel.ordered();
        self.replace(a, b, &[], Some(obj), Kind::Other);
    }

    pub fn insert_line_break(&mut self) {
        let (a, b) = self.sel.ordered();
        self.replace(a, b, &["\n"], None, Kind::Other);
    }

    pub fn split_paragraph(&mut self) {
        let (a, b) = self.sel.ordered();
        self.replace(a, b, &["", ""], None, Kind::Other);
    }

    pub fn delete_selection(&mut self) -> bool {
        if self.sel.is_collapsed() {
            return false;
        }
        let (a, b) = self.sel.ordered();
        self.replace(a, b, &[], None, Kind::Other);
        true
    }

    pub fn backspace(&mut self, word: bool) {
        if self.delete_selection() {
            return;
        }
        let c = self.sel.focus;
        let p = if word { self.prev_word(c) } else { self.prev_grapheme(c) };
        if p < c && flow_of(p) == flow_of(c) {
            self.replace(p, c, &[], None, Kind::Other);
        }
    }

    pub fn delete_forward(&mut self, word: bool) {
        if self.delete_selection() {
            return;
        }
        let c = self.sel.focus;
        let p = if word { self.next_word(c) } else { self.next_grapheme(c) };
        if p > c && flow_of(p) == flow_of(c) {
            self.replace(c, p, &[], None, Kind::Other);
        }
    }

    pub fn insert_page_break(&mut self) {
        if self.sel.focus.story.is_some() {
            return;
        }
        self.split_paragraph();
        let c = self.sel.focus;
        self.doc.sections[c.section].paras[c.para].page_break = true;
    }

    pub fn insert_column_break(&mut self) {
        if self.sel.focus.story.is_some() {
            return;
        }
        self.split_paragraph();
        let c = self.sel.focus;
        self.doc.sections[c.section].paras[c.para].column_break = true;
    }

    pub fn insert_object_at(&mut self, at: Pos, obj: Arc<Object>) {
        let at = self.clamp(at);
        let mut p = self.para_at(at).clone();
        let shape = p.shape_at(at.offset);
        p.insert_object(at.offset, obj, shape);
        let n = OBJECT_CHAR.len_utf8();
        let shift = |q: Pos| {
            if flow_of(q) == flow_of(at) && q.para == at.para && q.offset >= at.offset {
                Pos { offset: q.offset + n, ..q }
            } else {
                q
            }
        };
        let sel = Selection { anchor: shift(self.sel.anchor), focus: shift(self.sel.focus) };
        self.commit(flow_of(at), at.para..at.para + 1, vec![p], sel, Kind::Other);
    }

    pub fn remove_object_at(&mut self, at: Pos) {
        let at = self.clamp(at);
        if self.para_at(at).object_at(at.offset).is_none() {
            return;
        }
        let mut p = self.para_at(at).clone();
        let n = OBJECT_CHAR.len_utf8();
        p.delete(at.offset..at.offset + n);
        let shift = |q: Pos| {
            if flow_of(q) == flow_of(at) && q.para == at.para && q.offset > at.offset {
                Pos { offset: q.offset.saturating_sub(n).max(at.offset), ..q }
            } else {
                q
            }
        };
        let sel = Selection { anchor: shift(self.sel.anchor), focus: shift(self.sel.focus) };
        self.commit(flow_of(at), at.para..at.para + 1, vec![p], sel, Kind::Other);
    }

    pub fn replace_object(&mut self, at: Pos, obj: Arc<Object>) {
        let at = self.clamp(at);
        let para = self.para_at(at);
        if para.object_at(at.offset).is_none() {
            return;
        }
        let mut p = para.clone();
        p.replace_object(p.object_index(at.offset), obj);
        self.commit(flow_of(at), at.para..at.para + 1, vec![p], self.sel, Kind::Other);
    }

    pub fn replace_object_with_stories(
        &mut self,
        at: Pos,
        obj: Arc<Object>,
        stories: Vec<(StoryId, Vec<Paragraph>)>,
        sel_after: Selection,
    ) {
        let at = self.clamp(at);
        if self.para_at(at).object_at(at.offset).is_none() {
            return;
        }
        let mut ops = Vec::with_capacity(stories.len() + 1);
        for (id, mut paras) in stories {
            if paras.is_empty() {
                paras.push(Paragraph::new(0, 0, 0));
            }
            let flow = (Some(id), 0);
            let count = paras.len();
            let old: Vec<Paragraph> = paras_mut(&mut self.doc, flow).splice(.., paras).collect();
            ops.push(Op::Paras { flow, start: 0, count, paras: old });
        }
        let mut p = self.para_at(at).clone();
        p.replace_object(p.object_index(at.offset), obj);
        let old: Vec<Paragraph> = paras_mut(&mut self.doc, flow_of(at)).splice(at.para..at.para + 1, [p]).collect();
        ops.push(Op::Paras { flow: flow_of(at), start: at.para, count: 1, paras: old });
        ops.reverse();
        let before = self.sel;
        self.sel = sel_after;
        self.pending = None;
        self.push(Op::Many(ops), before, sel_after, Kind::Other);
    }

    pub fn swap_para_unrecorded(&mut self, at: Pos, para: Paragraph) -> Paragraph {
        let at = self.clamp(at);
        std::mem::replace(&mut paras_mut(&mut self.doc, flow_of(at))[at.para], para)
    }

    pub fn set_page(&mut self, section: usize, page: PageDef) {
        if self.doc.sections[section].page == page {
            return;
        }
        let old = std::mem::replace(&mut self.doc.sections[section].page, page);
        if self.coalesce {
            if let Some(top) = self.undo.last() {
                if top.kind == Kind::Page && matches!(top.op, Op::Page { section: s, .. } if s == section) {
                    self.redo.clear();
                    return;
                }
            }
        }
        self.push(Op::Page { section, page: old }, self.sel, self.sel, Kind::Page);
    }

    pub fn new_story(&mut self, paras: Vec<Paragraph>) -> StoryId {
        self.doc.add_story(paras)
    }

    pub fn find_objects(&self, mut pred: impl FnMut(&ObjectKind) -> bool) -> Vec<Pos> {
        let mut out = Vec::new();
        for (si, sec) in self.doc.sections.iter().enumerate() {
            for (pi, p) in sec.paras.iter().enumerate() {
                for (off, o) in p.objects_with_offsets() {
                    if pred(&o.kind) {
                        out.push(Pos::new(si, pi, off));
                    }
                }
            }
        }
        out
    }

    pub fn object_pos(&self, ptr: usize) -> Option<Pos> {
        let find = |p: &Paragraph| p.objects_with_offsets().find(|(_, o)| Arc::as_ptr(o) as usize == ptr).map(|x| x.0);
        for (si, sec) in self.doc.sections.iter().enumerate() {
            for (pi, p) in sec.paras.iter().enumerate() {
                if let Some(off) = find(p) {
                    return Some(Pos::new(si, pi, off));
                }
            }
        }
        for (k, st) in self.doc.stories.iter().enumerate() {
            for (pi, p) in st.paras.iter().enumerate() {
                if let Some(off) = find(p) {
                    return Some(Pos::in_story(StoryId(k as u32), pi, off));
                }
            }
        }
        None
    }

    pub fn story_anchor(&self, id: StoryId) -> Option<Pos> {
        let holds = |p: &Paragraph| p.objects_with_offsets().find(|(_, o)| o.stories().any(|s| s == id)).map(|x| x.0);
        for (si, sec) in self.doc.sections.iter().enumerate() {
            for (pi, p) in sec.paras.iter().enumerate() {
                if let Some(off) = holds(p) {
                    return Some(Pos::new(si, pi, off));
                }
            }
        }
        for (k, st) in self.doc.stories.iter().enumerate() {
            for (pi, p) in st.paras.iter().enumerate() {
                if let Some(off) = holds(p) {
                    return Some(Pos::in_story(StoryId(k as u32), pi, off));
                }
            }
        }
        None
    }

    pub fn cell_owner(&self, id: StoryId) -> Option<(Pos, usize)> {
        let at = self.story_anchor(id)?;
        let cell = self.table_at(at)?.cell_of(id)?;
        Some((at, cell))
    }

    pub fn drawing_owner(&self, id: StoryId) -> Option<(Pos, usize)> {
        let at = self.story_anchor(id)?;
        let d = self.drawing_at(at)?;
        let k = d.shapes.iter().position(|s| s.text.is_some_and(|t| t.story == id))?;
        Some((at, k))
    }

    pub fn caption_owner(&self, id: StoryId) -> Option<Pos> {
        let at = self.story_anchor(id)?;
        self.para_at(at).object_at(at.offset)?.caption.as_ref().filter(|c| c.story == id).map(|_| at)
    }

    pub fn table_at(&self, at: Pos) -> Option<&crate::Table> {
        self.para_at(at).object_at(at.offset)?.table.as_deref()
    }

    pub fn drawing_at(&self, at: Pos) -> Option<&crate::Drawing> {
        self.para_at(at).object_at(at.offset)?.drawing.as_deref()
    }

    pub fn insert_block_object(&mut self, obj: Arc<Object>) -> Pos {
        self.delete_selection();
        let c = self.sel.focus;
        let paras = self.paras_of(c);
        let last = c.para + 1 == paras.len();
        let p = paras[c.para].clone();
        let shape = p.shape_before(c.offset);
        let mut holder = Paragraph::new(shape, p.para_shape, p.style);
        holder.push_object(obj, shape);
        let empty = |src: &Paragraph| Paragraph::new(src.shape_at(src.len()), src.para_shape, src.style);
        let (out, at) = if p.is_empty() {
            let mut q = p.clone();
            q.insert_object(0, holder.objects()[0].clone(), shape);
            let tail = last.then(|| empty(&p));
            (std::iter::once(q).chain(tail).collect::<Vec<_>>(), c.para)
        } else if c.offset == 0 {
            holder.page_break = p.page_break;
            let mut q = p;
            q.page_break = false;
            (vec![holder, q], c.para)
        } else if c.offset == p.len() {
            let tail = last.then(|| empty(&p));
            (std::iter::once(p).chain(std::iter::once(holder)).chain(tail).collect(), c.para + 1)
        } else {
            let mut head = p;
            let tail = head.split_off(c.offset);
            (vec![head, holder, tail], c.para + 1)
        };
        let at = Pos { para: at, offset: 0, ..c };
        let after = Pos { offset: OBJECT_CHAR.len_utf8(), ..at };
        self.commit(flow_of(c), c.para..c.para + 1, out, Selection::caret(after), Kind::Other);
        at
    }

    pub fn select_all(&mut self) {
        let c = self.sel.focus;
        self.set_selection(Selection { anchor: self.flow_start(c), focus: self.flow_end(c) });
    }

    pub fn typing_shape(&self) -> u16 {
        let (a, b) = self.sel.ordered();
        let p = self.para_at(a);
        if a == b { self.pending.unwrap_or_else(|| p.shape_before(a.offset)) } else { p.shape_at(a.offset) }
    }

    pub fn current_para_shape(&self) -> u16 {
        self.para_at(self.sel.focus).para_shape
    }

    pub(crate) fn spans(&self, a: Pos, b: Pos) -> Vec<(Flow, usize, usize)> {
        if a.story.is_some() {
            return vec![(flow_of(a), a.para, b.para)];
        }
        (a.section..=b.section)
            .map(|s| {
                let p0 = if s == a.section { a.para } else { 0 };
                let p1 = if s == b.section { b.para } else { self.doc.sections[s].paras.len() - 1 };
                ((None, s), p0, p1)
            })
            .collect()
    }

    pub(crate) fn sel_range(flow: Flow, i: usize, p: &Paragraph, a: Pos, b: Pos) -> Range<usize> {
        let from = if (flow, i) == (flow_of(a), a.para) { a.offset } else { 0 };
        let to = if (flow, i) == (flow_of(b), b.para) { b.offset } else { p.len() };
        from..to
    }

    pub(crate) fn span_paras(&mut self, flow: Flow, p0: usize, p1: usize) -> Vec<Paragraph> {
        paras_mut(&mut self.doc, flow)[p0..=p1].to_vec()
    }

    pub fn apply_char_shape(&mut self, f: impl Fn(&mut CharShape)) {
        let (a, b) = self.sel.ordered();
        if a == b {
            let mut cs = self.doc.char_shape(self.typing_shape()).clone();
            f(&mut cs);
            let id = self.doc.intern_char_shape(cs);
            if self.para_at(a).is_empty() && self.para_at(a).shape_at(0) != id {
                let mut p = self.para_at(a).clone();
                p.map_shapes(0..0, |_| id);
                self.commit(flow_of(a), a.para..a.para + 1, vec![p], self.sel, Kind::Other);
            }
            self.pending = Some(id);
            return;
        }
        let undo_start = self.undo.len();
        for (flow, p0, p1) in self.spans(a, b) {
            let mut new = self.span_paras(flow, p0, p1);
            let mut map: HashMap<u16, u16> = HashMap::new();
            for (k, p) in new.iter().enumerate() {
                let r = Self::sel_range(flow, p0 + k, p, a, b);
                for (x, y, sh) in p.segments_iter() {
                    if p.is_empty() || (x < r.end && y > r.start) {
                        map.insert(sh, sh);
                    }
                }
            }
            for (old, to) in map.iter_mut() {
                let mut cs = self.doc.char_shape(*old).clone();
                f(&mut cs);
                *to = self.doc.intern_char_shape(cs);
            }
            if map.iter().all(|(k, v)| k == v) {
                continue;
            }
            for (k, p) in new.iter_mut().enumerate() {
                let r = Self::sel_range(flow, p0 + k, p, a, b);
                p.map_shapes(r, |sh| map.get(&sh).copied().unwrap_or(sh));
            }
            self.commit(flow, p0..p1 + 1, new, self.sel, Kind::Other);
        }
        self.merge_undo(undo_start);
    }

    pub fn apply_para_shape(&mut self, f: impl Fn(&mut ParaShape)) {
        let (a, b) = self.sel.ordered();
        let undo_start = self.undo.len();
        for (flow, p0, p1) in self.spans(a, b) {
            let mut new = self.span_paras(flow, p0, p1);
            let mut map: HashMap<u16, u16> = HashMap::new();
            let mut changed = false;
            for p in &mut new {
                let id = *map.entry(p.para_shape).or_insert_with(|| {
                    let mut ps = self.doc.para_shape(p.para_shape).clone();
                    f(&mut ps);
                    self.doc.intern_para_shape(ps)
                });
                changed |= id != p.para_shape;
                p.para_shape = id;
            }
            if changed {
                self.commit(flow, p0..p1 + 1, new, self.sel, Kind::Other);
            }
        }
        self.merge_undo(undo_start);
    }

    pub fn apply_style(&mut self, id: u16) {
        let Some(st) = self.doc.styles.get(id as usize).cloned() else { return };
        let (a, b) = self.sel.ordered();
        let undo_start = self.undo.len();
        for (flow, p0, p1) in self.spans(a, b) {
            let mut new = self.span_paras(flow, p0, p1);
            match st.kind {
                crate::StyleKind::Para => {
                    for p in &mut new {
                        p.para_shape = st.para_shape;
                        p.style = id;
                        let n = p.len();
                        p.map_shapes(0..n, |_| st.char_shape);
                    }
                }
                crate::StyleKind::Char => {
                    if a == b {
                        continue;
                    }
                    for (k, p) in new.iter_mut().enumerate() {
                        let r = Self::sel_range(flow, p0 + k, p, a, b);
                        p.map_shapes(r, |_| st.char_shape);
                    }
                }
            }
            self.commit(flow, p0..p1 + 1, new, self.sel, Kind::Other);
        }
        self.merge_undo(undo_start);
    }

    pub fn selected_text(&self) -> String {
        let (a, b) = self.sel.ordered();
        let mut out = String::new();
        for (n, (flow, p0, p1)) in self.spans(a, b).into_iter().enumerate() {
            let paras = match flow.0 {
                Some(id) => &self.doc.story(id).paras,
                None => &self.doc.sections[flow.1].paras,
            };
            for (i, p) in paras.iter().enumerate().take(p1 + 1).skip(p0) {
                if n > 0 || i > p0 {
                    out.push('\n');
                }
                let r = Self::sel_range(flow, i, p, a, b);
                out.extend(p.text()[r].chars().filter(|&c| c != OBJECT_CHAR));
            }
        }
        out
    }

    pub fn prev_grapheme(&self, p: Pos) -> Pos {
        if p.offset > 0 {
            let t = self.para_at(p).text();
            let n = t[..p.offset].graphemes(true).next_back().map_or(1, str::len);
            Pos { offset: p.offset - n, ..p }
        } else if p.para > 0 {
            let q = p.para - 1;
            Pos { para: q, offset: self.paras_of(p)[q].len(), ..p }
        } else if p.story.is_none() && p.section > 0 {
            let s = p.section - 1;
            let q = self.doc.sections[s].paras.len() - 1;
            Pos::new(s, q, self.para(s, q).len())
        } else {
            p
        }
    }

    pub fn next_grapheme(&self, p: Pos) -> Pos {
        let t = self.para_at(p).text();
        if p.offset < t.len() {
            let n = t[p.offset..].graphemes(true).next().map_or(1, str::len);
            Pos { offset: p.offset + n, ..p }
        } else if p.para + 1 < self.paras_of(p).len() {
            Pos { para: p.para + 1, offset: 0, ..p }
        } else if p.story.is_none() && p.section + 1 < self.doc.sections.len() {
            Pos::new(p.section + 1, 0, 0)
        } else {
            p
        }
    }

    fn is_blank(w: &str) -> bool {
        w.chars().all(char::is_whitespace)
    }

    pub fn prev_word(&self, p: Pos) -> Pos {
        if p.offset == 0 {
            return self.prev_grapheme(p);
        }
        let t = &self.para_at(p).text()[..p.offset];
        let off = t.split_word_bound_indices().rev().find(|(_, w)| !Self::is_blank(w)).map_or(0, |(i, _)| i);
        Pos { offset: off, ..p }
    }

    pub fn next_word(&self, p: Pos) -> Pos {
        let t = self.para_at(p).text();
        if p.offset >= t.len() {
            return self.next_grapheme(p);
        }
        let rest = &t[p.offset..];
        let off =
            rest.split_word_bound_indices().skip(1).find(|(_, w)| !Self::is_blank(w)).map_or(rest.len(), |(i, _)| i);
        Pos { offset: p.offset + off, ..p }
    }

    pub fn word_at(&self, p: Pos) -> (Pos, Pos) {
        let t = self.para_at(p).text();
        for (i, w) in t.split_word_bound_indices() {
            if p.offset < i + w.len() {
                return (Pos { offset: i, ..p }, Pos { offset: i + w.len(), ..p });
            }
        }
        (p, p)
    }

    pub fn para_bounds(&self, p: Pos) -> (Pos, Pos) {
        (Pos { offset: 0, ..p }, Pos { offset: self.para_at(p).len(), ..p })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor_with(lines: &[&str]) -> Editor {
        let mut ed = Editor::new(Document::new());
        ed.insert_text(&lines.join("\n"));
        ed.mark_saved();
        ed
    }

    fn texts(ed: &Editor) -> Vec<String> {
        ed.doc.sections[0].paras.iter().map(|p| p.text().to_string()).collect()
    }

    fn three_sections() -> Editor {
        let mut doc = Document::new();
        let p = |s: &str| Paragraph::from_text(s, 0, 0, 0);
        doc.sections = (0..3)
            .map(|k| crate::Section::new(crate::PageDef::a4(), vec![p(&format!("{k}가나")), p(&format!("{k}다라"))]))
            .collect();
        Editor::new(doc)
    }

    fn all_texts(ed: &Editor) -> Vec<Vec<String>> {
        ed.doc.sections.iter().map(|s| s.paras.iter().map(|p| p.text().to_string()).collect()).collect()
    }

    #[test]
    fn deleting_across_sections_joins_them_and_undoes_in_one_step() {
        let mut ed = three_sections();
        let before = all_texts(&ed);
        ed.set_selection(Selection { anchor: Pos::new(0, 0, "0가".len()), focus: Pos::new(2, 1, "2다".len()) });
        ed.delete_selection();
        assert_eq!(all_texts(&ed), vec![vec!["0가라".to_string()]]);
        assert_eq!(ed.caret(), Pos::new(0, 0, "0가".len()));
        assert!(ed.undo());
        assert_eq!(all_texts(&ed), before);
        assert!(ed.redo());
        assert_eq!(all_texts(&ed), vec![vec!["0가라".to_string()]]);
        ed.undo();
        ed.set_selection(Selection { anchor: Pos::new(1, 1, 0), focus: Pos::new(2, 0, 1) });
        ed.insert_text("X\nY");
        assert_eq!(all_texts(&ed), vec![vec!["0가나", "0다라"], vec!["1가나", "X", "Y가나", "2다라"]]);
    }

    #[test]
    fn formatting_across_sections_is_one_undo_step() {
        let mut ed = three_sections();
        ed.set_selection(Selection { anchor: Pos::new(0, 1, 0), focus: Pos::new(2, 0, 2) });
        ed.apply_char_shape(|c| c.bold = true);
        ed.apply_para_shape(|p| p.margin_left = 1000);
        assert!(ed.doc.char_shape(ed.doc.sections[1].paras[0].shape_at(0)).bold);
        assert!(ed.undo());
        assert_eq!(ed.doc.para_shape(ed.doc.sections[1].paras[0].para_shape).margin_left, 0);
        assert!(ed.doc.char_shape(ed.doc.sections[1].paras[0].shape_at(0)).bold);
        assert!(ed.undo());
        assert!(!ed.doc.char_shape(ed.doc.sections[1].paras[0].shape_at(0)).bold);
        assert!(!ed.doc.char_shape(ed.doc.sections[0].paras[1].shape_at(0)).bold);
        assert!(!ed.can_undo());
    }

    #[test]
    fn typing_and_undo_by_word() {
        let mut ed = Editor::new(Document::new());
        for c in ["안", "녕", " ", "하", "세", "요"] {
            ed.insert_text(c);
        }
        assert_eq!(texts(&ed), vec!["안녕 하세요"]);
        assert!(ed.undo());
        assert_eq!(texts(&ed), vec!["안녕 "]);
        assert!(ed.undo());
        assert_eq!(texts(&ed), vec![""]);
        assert!(ed.redo());
        assert!(ed.redo());
        assert_eq!(texts(&ed), vec!["안녕 하세요"]);
        assert_eq!(ed.caret(), Pos::new(0, 0, "안녕 하세요".len()));
    }

    #[test]
    fn split_merge_paragraphs() {
        let mut ed = editor_with(&["가나다"]);
        ed.set_selection(Selection::caret(Pos::new(0, 0, 3)));
        ed.split_paragraph();
        assert_eq!(texts(&ed), vec!["가", "나다"]);
        assert_eq!(ed.caret(), Pos::new(0, 1, 0));
        ed.backspace(false);
        assert_eq!(texts(&ed), vec!["가나다"]);
        assert_eq!(ed.caret(), Pos::new(0, 0, 3));
    }

    #[test]
    fn delete_across_paragraphs() {
        let mut ed = editor_with(&["첫째 줄", "둘째 줄", "셋째 줄"]);
        ed.set_selection(Selection { anchor: Pos::new(0, 0, 3), focus: Pos::new(0, 2, 6) });
        assert_eq!(ed.selected_text(), "째 줄\n둘째 줄\n셋째");
        ed.insert_text("X");
        assert_eq!(texts(&ed), vec!["첫X 줄"]);
        assert!(ed.is_modified());
        ed.undo();
        assert_eq!(texts(&ed), vec!["첫째 줄", "둘째 줄", "셋째 줄"]);
        assert!(!ed.is_modified());
    }

    #[test]
    fn paste_multiple_paragraphs() {
        let mut ed = editor_with(&["앞뒤"]);
        ed.set_selection(Selection::caret(Pos::new(0, 0, 3)));
        ed.insert_text("1\n2\n3");
        assert_eq!(texts(&ed), vec!["앞1", "2", "3뒤"]);
        assert_eq!(ed.caret(), Pos::new(0, 2, 1));
    }

    #[test]
    fn word_navigation() {
        let ed = editor_with(&["hello  world 한글"]);
        let p = Pos::new(0, 0, 0);
        assert_eq!(ed.next_word(p).offset, 7);
        assert_eq!(ed.next_word(Pos::new(0, 0, 7)).offset, 13);
        assert_eq!(ed.prev_word(Pos::new(0, 0, 13)).offset, 7);
        assert_eq!(ed.word_at(Pos::new(0, 0, 14)), (Pos::new(0, 0, 13), Pos::new(0, 0, 19)));
    }

    fn run_shapes(ed: &Editor, i: usize) -> Vec<(usize, bool)> {
        let p = &ed.doc.sections[0].paras[i];
        p.runs().iter().map(|r| (r.start, ed.doc.char_shape(r.shape).bold)).collect()
    }

    #[test]
    fn bold_selection_across_paragraphs_and_undo() {
        let mut ed = editor_with(&["가나다", "라마"]);
        let shapes_before = ed.doc.char_shapes.len();
        ed.set_selection(Selection { anchor: Pos::new(0, 0, 3), focus: Pos::new(0, 1, 3) });
        ed.apply_char_shape(|c| c.bold = true);
        assert_eq!(run_shapes(&ed, 0), vec![(0, false), (3, true)]);
        assert_eq!(run_shapes(&ed, 1), vec![(0, true), (3, false)]);
        assert_eq!(ed.selection(), Selection { anchor: Pos::new(0, 0, 3), focus: Pos::new(0, 1, 3) });
        assert_eq!(ed.doc.char_shapes.len(), shapes_before + 1);
        ed.undo();
        assert_eq!(run_shapes(&ed, 0), vec![(0, false)]);
        assert_eq!(run_shapes(&ed, 1), vec![(0, false)]);
    }

    #[test]
    fn pending_shape_applies_to_next_typing_only() {
        let mut ed = editor_with(&["가"]);
        ed.set_selection(Selection::caret(ed.doc_end()));
        ed.apply_char_shape(|c| c.height = 2000);
        ed.insert_text("나");
        let p = &ed.doc.sections[0].paras[0];
        assert_eq!(ed.doc.char_shape(p.shape_at(3)).height, 2000);
        ed.set_selection(Selection::caret(Pos::new(0, 0, 3)));
        ed.apply_char_shape(|c| c.italic = true);
        ed.set_selection(Selection::caret(Pos::new(0, 0, 0)));
        ed.insert_text("X");
        let p = &ed.doc.sections[0].paras[0];
        assert!(!ed.doc.char_shape(p.shape_at(0)).italic);
    }

    #[test]
    fn para_shape_applies_to_touched_paragraphs() {
        let mut ed = editor_with(&["하나", "둘", "셋"]);
        ed.set_selection(Selection { anchor: Pos::new(0, 0, 3), focus: Pos::new(0, 1, 0) });
        ed.apply_para_shape(|p| p.align = crate::Align::Center);
        let aligns: Vec<_> = ed.doc.sections[0].paras.iter().map(|p| ed.doc.para_shape(p.para_shape).align).collect();
        assert_eq!(aligns, vec![crate::Align::Center, crate::Align::Center, crate::Align::Justify]);
        assert!(ed.is_modified());
        ed.undo();
        assert!(!ed.is_modified());
    }

    #[test]
    fn page_break_and_sanitized_paste() {
        let mut ed = editor_with(&["앞뒤"]);
        ed.set_selection(Selection::caret(Pos::new(0, 0, 3)));
        ed.insert_page_break();
        assert!(ed.doc.sections[0].paras[1].page_break);
        ed.undo();
        assert_eq!(texts(&ed), vec!["앞뒤"]);
        ed.redo();
        assert!(ed.doc.sections[0].paras[1].page_break);
        ed.insert_text("a\r\nb\u{FFFC}\u{7}c");
        assert_eq!(texts(&ed), vec!["앞", "a", "bc뒤"]);
    }

    #[test]
    fn grapheme_backspace_hangul() {
        let mut ed = editor_with(&["한글"]);
        ed.set_selection(Selection::caret(ed.doc_end()));
        ed.backspace(false);
        assert_eq!(texts(&ed), vec!["한"]);
    }

    #[test]
    fn editing_inside_a_story_and_undo() {
        let mut ed = editor_with(&["본문"]);
        let id = ed.new_story(vec![]);
        ed.set_selection(Selection::caret(Pos::new(0, 0, "본문".len())));
        ed.insert_object(Arc::new(Object::new(ObjectKind::Note { endnote: false, story: id })));
        assert_eq!(ed.para(0, 0).objects().len(), 1);
        assert_eq!(ed.story_anchor(id), Some(Pos::new(0, 0, "본문".len())));

        ed.set_selection(Selection::caret(Pos::in_story(id, 0, 0)));
        ed.insert_text("각주\n둘째");
        assert_eq!(ed.doc.story(id).paras.len(), 2);
        assert_eq!(ed.prev_grapheme(Pos::in_story(id, 0, 0)), Pos::in_story(id, 0, 0));
        ed.select_all();
        assert_eq!(ed.selected_text(), "각주\n둘째");
        ed.set_selection(Selection { anchor: Pos::new(0, 0, 0), focus: Pos::in_story(id, 0, 3) });
        assert!(ed.selection().is_collapsed());

        ed.undo();
        assert_eq!(ed.doc.story(id).paras.len(), 1);
        assert_eq!(ed.caret(), Pos::in_story(id, 0, 0));
        ed.undo();
        assert!(ed.para(0, 0).objects().is_empty());
        assert!(!ed.is_modified());
    }

    #[test]
    fn table_insert_merge_and_undo() {
        let mut ed = editor_with(&["앞 문장"]);
        ed.set_selection(Selection::caret(Pos::new(0, 0, "앞 문장".len())));
        let t = crate::Table::new(2, 2, 20000, 1, || ed.new_story(Vec::new()));
        let ids: Vec<StoryId> = t.stories().collect();
        let at = ed.insert_block_object(Arc::new(Object::new_table(t)));
        assert_eq!(at, Pos::new(0, 1, 0));
        assert_eq!(ed.doc.sections[0].paras.len(), 3);
        assert_eq!(ed.story_anchor(ids[3]), Some(at));
        assert_eq!(ed.cell_owner(ids[3]), Some((at, 3)));
        for (k, id) in ids.iter().enumerate() {
            ed.set_selection(Selection::caret(Pos::in_story(*id, 0, 0)));
            ed.insert_text(&format!("칸{k}"));
        }
        let table = ed.table_at(at).unwrap().clone();
        let (merged, gone) = table.merge(0, 0, 0, 1).unwrap();
        assert_eq!(gone, vec![ids[1]]);
        let mut paras = ed.doc.story(ids[0]).paras.clone();
        paras.extend(ed.doc.story(ids[1]).paras.iter().cloned());
        let obj = ed.para_at(at).object_at(at.offset).unwrap().with_table(merged);
        ed.replace_object_with_stories(at, Arc::new(obj), vec![(ids[0], paras)], Selection::caret(Pos::in_story(ids[0], 0, 0)));
        assert_eq!(ed.table_at(at).unwrap().cells.len(), 3);
        assert_eq!(ed.doc.story(ids[0]).paras.len(), 2);
        assert_eq!(ed.caret(), Pos::in_story(ids[0], 0, 0));
        ed.undo();
        assert_eq!(ed.table_at(at).unwrap().cells.len(), 4);
        assert_eq!(ed.doc.story(ids[0]).paras.len(), 1);
        assert_eq!(ed.doc.story(ids[0]).paras[0].text(), "칸0");
        ed.redo();
        assert_eq!(ed.table_at(at).unwrap().cells.len(), 3);
        assert_eq!(ed.doc.story(ids[0]).paras[1].text(), "칸1");
    }

    #[test]
    fn find_and_replace_across_body_and_table_cells() {
        use crate::FindOpts;
        let mut ed = editor_with(&["가나 Abc 가나", "둘째 abc"]);
        ed.set_selection(Selection::caret(Pos::new(0, 0, "가나 Abc 가나".len())));
        let t = crate::Table::new(1, 2, 20000, 1, || ed.new_story(Vec::new()));
        let ids: Vec<StoryId> = t.stories().collect();
        ed.insert_block_object(Arc::new(Object::new_table(t)));
        for (k, id) in ids.iter().enumerate() {
            ed.set_selection(Selection::caret(Pos::in_story(*id, 0, 0)));
            ed.insert_text(if k == 0 { "칸 가나" } else { "ABC 끝" });
        }
        let all = ed.find_all("abc", FindOpts::default());
        assert_eq!(all.len(), 3, "{all:?}");
        assert_eq!(all[0].0, Pos::new(0, 0, "가나 ".len()));
        assert_eq!(all[1].0.story, Some(ids[1]));
        assert_eq!(all[2].0, Pos::new(0, 2, "둘째 ".len()));
        assert_eq!(ed.find_all("abc", FindOpts { case: true }).len(), 1);
        assert_eq!(ed.find_all("가나", FindOpts::default()).len(), 3);
        assert_eq!(ed.replace_all("가나", "하나둘", FindOpts::default()), 3);
        assert_eq!(ed.doc.story(ids[0]).paras[0].text(), "칸 하나둘");
        assert_eq!(texts(&ed)[0], "하나둘 Abc 하나둘");
        assert!(ed.undo());
        assert_eq!(ed.doc.story(ids[0]).paras[0].text(), "칸 가나");
        assert_eq!(texts(&ed)[0], "가나 Abc 가나");
        assert!(ed.find_all("", FindOpts::default()).is_empty());
    }

    #[test]
    fn applying_a_paragraph_style_sets_shapes_and_undoes_in_one_step() {
        let mut ed = editor_with(&["가나", "다라"]);
        let ps = ed.doc.intern_para_shape(ParaShape { align: crate::Align::Center, ..ParaShape::default() });
        let cs = ed.doc.intern_char_shape(CharShape { bold: true, height: 1600, ..CharShape::default() });
        let before = (ed.para(0, 0).para_shape, ed.para(0, 0).shape_at(0));
        ed.doc.styles.push(crate::Style {
            name: "제목".into(),
            eng_name: "Title".into(),
            kind: crate::StyleKind::Para,
            para_shape: ps,
            char_shape: cs,
            next_style: 0,
        });
        let id = (ed.doc.styles.len() - 1) as u16;
        ed.select_all();
        ed.apply_style(id);
        for p in 0..2 {
            assert_eq!((ed.para(0, p).style, ed.para(0, p).para_shape, ed.para(0, p).shape_at(0)), (id, ps, cs));
        }
        assert!(ed.undo());
        assert_eq!((ed.para(0, 1).para_shape, ed.para(0, 1).shape_at(0)), before);
        ed.doc.styles.push(crate::Style {
            name: "강조".into(),
            eng_name: "Emph".into(),
            kind: crate::StyleKind::Char,
            para_shape: 0,
            char_shape: cs,
            next_style: 0,
        });
        let cid = (ed.doc.styles.len() - 1) as u16;
        ed.set_selection(Selection { anchor: Pos::new(0, 0, 0), focus: Pos::new(0, 0, "가".len()) });
        ed.apply_style(cid);
        assert_eq!(ed.para(0, 0).shape_at(0), cs);
        assert_eq!(ed.para(0, 0).shape_at("가".len()), before.1);
    }

    #[test]
    fn replace_range_moves_caret_and_keeps_shape() {
        let mut ed = editor_with(&["가나다라"]);
        ed.set_selection(Selection { anchor: Pos::new(0, 0, "가".len()), focus: Pos::new(0, 0, "가나".len()) });
        ed.apply_char_shape(|c| c.bold = true);
        ed.replace_range(Pos::new(0, 0, "가".len()), Pos::new(0, 0, "가나".len()), "XY\nZ");
        assert_eq!(texts(&ed), vec!["가XY\nZ다라"]);
        assert_eq!(ed.caret(), Pos::new(0, 0, "가XY\nZ".len()));
        ed.replace_range(Pos::new(0, 0, 0), Pos::new(0, 0, "가".len()), "");
        assert_eq!(texts(&ed), vec!["XY\nZ다라"]);
    }

    #[test]
    fn grouped_changes_undo_in_one_step() {
        let mut ed = editor_with(&["본문"]);
        let a = ed.new_story(vec![Paragraph::from_text("가", 0, 0, 0)]);
        let b = ed.new_story(vec![Paragraph::from_text("나", 0, 0, 0)]);
        ed.group(|ed| {
            for id in [a, b] {
                let start = Pos::in_story(id, 0, 0);
                ed.set_selection(Selection { anchor: start, focus: ed.flow_end(start) });
                ed.apply_char_shape(|c| c.bold = true);
            }
        });
        let bold = |ed: &Editor, id| ed.doc.char_shape(ed.doc.story(id).paras[0].shape_at(0)).bold;
        assert!(bold(&ed, a) && bold(&ed, b));
        ed.undo();
        assert!(!bold(&ed, a) && !bold(&ed, b));
        ed.redo();
        assert!(bold(&ed, a) && bold(&ed, b));
    }

    #[test]
    fn page_setup_is_undoable_and_coalesced() {
        let mut ed = editor_with(&["가"]);
        let orig = ed.doc.sections[0].page;
        let mut p = orig;
        p.margin.left += 100;
        ed.set_page(0, p);
        p.margin.left += 100;
        ed.set_page(0, p);
        p.landscape = true;
        ed.set_page(0, p);
        assert!(ed.is_modified());
        ed.undo();
        assert_eq!(ed.doc.sections[0].page, orig);
        assert!(!ed.is_modified());
        ed.redo();
        assert_eq!(ed.doc.sections[0].page, p);
        ed.seal();
        let mut q = p;
        q.margin.top += 10;
        ed.set_page(0, q);
        ed.undo();
        assert_eq!(ed.doc.sections[0].page, p);
    }

    #[test]
    fn rolling_back_an_emptied_new_story_leaves_no_trace() {
        let mut ed = editor_with(&["본문"]);
        let orig = ed.doc.sections[0].page;
        ed.set_selection(Selection::caret(Pos::new(0, 0, "본문".len())));
        let mark = ed.history_serial();
        let mut p = orig;
        p.margin.top -= 500;
        p.margin.header += 500;
        ed.set_page(0, p);
        let id = ed.new_story(vec![]);
        ed.insert_object_at(Pos::new(0, 0, 0), Arc::new(Object::new(ObjectKind::HeaderFooter {
            footer: false,
            pages: crate::PageSide::Both,
            story: id,
        })));
        let created = ed.history_serial();
        ed.set_selection(Selection::caret(Pos::in_story(id, 0, 0)));
        ed.insert_text("머리");
        ed.backspace(false);
        ed.backspace(false);
        assert!(ed.is_modified());
        assert!(ed.rollback_story(mark, created, id));
        assert!(ed.para(0, 0).objects().is_empty());
        assert_eq!(ed.doc.sections[0].page, orig);
        assert!(!ed.is_modified());
        assert!(!ed.can_redo());

        let mark = ed.history_serial();
        let id = ed.new_story(vec![]);
        ed.insert_object_at(Pos::new(0, 0, 0), Arc::new(Object::new(ObjectKind::Note { endnote: false, story: id })));
        let created = ed.history_serial();
        ed.set_selection(Selection::caret(Pos::new(0, 0, 0)));
        ed.insert_text("가");
        assert!(!ed.rollback_story(mark, created, id));
        assert_eq!(ed.para(0, 0).objects().len(), 1);
    }
}
