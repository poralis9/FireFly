use rustybuzz::ttf_parser::GlyphId;

use crate::font::{FontSystem, Resolved};

mod k {
    pub const ASC: f32 = 0.8385;
    pub const DESC: f32 = 0.1365;
    pub const AXIS: f32 = 0.36;
    pub const SCRIPT: f32 = 0.7;
    pub const SUP_UP: f32 = 0.448;
    pub const SUP_DROP: f32 = 0.428;
    pub const SUB_DOWN: f32 = 0.233;
    pub const RULE: f32 = 0.04;
    pub const FRAC_GAP: f32 = 0.15;
    pub const FRAC_PAD: f32 = 0.25;
    pub const ATOP_GAP: f32 = 0.097;
    pub const ATOP_PAD: f32 = 0.28;
    pub const BIN: f32 = 0.1645;
    pub const REL: f32 = 0.2345;
    pub const FUNC: f32 = 0.12;
    pub const PUNCT: f32 = 0.08;
    pub const BIN_W: f32 = 0.776;
    pub const CDOT_W: f32 = 0.721;
    pub const LIM_SCALE: f32 = 1.2;
    pub const LIM_GAP: f32 = 0.13;
    pub const SUM_SCALE: f32 = 1.35;
    pub const SUM_MID: f32 = 0.351;
    pub const INT_SCALE: f32 = 1.9;
    pub const INT_MID: f32 = 0.305;
    pub const BIGOP: f32 = 0.29;
    pub const INT_SUP: f32 = 0.245;
    pub const INT_SUB: f32 = 0.237;
    pub const INT_KERN: f32 = 0.15;
    pub const ROW_GAP: f32 = 0.15;
    pub const COL_GAP: f32 = 0.2;
    pub const CASES_GAP: f32 = 0.33;
    pub const ROOT_GAP: f32 = 0.15;
    pub const ROOT_W: f32 = 0.845;
    pub const PAREN_W: f32 = 0.375;
    pub const BRACKET_W: f32 = 0.525;
    pub const BAR_W: f32 = 0.45;
    pub const ACCENT_H: f32 = 0.203;
    pub const ACCENT_W: f32 = 0.105;
    pub const SPACE: f32 = 0.5;
    pub const THIN: f32 = 0.125;
}

#[derive(Clone, Debug)]
pub enum EqItem {
    Glyph { font: Resolved, id: u16, x: f32, y: f32, size: f32, text: String },
    Rect { x0: f32, y0: f32, x1: f32, y1: f32 },
    Line { pts: Vec<(f32, f32)>, width: f32 },
    Fill { pts: Vec<(f32, f32)> },
}

#[derive(Clone, Debug, Default)]
pub struct EqLayout {
    pub width: f32,
    pub ascent: f32,
    pub descent: f32,
    pub items: Vec<EqItem>,
}

impl EqLayout {
    pub fn height(&self) -> f32 {
        self.ascent + self.descent
    }
}

pub fn layout_equation(fonts: &mut FontSystem, script: &str, size: f32) -> EqLayout {
    let toks = tokenize(script);
    let mut p = Parser { toks, pos: 0, style: Style::Italic };
    let node = p.parse_seq(&|_| false);
    let mut e = Engine::new(fonts);
    let b = e.layout(&node, size.max(1.0), size.max(1.0));
    let (asc, desc) = (b.asc.max(k::ASC * size), b.desc.max(k::DESC * size));
    EqLayout { width: b.w, ascent: asc, descent: desc, items: b.items }
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Word(String),
    Num(String),
    Sym(&'static str),
    Ch(char),
    Quote(String),
    Open,
    Close,
    Sup,
    Sub,
    Amp,
    Row,
    Space(f32),
}

const MULTI: &[&str] = &["<=>", "<->", "...", "->", "<-", "=>", "<=", ">=", "!=", "==", "+-", "-+", "<<", ">>"];

fn tokenize(s: &str) -> Vec<Tok> {
    let cs: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c.is_ascii_alphabetic() {
            let st = i;
            while i < cs.len() && cs[i].is_ascii_alphabetic() {
                i += 1;
            }
            out.push(Tok::Word(cs[st..i].iter().collect()));
            continue;
        }
        if c.is_ascii_digit() || (c == '.' && cs.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            let st = i;
            while i < cs.len() && (cs[i].is_ascii_digit() || cs[i] == '.') {
                i += 1;
            }
            out.push(Tok::Num(cs[st..i].iter().collect()));
            continue;
        }
        if c == '"' {
            let st = i + 1;
            i += 1;
            while i < cs.len() && cs[i] != '"' {
                i += 1;
            }
            out.push(Tok::Quote(cs[st..i.min(cs.len())].iter().collect()));
            i += 1;
            continue;
        }
        let t = match c {
            '{' => Some(Tok::Open),
            '}' => Some(Tok::Close),
            '^' => Some(Tok::Sup),
            '_' => Some(Tok::Sub),
            '&' => Some(Tok::Amp),
            '#' => Some(Tok::Row),
            '~' => Some(Tok::Space(k::SPACE)),
            '`' => Some(Tok::Space(k::THIN)),
            _ => None,
        };
        if let Some(t) = t {
            out.push(t);
            i += 1;
            continue;
        }
        let rest: String = cs[i..(i + 3).min(cs.len())].iter().collect();
        if let Some(m) = MULTI.iter().find(|m| rest.starts_with(**m)) {
            out.push(Tok::Sym(m));
            i += m.chars().count();
            continue;
        }
        out.push(Tok::Ch(c));
        i += 1;
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Style {
    Italic,
    Roman,
    Bold,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Ord,
    Bin,
    Rel,
    Punct,
    Open,
    Close,
    BigOp,
    Func,
    Space,
}

impl Class {
    fn stops_fraction(self) -> bool {
        matches!(self, Class::Rel | Class::BigOp | Class::Func | Class::Punct)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Accent {
    Bar,
    Vec,
    Dyad,
    Hat,
    Check,
    Tilde,
    Dot,
    Ddot,
    Acute,
    Grave,
    Arch,
    Under,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mat {
    Plain,
    Paren,
    Bracket,
    Bar,
    Cases,
    Pile(Align),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Align {
    Center,
    Left,
    Right,
}

#[derive(Clone, Debug)]
enum Node {
    Row(Vec<Node>),
    Text { s: String, style: Style, class: Class },
    Space(f32),
    Frac { num: Box<Node>, den: Box<Node>, bar: bool },
    Root { index: Option<Box<Node>>, body: Box<Node> },
    Scripts { base: Box<Node>, sub: Option<Box<Node>>, sup: Option<Box<Node>> },
    Limits { base: Box<Node>, under: Option<Box<Node>>, over: Option<Box<Node>> },
    BigOp { c: char, integral: bool },
    Fence { left: char, right: char, body: Box<Node> },
    Matrix { rows: Vec<Vec<Node>>, kind: Mat },
    Accent { kind: Accent, body: Box<Node> },
    Not(Box<Node>),
}

impl Node {
    fn class(&self) -> Class {
        match self {
            Node::Text { class, .. } => *class,
            Node::Space(_) => Class::Space,
            Node::BigOp { .. } => Class::BigOp,
            Node::Limits { base, .. } | Node::Scripts { base, .. } => match base.class() {
                Class::BigOp => Class::BigOp,
                Class::Func => Class::Func,
                _ => Class::Ord,
            },
            Node::Row(v) if v.len() == 1 => v[0].class(),
            _ => Class::Ord,
        }
    }

    fn is_italic(&self) -> bool {
        match self {
            Node::Text { style, s, .. } => *style == Style::Italic && s.chars().last().is_some_and(char::is_alphabetic),
            Node::Row(v) => v.last().is_some_and(Node::is_italic),
            _ => false,
        }
    }

    fn empty() -> Node {
        Node::Row(Vec::new())
    }
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
    style: Style,
}

fn is_word(t: &Tok, w: &str) -> bool {
    matches!(t, Tok::Word(x) if x.eq_ignore_ascii_case(w))
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn next(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.pos).cloned();
        if t.is_some() {
            self.pos += 1;
        }
        t
    }

    fn parse_seq(&mut self, stop: &dyn Fn(&Tok) -> bool) -> Node {
        let saved = self.style;
        let mut items: Vec<Node> = Vec::new();
        while let Some(t) = self.peek().cloned() {
            if stop(&t) {
                break;
            }
            if is_word(&t, "over") || is_word(&t, "atop") {
                self.pos += 1;
                let cut = items.iter().rposition(|n| n.class().stops_fraction()).map_or(0, |i| i + 1);
                let num: Vec<Node> = items.drain(cut..).collect();
                let mut den = Vec::new();
                let mut after = None;
                while let Some(t) = self.peek().cloned() {
                    if stop(&t) || t == Tok::Close || is_word(&t, "over") || is_word(&t, "atop") {
                        break;
                    }
                    if let Some(kind) = script_kind(&t) {
                        self.pos += 1;
                        let arg = self.parse_atom();
                        attach(&mut den, kind, arg);
                        continue;
                    }
                    let n = self.parse_atom();
                    if n.class().stops_fraction() {
                        after = Some(n);
                        break;
                    }
                    den.push(n);
                }
                let one = |mut v: Vec<Node>| if v.len() == 1 { v.pop().unwrap_or_else(Node::empty) } else { Node::Row(v) };
                items.push(Node::Frac { num: Box::new(one(num)), den: Box::new(one(den)), bar: is_word(&t, "over") });
                items.extend(after);
                continue;
            }
            if let Some(kind) = script_kind(&t) {
                self.pos += 1;
                let arg = self.parse_atom();
                attach(&mut items, kind, arg);
                continue;
            }
            if t == Tok::Close {
                self.pos += 1;
                continue;
            }
            let n = self.parse_atom();
            items.push(n);
        }
        self.style = saved;
        if items.len() == 1 { items.pop().unwrap_or_else(Node::empty) } else { Node::Row(items) }
    }

    fn parse_group(&mut self) -> Node {
        let n = self.parse_seq(&|t| *t == Tok::Close);
        if self.peek() == Some(&Tok::Close) {
            self.pos += 1;
        }
        n
    }

    fn parse_atom(&mut self) -> Node {
        let Some(t) = self.next() else { return Node::empty() };
        match t {
            Tok::Open => self.parse_group(),
            Tok::Num(s) => {
                let style = if self.style == Style::Bold { Style::Bold } else { Style::Roman };
                Node::Text { s, style, class: Class::Ord }
            }
            Tok::Quote(s) => Node::Text { s, style: Style::Roman, class: Class::Ord },
            Tok::Space(e) => Node::Space(e),
            Tok::Sym(s) => sym_node(s),
            Tok::Ch(c) => self.char_node(c),
            Tok::Word(w) => self.word(&w),
            Tok::Close | Tok::Amp | Tok::Row | Tok::Sup | Tok::Sub => Node::empty(),
        }
    }

    fn char_node(&self, c: char) -> Node {
        let (s, class) = match c {
            '+' => ("+".to_string(), Class::Bin),
            '-' => ("\u{2212}".to_string(), Class::Bin),
            '*' => ("\u{2217}".to_string(), Class::Bin),
            '=' | '<' | '>' => (c.to_string(), Class::Rel),
            ',' | ';' => (c.to_string(), Class::Punct),
            '(' | '[' => (c.to_string(), Class::Open),
            ')' | ']' | '!' => (c.to_string(), Class::Close),
            '\'' => ("\u{2032}".to_string(), Class::Ord),
            _ => (c.to_string(), Class::Ord),
        };
        let style = if c.is_alphabetic() && !c.is_ascii() {
            Style::Roman
        } else if c.is_ascii_punctuation() || !c.is_alphanumeric() {
            Style::Roman
        } else {
            self.style
        };
        Node::Text { s, style, class }
    }

    fn word(&mut self, w: &str) -> Node {
        let lw = w.to_ascii_lowercase();
        match lw.as_str() {
            "sqrt" => {
                let body = self.parse_atom();
                return Node::Root { index: None, body: Box::new(body) };
            }
            "root" => {
                let index = self.parse_atom();
                if self.peek().is_some_and(|t| is_word(t, "of")) {
                    self.pos += 1;
                }
                let body = self.parse_atom();
                return Node::Root { index: Some(Box::new(index)), body: Box::new(body) };
            }
            "left" => {
                let left = self.delim();
                let body = self.parse_seq(&|t| is_word(t, "right"));
                let right = if self.peek().is_some_and(|t| is_word(t, "right")) {
                    self.pos += 1;
                    self.delim()
                } else {
                    '.'
                };
                return Node::Fence { left, right, body: Box::new(body) };
            }
            "right" => return Node::empty(),
            "matrix" | "pmatrix" | "bmatrix" | "dmatrix" | "cases" | "pile" | "lpile" | "rpile" | "eqalign" => {
                let kind = match lw.as_str() {
                    "pmatrix" => Mat::Paren,
                    "bmatrix" => Mat::Bracket,
                    "dmatrix" => Mat::Bar,
                    "cases" => Mat::Cases,
                    "pile" => Mat::Pile(Align::Center),
                    "lpile" => Mat::Pile(Align::Left),
                    "rpile" => Mat::Pile(Align::Right),
                    _ => Mat::Plain,
                };
                return Node::Matrix { rows: self.cells(), kind };
            }
            "rm" => {
                self.style = Style::Roman;
                return Node::empty();
            }
            "it" => {
                self.style = Style::Italic;
                return Node::empty();
            }
            "bold" => {
                self.style = Style::Bold;
                return Node::empty();
            }
            "not" => {
                let body = self.parse_atom();
                return Node::Not(Box::new(body));
            }
            _ => {}
        }
        if let Some(kind) = accent_of(&lw) {
            let body = self.parse_atom();
            return Node::Accent { kind, body: Box::new(body) };
        }
        if let Some((c, integral)) = big_op(&lw) {
            return Node::BigOp { c, integral };
        }
        if FUNCS.contains(&lw.as_str()) {
            return Node::Text { s: lw, style: Style::Roman, class: Class::Func };
        }
        if let Some(g) = greek(w) {
            let style = if self.style == Style::Roman { Style::Roman } else { Style::Italic };
            return Node::Text { s: g.to_string(), style, class: Class::Ord };
        }
        if let Some((c, class)) = symbol_word(w, &lw) {
            return Node::Text { s: c.to_string(), style: Style::Roman, class };
        }
        Node::Text { s: w.to_string(), style: self.style, class: Class::Ord }
    }

    fn delim(&mut self) -> char {
        match self.next() {
            Some(Tok::Ch(c)) => match c {
                '(' | ')' | '[' | ']' | '|' | '<' | '>' | '/' | '.' => c,
                _ => '.',
            },
            Some(Tok::Open) => '{',
            Some(Tok::Close) => '}',
            Some(Tok::Word(w)) => match w.to_ascii_lowercase().as_str() {
                "lbrace" => '{',
                "rbrace" => '}',
                "langle" => '<',
                "rangle" => '>',
                "lfloor" => '⌊',
                "rfloor" => '⌋',
                "lceil" => '⌈',
                "rceil" => '⌉',
                "vert" => '|',
                "dline" => '‖',
                _ => '.',
            },
            Some(Tok::Sym("<<")) => '<',
            _ => '.',
        }
    }

    fn cells(&mut self) -> Vec<Vec<Node>> {
        if self.peek() != Some(&Tok::Open) {
            return vec![vec![self.parse_atom()]];
        }
        self.pos += 1;
        let mut rows = vec![Vec::new()];
        loop {
            let cell = self.parse_seq(&|t| matches!(t, Tok::Close | Tok::Amp | Tok::Row));
            if let Some(r) = rows.last_mut() {
                r.push(cell);
            }
            match self.next() {
                Some(Tok::Amp) => {}
                Some(Tok::Row) => rows.push(Vec::new()),
                _ => break,
            }
        }
        rows
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScriptKind {
    Sup,
    Sub,
    From,
    To,
}

fn script_kind(t: &Tok) -> Option<ScriptKind> {
    match t {
        Tok::Sup => Some(ScriptKind::Sup),
        Tok::Sub => Some(ScriptKind::Sub),
        _ if is_word(t, "sup") => Some(ScriptKind::Sup),
        _ if is_word(t, "sub") => Some(ScriptKind::Sub),
        _ if is_word(t, "from") => Some(ScriptKind::From),
        _ if is_word(t, "to") => Some(ScriptKind::To),
        _ => None,
    }
}

fn attach(items: &mut Vec<Node>, kind: ScriptKind, arg: Node) {
    let base = items.pop().unwrap_or_else(Node::empty);
    let limits = |b: &Node| match b {
        Node::BigOp { integral, .. } => !integral,
        Node::Text { class: Class::Func, s, .. } => s == "lim" || s == "max" || s == "min",
        _ => false,
    };
    let under = matches!(kind, ScriptKind::Sub | ScriptKind::From);
    let wants_limits = matches!(kind, ScriptKind::From | ScriptKind::To) || limits(&base);
    let n = match base {
        Node::Limits { base, under: mut u, over: mut o } => {
            if under { u = Some(Box::new(arg)) } else { o = Some(Box::new(arg)) }
            Node::Limits { base, under: u, over: o }
        }
        Node::Scripts { base, mut sub, mut sup } if !wants_limits || matches!(*base, Node::BigOp { integral: true, .. }) => {
            if under { sub = Some(Box::new(arg)) } else { sup = Some(Box::new(arg)) }
            Node::Scripts { base, sub, sup }
        }
        b if wants_limits && !matches!(b, Node::BigOp { integral: true, .. }) => {
            let a = Some(Box::new(arg));
            if under {
                Node::Limits { base: Box::new(b), under: a, over: None }
            } else {
                Node::Limits { base: Box::new(b), under: None, over: a }
            }
        }
        b => {
            let a = Some(Box::new(arg));
            if under {
                Node::Scripts { base: Box::new(b), sub: a, sup: None }
            } else {
                Node::Scripts { base: Box::new(b), sub: None, sup: a }
            }
        }
    };
    items.push(n);
}

const FUNCS: &[&str] = &[
    "sin", "cos", "tan", "cot", "sec", "csc", "arcsin", "arccos", "arctan", "sinh", "cosh", "tanh", "coth", "log", "ln",
    "lg", "exp", "det", "dim", "ker", "hom", "arg", "gcd", "lcm", "max", "min", "mod", "lim", "liminf", "limsup", "sgn",
];

fn accent_of(lw: &str) -> Option<Accent> {
    Some(match lw {
        "bar" | "overline" => Accent::Bar,
        "vec" => Accent::Vec,
        "dyad" => Accent::Dyad,
        "hat" => Accent::Hat,
        "check" => Accent::Check,
        "tilde" => Accent::Tilde,
        "dot" => Accent::Dot,
        "ddot" => Accent::Ddot,
        "acute" => Accent::Acute,
        "grave" => Accent::Grave,
        "arch" => Accent::Arch,
        "under" | "underline" => Accent::Under,
        _ => return None,
    })
}

fn big_op(lw: &str) -> Option<(char, bool)> {
    Some(match lw {
        "sum" => ('∑', false),
        "prod" => ('∏', false),
        "coprod" => ('∐', false),
        "inter" | "bigcap" => ('⋂', false),
        "union" | "bigcup" => ('⋃', false),
        "int" => ('∫', true),
        "dint" => ('∬', true),
        "tint" => ('∭', true),
        "oint" => ('∮', true),
        "odint" => ('∯', true),
        "otint" => ('∰', true),
        _ => return None,
    })
}

const GREEK: &[(&str, char, char)] = &[
    ("alpha", 'α', 'Α'),
    ("beta", 'β', 'Β'),
    ("gamma", 'γ', 'Γ'),
    ("delta", 'δ', 'Δ'),
    ("epsilon", 'ϵ', 'Ε'),
    ("zeta", 'ζ', 'Ζ'),
    ("eta", 'η', 'Η'),
    ("theta", 'θ', 'Θ'),
    ("iota", 'ι', 'Ι'),
    ("kappa", 'κ', 'Κ'),
    ("lambda", 'λ', 'Λ'),
    ("mu", 'μ', 'Μ'),
    ("nu", 'ν', 'Ν'),
    ("xi", 'ξ', 'Ξ'),
    ("omicron", 'ο', 'Ο'),
    ("pi", 'π', 'Π'),
    ("rho", 'ρ', 'Ρ'),
    ("sigma", 'σ', 'Σ'),
    ("tau", 'τ', 'Τ'),
    ("upsilon", 'υ', 'Υ'),
    ("phi", 'ϕ', 'Φ'),
    ("chi", 'χ', 'Χ'),
    ("psi", 'ψ', 'Ψ'),
    ("omega", 'ω', 'Ω'),
    ("varepsilon", 'ε', 'Ε'),
    ("vartheta", 'ϑ', 'Θ'),
    ("varphi", 'φ', 'Φ'),
    ("varpi", 'ϖ', 'Π'),
    ("varsigma", 'ς', 'Σ'),
];

fn greek(w: &str) -> Option<char> {
    let lw = w.to_ascii_lowercase();
    let (_, lo, up) = GREEK.iter().find(|(n, _, _)| *n == lw)?;
    Some(if w.starts_with(|c: char| c.is_ascii_uppercase()) { *up } else { *lo })
}

fn symbol_word(w: &str, lw: &str) -> Option<(char, Class)> {
    use Class::*;
    let upper = w.len() > 1 && w.chars().all(|c| c.is_ascii_uppercase());
    if upper {
        let c = match lw {
            "larrow" | "leftarrow" => Some('⇐'),
            "rarrow" | "rightarrow" => Some('⇒'),
            "lrarrow" | "leftrightarrow" => Some('⇔'),
            "uparrow" => Some('⇑'),
            "downarrow" => Some('⇓'),
            _ => None,
        };
        if let Some(c) = c {
            return Some((c, Rel));
        }
    }
    Some(match lw {
        "inf" | "infinity" | "infty" => ('∞', Ord),
        "partial" => ('∂', Ord),
        "nabla" => ('∇', Ord),
        "therefore" => ('∴', Rel),
        "because" => ('∵', Rel),
        "forall" => ('∀', Ord),
        "exist" | "exists" => ('∃', Ord),
        "in" | "member" => ('∈', Rel),
        "notin" => ('∉', Rel),
        "ni" | "owns" => ('∋', Rel),
        "subset" => ('⊂', Rel),
        "supset" => ('⊃', Rel),
        "subseteq" => ('⊆', Rel),
        "supseteq" => ('⊇', Rel),
        "cap" => ('∩', Bin),
        "cup" => ('∪', Bin),
        "emptyset" => ('∅', Ord),
        "leq" | "le" => ('≤', Rel),
        "geq" | "ge" => ('≥', Rel),
        "neq" | "ne" => ('≠', Rel),
        "equiv" => ('≡', Rel),
        "approx" => ('≈', Rel),
        "sim" => ('∼', Rel),
        "simeq" => ('≃', Rel),
        "cong" => ('≅', Rel),
        "propto" => ('∝', Rel),
        "times" => ('×', Bin),
        "div" => ('÷', Bin),
        "cdot" => ('·', Bin),
        "circ" => ('∘', Bin),
        "bullet" => ('∙', Bin),
        "cdots" => ('⋯', Ord),
        "ldots" => ('…', Ord),
        "vdots" => ('⋮', Ord),
        "ddots" => ('⋱', Ord),
        "pm" => ('±', Bin),
        "mp" => ('∓', Bin),
        "oplus" => ('⊕', Bin),
        "ominus" => ('⊖', Bin),
        "otimes" => ('⊗', Bin),
        "odot" => ('⊙', Bin),
        "oslash" => ('⊘', Bin),
        "vee" | "lor" => ('∨', Bin),
        "wedge" | "land" => ('∧', Bin),
        "lnot" | "neg" => ('¬', Ord),
        "angle" => ('∠', Ord),
        "perp" => ('⊥', Rel),
        "deg" => ('°', Ord),
        "prime" => ('′', Ord),
        "hbar" => ('ℏ', Ord),
        "ell" => ('ℓ', Ord),
        "aleph" => ('ℵ', Ord),
        "wp" => ('℘', Ord),
        "dagger" => ('†', Ord),
        "ddagger" => ('‡', Ord),
        "star" => ('⋆', Bin),
        "triangle" => ('△', Ord),
        "diamond" => ('◇', Ord),
        "box" | "square" => ('□', Ord),
        "uparrow" => ('↑', Rel),
        "downarrow" => ('↓', Rel),
        "larrow" | "leftarrow" => ('←', Rel),
        "rarrow" | "rightarrow" => ('→', Rel),
        "lrarrow" | "leftrightarrow" => ('↔', Rel),
        "mapsto" => ('↦', Rel),
        "vdash" => ('⊢', Rel),
        "dashv" => ('⊣', Rel),
        "models" => ('⊨', Rel),
        "top" => ('⊤', Ord),
        "bot" => ('⊥', Ord),
        "prec" => ('≺', Rel),
        "succ" => ('≻', Rel),
        "ll" => ('≪', Rel),
        "gg" => ('≫', Rel),
        "doteq" => ('≐', Rel),
        "xor" => ('⊻', Bin),
        "lbrace" => ('{', Open),
        "rbrace" => ('}', Close),
        "langle" => ('⟨', Open),
        "rangle" => ('⟩', Close),
        "lfloor" => ('⌊', Open),
        "rfloor" => ('⌋', Close),
        "lceil" => ('⌈', Open),
        "rceil" => ('⌉', Close),
        _ => return None,
    })
}

fn sym_node(s: &'static str) -> Node {
    let (c, class) = match s {
        "<=>" => ('⇔', Class::Rel),
        "<->" => ('↔', Class::Rel),
        "..." => ('…', Class::Ord),
        "->" => ('→', Class::Rel),
        "<-" => ('←', Class::Rel),
        "=>" => ('⇒', Class::Rel),
        "<=" => ('≤', Class::Rel),
        ">=" => ('≥', Class::Rel),
        "!=" => ('≠', Class::Rel),
        "==" => ('≡', Class::Rel),
        "+-" => ('±', Class::Bin),
        "-+" => ('∓', Class::Bin),
        "<<" => ('≪', Class::Rel),
        ">>" => ('≫', Class::Rel),
        _ => ('?', Class::Ord),
    };
    Node::Text { s: c.to_string(), style: Style::Roman, class }
}

#[derive(Default)]
struct MBox {
    w: f32,
    asc: f32,
    desc: f32,
    items: Vec<EqItem>,
}

impl MBox {
    fn put(&mut self, b: MBox, dx: f32, dy: f32) {
        for it in b.items {
            self.items.push(shift(it, dx, dy));
        }
    }
}

fn shift(it: EqItem, dx: f32, dy: f32) -> EqItem {
    match it {
        EqItem::Glyph { font, id, x, y, size, text } => EqItem::Glyph { font, id, x: x + dx, y: y + dy, size, text },
        EqItem::Rect { x0, y0, x1, y1 } => EqItem::Rect { x0: x0 + dx, y0: y0 + dy, x1: x1 + dx, y1: y1 + dy },
        EqItem::Line { pts, width } => EqItem::Line { pts: pts.into_iter().map(|(x, y)| (x + dx, y + dy)).collect(), width },
        EqItem::Fill { pts } => EqItem::Fill { pts: pts.into_iter().map(|(x, y)| (x + dx, y + dy)).collect() },
    }
}

struct Engine<'a> {
    fonts: &'a mut FontSystem,
    eq: Option<Resolved>,
    serif: Resolved,
    serif_it: Resolved,
    serif_bold: Resolved,
    math: Option<Resolved>,
}

const PUA_ITALIC_A: u32 = 0xE0E5;
const PUA_GREEK_UPPER: u32 = 0xE085;
const PUA_GREEK_LOWER: &[(char, u32)] = &[
    ('α', 0xE09D),
    ('β', 0xE09E),
    ('γ', 0xE09F),
    ('δ', 0xE0A0),
    ('ϵ', 0xE0A1),
    ('ζ', 0xE0A2),
    ('η', 0xE0A3),
    ('θ', 0xE0A4),
    ('ι', 0xE0A5),
    ('κ', 0xE0A6),
    ('λ', 0xE0A7),
    ('μ', 0xE0A8),
    ('ν', 0xE0A9),
    ('ξ', 0xE0AA),
    ('ο', 0xE0AB),
    ('π', 0xE0AC),
    ('ρ', 0xE0AD),
    ('σ', 0xE0AE),
    ('τ', 0xE0AF),
    ('υ', 0xE0B0),
    ('ϕ', 0xE0B1),
    ('χ', 0xE0B2),
    ('ψ', 0xE0B3),
    ('ω', 0xE0B4),
    ('ℵ', 0xE0B5),
    ('ℏ', 0xE0B6),
    ('ℓ', 0xE0BA),
    ('℘', 0xE0BC),
    ('ϑ', 0xE0BE),
    ('ϖ', 0xE0BF),
    ('ς', 0xE0C0),
    ('φ', 0xE0C2),
    ('∂', 0xE0C4),
    ('ε', 0xE10E),
];

fn roman_pua(c: char) -> Option<u32> {
    Some(match c {
        'A'..='Z' => 0xE000 + (c as u32 - 'A' as u32),
        'a'..='z' => 0xE01A + (c as u32 - 'a' as u32),
        '1'..='9' => 0xE034 + (c as u32 - '1' as u32),
        '0' => 0xE03D,
        '!' => 0xE03E,
        '@' => 0xE03F,
        '#' => 0xE040,
        '$' => 0xE041,
        '%' => 0xE042,
        '*' | '\u{2217}' => 0xE043,
        '(' => 0xE044,
        ')' => 0xE045,
        '-' | '\u{2212}' => 0xE046,
        '=' => 0xE047,
        '+' => 0xE048,
        '[' => 0xE049,
        ']' => 0xE04A,
        '{' => 0xE04B,
        '}' => 0xE04C,
        '|' => 0xE04D,
        ';' => 0xE04E,
        ':' => 0xE04F,
        '′' => 0xE050,
        ',' => 0xE052,
        '.' => 0xE053,
        '/' => 0xE054,
        '<' => 0xE055,
        '>' => 0xE056,
        '?' => 0xE057,
        _ => return None,
    })
}

fn big_op_pua(c: char) -> Option<char> {
    let v = match c {
        '∑' => 0xE067,
        '∏' => 0xE068,
        '∐' => 0xE069,
        '⋂' => 0xE06A,
        '⋃' => 0xE06B,
        '∫' => 0xE072,
        '∬' => 0xE073,
        '∭' => 0xE074,
        '∮' => 0xE075,
        '∯' => 0xE076,
        '∰' => 0xE077,
        _ => return None,
    };
    char::from_u32(v)
}

fn accent_pua(a: Accent) -> Option<char> {
    let v = match a {
        Accent::Acute => 0xE05D,
        Accent::Grave => 0xE05E,
        Accent::Dot => 0xE05F,
        Accent::Ddot => 0xE060,
        Accent::Hat => 0xE063,
        Accent::Check => 0xE064,
        Accent::Arch => 0xE065,
        Accent::Tilde => 0xE066,
        _ => return None,
    };
    char::from_u32(v)
}

fn greek_upper_index(c: char) -> Option<u32> {
    let v = c as u32;
    match v {
        0x391..=0x3A1 => Some(v - 0x391),
        0x3A3..=0x3A9 => Some(v - 0x392),
        _ => None,
    }
}

impl<'a> Engine<'a> {
    fn new(fonts: &'a mut FontSystem) -> Self {
        let eq = fonts.find("HyhwpEQ", false, false).or_else(|| fonts.find("HYhwpEQ", false, false));
        let serif = fonts.resolve("Times New Roman", false, false);
        let serif_it = fonts.resolve("Times New Roman", false, true);
        let serif_bold = fonts.resolve("Times New Roman", true, false);
        let math = fonts.find("Cambria Math", false, false);
        Engine { fonts, eq, serif, serif_it, serif_bold, math }
    }

    fn glyph_id(&self, f: Resolved, c: char) -> Option<u16> {
        self.fonts.face(f.id).rb.glyph_index(c).map(|g| g.0)
    }

    fn advance(&self, f: Resolved, id: u16) -> f32 {
        let face = self.fonts.face(f.id);
        face.rb.glyph_hor_advance(GlyphId(id)).unwrap_or(0) as f32 / face.upem
    }

    fn bbox(&self, f: Resolved, id: u16) -> Option<(f32, f32, f32, f32)> {
        let face = self.fonts.face(f.id);
        let r = face.rb.glyph_bounding_box(GlyphId(id))?;
        let u = face.upem;
        Some((r.x_min as f32 / u, r.y_min as f32 / u, r.x_max as f32 / u, r.y_max as f32 / u))
    }

    fn pick(&mut self, c: char, style: Style) -> (Resolved, u16) {
        if let Some(eq) = self.eq {
            let italic = match style {
                Style::Italic if c.is_ascii_lowercase() => Some(PUA_ITALIC_A + (c as u32 - 'a' as u32)),
                Style::Italic => greek_upper_index(c).map(|i| PUA_GREEK_UPPER + i),
                _ => None,
            };
            let greek = PUA_GREEK_LOWER.iter().find(|(g, _)| *g == c).map(|(_, v)| *v);
            let upright = if style == Style::Italic && c.is_ascii_alphabetic() { None } else { roman_pua(c) };
            if let Some(m) = italic.or(greek).or(upright).and_then(char::from_u32) {
                if let Some(g) = self.glyph_id(eq, m) {
                    let f = if style == Style::Bold { Resolved { synth_bold: true, ..eq } } else { eq };
                    return (f, g);
                }
            }
            if style == Style::Italic && c.is_ascii_uppercase() {
                if let Some(g) = roman_pua(c).and_then(char::from_u32).and_then(|m| self.glyph_id(eq, m)) {
                    return (Resolved { synth_italic: true, ..eq }, g);
                }
            }
            if !c.is_ascii_alphabetic() {
                if let Some(g) = self.glyph_id(eq, c) {
                    return (eq, g);
                }
            }
        }
        let base = match style {
            Style::Italic if c.is_alphabetic() && (c.is_ascii() || greek_upper_index(c).is_some() || is_greek(c)) => {
                self.serif_it
            }
            Style::Bold => self.serif_bold,
            _ => self.serif,
        };
        if let Some(g) = self.glyph_id(base, c) {
            return (base, g);
        }
        if let Some(m) = self.math {
            if let Some(g) = self.glyph_id(m, c) {
                return (m, g);
            }
        }
        let bold = style == Style::Bold;
        let f = self.fonts.fallback_for(c, bold, false).unwrap_or(base);
        let g = self.glyph_id(f, c).unwrap_or(0);
        (f, g)
    }

    fn text(&mut self, s: &str, style: Style, sz: f32) -> MBox {
        self.text_in(s, style, sz, None)
    }

    fn text_in(&mut self, s: &str, style: Style, sz: f32, slot: Option<f32>) -> MBox {
        let mut b = MBox { asc: k::ASC * sz, desc: k::DESC * sz, ..Default::default() };
        let mut x = 0.0;
        for c in s.chars() {
            let (f, id) = self.pick(c, style);
            let adv = self.advance(f, id) * sz;
            let cell = match slot {
                Some(w) if c == '·' => k::CDOT_W * sz * w / k::BIN_W,
                Some(w) => w * sz,
                None => adv,
            };
            b.items.push(EqItem::Glyph { font: f, id, x: x + (cell - adv) / 2.0, y: 0.0, size: sz, text: c.to_string() });
            x += cell;
        }
        b.w = x;
        b
    }

    fn lim(&mut self, s: &str, sz: f32) -> MBox {
        let big = sz * k::LIM_SCALE;
        let mut b = self.text(s, Style::Roman, big);
        b.asc = 0.8 * big;
        b.desc = 0.2 * big;
        b.w += (k::LIM_GAP - k::FUNC) * sz;
        b
    }

    fn layout(&mut self, n: &Node, sz: f32, root: f32) -> MBox {
        match n {
            Node::Row(v) => self.row(v, sz, root),
            Node::Text { s, class: Class::Func, .. } if s == "lim" => self.lim(s, sz),
            Node::Text { s, style, class: Class::Bin } if s.chars().count() == 1 => self.text_in(s, *style, sz, Some(k::BIN_W)),
            Node::Text { s, style, .. } => self.text(s, *style, sz),
            Node::Space(e) => MBox { w: e * sz, asc: 0.0, desc: 0.0, items: Vec::new() },
            Node::Frac { num, den, bar } => self.frac(num, den, *bar, sz, root),
            Node::Root { index, body } => self.root(index.as_deref(), body, sz, root),
            Node::Scripts { base, sub, sup } => self.scripts(base, sub.as_deref(), sup.as_deref(), sz, root),
            Node::Limits { base, under, over } => self.limits(base, under.as_deref(), over.as_deref(), sz, root),
            Node::BigOp { c, integral } => self.big_op(*c, *integral, sz),
            Node::Fence { left, right, body } => self.fence(*left, *right, body, sz, root),
            Node::Matrix { rows, kind } => self.matrix(rows, *kind, sz, root),
            Node::Accent { kind, body } => self.accent(*kind, body, sz, root),
            Node::Not(body) => {
                let mut b = self.layout(body, sz, root);
                let t = k::RULE * sz;
                let (x0, x1) = (b.w * 0.2, b.w * 0.8);
                b.items.push(EqItem::Line { pts: vec![(x0, b.desc), (x1, -b.asc)], width: t });
                b
            }
        }
    }

    fn row(&mut self, v: &[Node], sz: f32, root: f32) -> MBox {
        let mut classes: Vec<Class> = v.iter().map(Node::class).collect();
        let mut prev: Option<Class> = None;
        for c in classes.iter_mut() {
            if *c == Class::Space {
                continue;
            }
            if *c == Class::Bin && matches!(prev, None | Some(Class::Bin | Class::Rel | Class::Open | Class::Punct)) {
                *c = Class::Ord;
            }
            prev = Some(*c);
        }
        if let Some(i) = classes.iter().rposition(|c| *c != Class::Space) {
            if classes[i] == Class::Bin {
                classes[i] = Class::Ord;
            }
        }
        let mut out = MBox::default();
        let mut x = 0.0;
        let mut last: Option<Class> = None;
        for (n, &c) in v.iter().zip(&classes) {
            if c != Class::Space {
                if let Some(l) = last {
                    x += spacing(l, c) * sz;
                }
                last = Some(c);
            } else {
                last = None;
            }
            let b = self.layout(n, sz, root);
            out.asc = out.asc.max(b.asc);
            out.desc = out.desc.max(b.desc);
            let w = b.w;
            out.put(b, x, 0.0);
            x += w;
        }
        out.w = x;
        out
    }

    fn script_size(&self, sz: f32, root: f32) -> f32 {
        (sz * k::SCRIPT).max(root * 0.5)
    }

    fn frac(&mut self, num: &Node, den: &Node, bar: bool, sz: f32, root: f32) -> MBox {
        let n = self.layout(num, sz, root);
        let d = self.layout(den, sz, root);
        let t = if bar { k::RULE * sz } else { 0.0 };
        let gap = if bar { k::FRAC_GAP } else { k::ATOP_GAP / 2.0 } * sz;
        let axis = k::AXIS * sz;
        let pad = if bar { k::FRAC_PAD } else { k::ATOP_PAD } * sz;
        let inner = n.w.max(d.w);
        let w = inner + 2.0 * pad;
        let ny = -(axis + gap + n.desc);
        let dy = -axis + gap + d.asc;
        let mut b = MBox { w, asc: -ny + n.asc, desc: dy + d.desc, items: Vec::new() };
        let (nw, dw) = (n.w, d.w);
        b.put(n, (w - nw) / 2.0, ny);
        b.put(d, (w - dw) / 2.0, dy);
        if bar {
            let ext = pad * 0.4;
            b.items.push(EqItem::Rect { x0: pad - ext, y0: -axis - t / 2.0, x1: w - pad + ext, y1: -axis + t / 2.0 });
        }
        b
    }

    fn root(&mut self, index: Option<&Node>, body: &Node, sz: f32, root: f32) -> MBox {
        let c = self.layout(body, sz, root);
        let t = k::RULE * sz;
        let top = -(c.asc + k::ROOT_GAP * sz) + t / 2.0;
        let bottom = c.desc.max(k::DESC * sz);
        let h = bottom - top;
        let total = k::ROOT_W * sz + (h - 1.3 * sz).max(0.0) * 0.15;
        let pad = 0.06 * sz;
        let sign = total - pad;
        let mut b = MBox::default();
        let hook_y = bottom - h * 0.42;
        if let Some(ix) = index {
            let ss = self.script_size(self.script_size(sz, root), root);
            let i = self.layout(ix, ss, root);
            let iw = i.w;
            let iy = hook_y - h * 0.08 - i.desc;
            b.asc = b.asc.max(-iy + i.asc);
            b.put(i, (sign * 0.42 - iw).max(0.0), iy);
        }
        let p = |fx: f32, y: f32| (fx * sign, y);
        b.items.push(EqItem::Line { pts: vec![p(0.08, hook_y + h * 0.05), p(0.24, hook_y - h * 0.03)], width: t });
        b.items.push(EqItem::Line { pts: vec![p(0.24, hook_y - h * 0.03), p(0.5, bottom)], width: t * 2.2 });
        b.items.push(EqItem::Line { pts: vec![p(0.5, bottom), p(0.92, top)], width: t });
        let cx = sign;
        let cw = c.w;
        b.items.push(EqItem::Rect { x0: sign * 0.92 - t * 0.3, y0: top - t / 2.0, x1: cx + cw + pad * 0.5, y1: top + t / 2.0 });
        b.asc = b.asc.max(-top + t / 2.0);
        b.desc = b.desc.max(bottom).max(c.desc);
        b.put(c, cx, 0.0);
        b.w = cx + cw + pad;
        b
    }

    fn scripts(&mut self, base: &Node, sub: Option<&Node>, sup: Option<&Node>, sz: f32, root: f32) -> MBox {
        let integral = matches!(base, Node::BigOp { integral: true, .. });
        let mut b = self.layout(base, sz, root);
        let ss = self.script_size(sz, root);
        let up = sup.map(|n| self.layout(n, ss, root));
        let down = sub.map(|n| self.layout(n, ss, root));
        let (x, sup_y, sub_y) = if integral {
            let bw = b.w - k::BIGOP * sz;
            (bw - k::INT_KERN * sz, -(b.asc - k::INT_SUP * sz), b.desc + k::INT_SUB * sz)
        } else {
            (b.w, -(k::SUP_UP * sz).max(b.asc - k::SUP_DROP * sz), (k::SUB_DOWN * sz).max(b.desc + 0.1 * sz - k::DESC * sz))
        };
        let mut w = b.w;
        let mut sw: f32 = 0.0;
        if let Some(u) = up {
            b.asc = b.asc.max(-sup_y + u.asc);
            b.desc = b.desc.max(sup_y + u.desc);
            sw = sw.max(u.w);
            b.put(u, x, sup_y);
        }
        if let Some(d) = down {
            b.asc = b.asc.max(-sub_y + d.asc);
            b.desc = b.desc.max(sub_y + d.desc);
            sw = sw.max(d.w);
            b.put(d, x, sub_y);
        }
        w = w.max(x + sw + if integral { k::BIGOP * sz } else { 0.0 });
        b.w = w;
        b
    }

    fn limits(&mut self, base: &Node, under: Option<&Node>, over: Option<&Node>, sz: f32, root: f32) -> MBox {
        let core = self.layout(base, sz, root);
        let ss = self.script_size(sz, root);
        let u = under.map(|n| self.layout(n, ss, root));
        let o = over.map(|n| self.layout(n, ss, root));
        let tail = match base {
            Node::BigOp { .. } => k::BIGOP * sz,
            _ => 0.0,
        };
        let cw0 = core.w - tail;
        let w = cw0.max(u.as_ref().map_or(0.0, |b| b.w)).max(o.as_ref().map_or(0.0, |b| b.w));
        let gap = 0.0;
        let mut b = MBox { w: w + tail, asc: core.asc, desc: core.desc, items: Vec::new() };
        let (casc, cdesc, cw) = (core.asc, core.desc, core.w);
        b.put(core, (w - cw) / 2.0, 0.0);
        if let Some(o) = o {
            let y = -(casc + gap + o.desc);
            b.asc = -y + o.asc;
            let ow = o.w;
            b.put(o, (w - ow) / 2.0, y);
        }
        if let Some(u) = u {
            let y = cdesc + gap + u.asc;
            b.desc = y + u.desc;
            let uw = u.w;
            b.put(u, (w - uw) / 2.0, y);
        }
        b
    }

    fn big_op(&mut self, c: char, integral: bool, sz: f32) -> MBox {
        let (f, id) = match (self.eq, big_op_pua(c)) {
            (Some(eq), Some(m)) if self.glyph_id(eq, m).is_some() => (eq, self.glyph_id(eq, m).unwrap_or(0)),
            _ => self.pick(c, Style::Roman),
        };
        let (scale, mid) = if integral { (k::INT_SCALE, k::INT_MID) } else { (k::SUM_SCALE, k::SUM_MID) };
        let size = sz * scale;
        let (l, bot, r, top) = self.bbox(f, id).unwrap_or((0.0, -0.2, 0.8, 0.8));
        let half = size / 2.0;
        let center = mid * sz;
        let ink_mid = (bot + top) / 2.0 * size;
        let dy = ink_mid - center;
        let adv = self.advance(f, id) * size;
        let w = adv.max((r - l) * size);
        let mut b = MBox { w: w + k::BIGOP * sz, asc: center + half, desc: half - center, items: Vec::new() };
        b.items.push(EqItem::Glyph { font: f, id, x: 0.0, y: dy, size, text: c.to_string() });
        b
    }

    fn fence(&mut self, left: char, right: char, body: &Node, sz: f32, root: f32) -> MBox {
        let c = self.layout(body, sz, root);
        let axis = k::AXIS * sz;
        let half = (c.asc - axis).max(c.desc + axis).max((k::ASC + k::DESC) * sz / 2.0);
        let (top, bottom) = (-(axis + half), -axis + half);
        let mut b = MBox::default();
        let mut x = 0.0;
        let lw = self.delim(&mut b, left, x, top, bottom, sz, false);
        x += lw;
        let cw = c.w;
        b.asc = b.asc.max(c.asc).max(-top);
        b.desc = b.desc.max(c.desc).max(bottom);
        b.put(c, x, 0.0);
        x += cw;
        let rw = self.delim(&mut b, right, x, top, bottom, sz, true);
        b.w = x + rw;
        b
    }

    #[allow(clippy::too_many_arguments)]
    fn delim(&mut self, b: &mut MBox, d: char, x: f32, top: f32, bottom: f32, sz: f32, closing: bool) -> f32 {
        if d == '.' {
            return 0.0;
        }
        let h = bottom - top;
        let t = k::RULE * sz * 1.1;
        let w = match d {
            '(' | ')' => k::PAREN_W,
            '|' | '‖' => k::BAR_W,
            _ => k::BRACKET_W,
        } * sz;
        let gap = 0.06 * sz;
        let flip = |px: f32| if closing { x + w - px } else { x + px };
        let mid = (top + bottom) / 2.0;
        match d {
            '(' | ')' => {
                let n = 20;
                let (x_out, x_in, x_end) = (gap, gap + t * 1.6, w - gap * 0.5);
                let mut pts = Vec::with_capacity(2 * n + 2);
                for i in 0..=n {
                    let s = i as f32 / n as f32;
                    let y = top + h * s;
                    let bulge = 1.0 - (2.0 * s - 1.0).powi(2);
                    pts.push((flip(x_end - (x_end - x_out) * bulge), y));
                }
                for i in (0..=n).rev() {
                    let s = i as f32 / n as f32;
                    let y = top + h * s;
                    let bulge = 1.0 - (2.0 * s - 1.0).powi(2);
                    pts.push((flip(x_end - (x_end - x_in) * bulge * 0.92), y));
                }
                b.items.push(EqItem::Fill { pts });
            }
            '[' | ']' | '⌊' | '⌋' | '⌈' | '⌉' => {
                let (xa, xb) = (gap + t / 2.0, w - gap);
                let top_bar = !matches!(d, '⌊' | '⌋');
                let bot_bar = !matches!(d, '⌈' | '⌉');
                let mut pts = Vec::new();
                if top_bar {
                    pts.push((flip(xb), top));
                }
                pts.push((flip(xa), top));
                pts.push((flip(xa), bottom));
                if bot_bar {
                    pts.push((flip(xb), bottom));
                }
                b.items.push(EqItem::Line { pts, width: t });
            }
            '{' | '}' => {
                let (xa, xm, xb) = (gap, w * 0.5, w - gap);
                let n = 10;
                let mut pts = Vec::new();
                for i in 0..=n {
                    let s = i as f32 / n as f32;
                    let y = top + (mid - top) * s;
                    let xx = if s < 0.5 {
                        xb - (xb - xm) * (s * 2.0).powf(0.35)
                    } else {
                        xm - (xm - xa) * ((s - 0.5) * 2.0).powi(3)
                    };
                    pts.push((flip(xx), y));
                }
                for i in 1..=n {
                    let s = i as f32 / n as f32;
                    let y = mid + (bottom - mid) * s;
                    let xx = if s < 0.5 {
                        xa + (xm - xa) * (1.0 - (1.0 - s * 2.0).powi(3))
                    } else {
                        xm + (xb - xm) * ((s - 0.5) * 2.0).powf(1.0 / 0.35)
                    };
                    pts.push((flip(xx), y));
                }
                b.items.push(EqItem::Line { pts, width: t });
            }
            '|' | '‖' => {
                let xs: &[f32] = if d == '|' { &[0.5] } else { &[0.35, 0.65] };
                for &f in xs {
                    let xx = x + w * f;
                    b.items.push(EqItem::Line { pts: vec![(xx, top), (xx, bottom)], width: t });
                }
                return w;
            }
            '<' | '>' => {
                let (xa, xb) = (gap, w - gap);
                b.items.push(EqItem::Line { pts: vec![(flip(xb), top), (flip(xa), mid), (flip(xb), bottom)], width: t });
            }
            '/' => {
                b.items.push(EqItem::Line { pts: vec![(x + w - gap, top), (x + gap, bottom)], width: t });
            }
            _ => {
                let s = d.to_string();
                let g = self.text(&s, Style::Roman, sz);
                let gw = g.w;
                b.put(g, x, 0.0);
                return gw;
            }
        }
        w
    }

    fn matrix(&mut self, rows: &[Vec<Node>], kind: Mat, sz: f32, root: f32) -> MBox {
        let cells: Vec<Vec<MBox>> = rows.iter().map(|r| r.iter().map(|n| self.layout(n, sz, root)).collect()).collect();
        let cols = cells.iter().map(Vec::len).max().unwrap_or(0);
        let mut col_w = vec![0.0f32; cols];
        for r in &cells {
            for (j, c) in r.iter().enumerate() {
                col_w[j] = col_w[j].max(c.w);
            }
        }
        let row_m: Vec<(f32, f32)> = cells
            .iter()
            .map(|r| {
                let a = r.iter().map(|c| c.asc).fold(k::ASC * sz, f32::max);
                let d = r.iter().map(|c| c.desc).fold(k::DESC * sz, f32::max);
                (a, d)
            })
            .collect();
        let gap = k::ROW_GAP * sz;
        let total: f32 = row_m.iter().map(|(a, d)| a + d).sum::<f32>() + gap * (row_m.len().saturating_sub(1)) as f32;
        let axis = k::AXIS * sz;
        let top = -(axis + total / 2.0);
        let col_gap = if matches!(kind, Mat::Cases) { k::CASES_GAP } else { k::COL_GAP } * sz;
        let inner_w = col_w.iter().sum::<f32>() + col_gap * cols.saturating_sub(1) as f32;
        let mut body = MBox { w: inner_w, asc: -top, desc: top + total, items: Vec::new() };
        let mut y = top;
        for (r, (a, d)) in cells.into_iter().zip(&row_m) {
            let base = y + a;
            let mut x = 0.0;
            for (j, c) in r.into_iter().enumerate() {
                let cw = c.w;
                let align = match kind {
                    Mat::Cases => Align::Left,
                    Mat::Pile(al) => al,
                    _ => Align::Center,
                };
                let dx = match align {
                    Align::Left => 0.0,
                    Align::Center => (col_w[j] - cw) / 2.0,
                    Align::Right => col_w[j] - cw,
                };
                body.put(c, x + dx, base);
                x += col_w[j] + col_gap;
            }
            y += a + d + gap;
        }
        let (l, r) = match kind {
            Mat::Paren => ('(', ')'),
            Mat::Bracket => ('[', ']'),
            Mat::Bar => ('|', '|'),
            Mat::Cases => ('{', '.'),
            _ => ('.', '.'),
        };
        if l == '.' && r == '.' {
            return body;
        }
        let (t, bt) = (top, top + total);
        let mut b = MBox::default();
        let lw = self.delim(&mut b, l, 0.0, t, bt, sz, false);
        let bw = body.w;
        b.asc = body.asc.max(-t);
        b.desc = body.desc.max(bt);
        b.put(body, lw, 0.0);
        let rw = if r == '.' { 0.0 } else { self.delim(&mut b, r, lw + bw, t, bt, sz, true) };
        b.w = lw + bw + rw;
        b
    }

    fn accent(&mut self, kind: Accent, body: &Node, sz: f32, root: f32) -> MBox {
        let mut b = self.layout(body, sz, root);
        let t = k::RULE * sz;
        let w = b.w;
        let band_top = -(b.asc + k::ACCENT_H * sz);
        let band_mid = -(b.asc + k::ACCENT_H * sz * 0.45);
        let skew = if body.is_italic() { k::ACCENT_W * sz * 0.6 } else { 0.0 };
        let new_w = w + if kind == Accent::Under { 0.0 } else { k::ACCENT_W * sz };
        match kind {
            Accent::Under => {
                let y = b.desc + 0.05 * sz;
                b.items.push(EqItem::Rect { x0: 0.0, y0: y, x1: w, y1: y + t });
                b.desc = y + t;
            }
            Accent::Bar => {
                b.items.push(EqItem::Rect { x0: skew, y0: band_mid - t / 2.0, x1: w + skew, y1: band_mid + t / 2.0 });
                b.asc = -band_top;
            }
            Accent::Vec | Accent::Dyad => {
                let y = band_mid;
                let (x0, x1) = (skew, w.max(0.4 * sz) + skew);
                let head = 0.16 * sz;
                b.items.push(EqItem::Rect { x0, y0: y - t / 2.0, x1: x1 - head * 0.4, y1: y + t / 2.0 });
                b.items.push(EqItem::Fill { pts: vec![(x1, y), (x1 - head, y - head * 0.4), (x1 - head, y + head * 0.4)] });
                if kind == Accent::Dyad {
                    b.items.push(EqItem::Fill { pts: vec![(x0, y), (x0 + head, y - head * 0.4), (x0 + head, y + head * 0.4)] });
                }
                b.asc = -band_top;
            }
            _ => {
                let (f, id) = match (self.eq, accent_pua(kind)) {
                    (Some(eq), Some(m)) if self.glyph_id(eq, m).is_some() => (eq, self.glyph_id(eq, m).unwrap_or(0)),
                    _ => {
                        let c = match kind {
                            Accent::Hat => '^',
                            Accent::Check => 'ˇ',
                            Accent::Tilde => '~',
                            Accent::Dot => '˙',
                            Accent::Ddot => '¨',
                            Accent::Acute => '´',
                            Accent::Grave => '`',
                            _ => '⌢',
                        };
                        self.pick(c, Style::Roman)
                    }
                };
                let (l, bot, r, top) = self.bbox(f, id).unwrap_or((0.0, 0.5, 0.4, 0.7));
                let gw = (r - l) * sz;
                let gx = (w - gw) / 2.0 - l * sz + skew;
                let gy = band_mid + (bot + top) / 2.0 * sz;
                b.items.push(EqItem::Glyph { font: f, id, x: gx, y: gy, size: sz, text: String::new() });
                b.asc = (-band_top).max(-(gy - top * sz));
            }
        }
        b.w = new_w;
        b
    }
}

fn is_greek(c: char) -> bool {
    ('\u{0370}'..='\u{03FF}').contains(&c)
}

fn spacing(a: Class, b: Class) -> f32 {
    use Class::*;
    match (a, b) {
        (Rel, Rel) => 0.0,
        (Rel, _) | (_, Rel) => k::REL,
        (Bin, _) | (_, Bin) => k::BIN,
        (Func, Ord | Open | Func | BigOp) => k::FUNC,
        (Punct, _) => k::PUNCT,
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(s: &str) -> String {
        let mut p = Parser { toks: tokenize(s), pos: 0, style: Style::Italic };
        format!("{:?}", p.parse_seq(&|_| false))
    }

    #[test]
    fn scripts_parse_into_structures() {
        assert!(tree("{a+b} over {c+d}").starts_with("Frac"));
        assert!(tree("a over b^2").contains("den: Scripts"));
        assert!(tree("sum _{k=1} ^{n} k").starts_with("Row([Limits"));
        assert!(tree("int _{0} ^{1} x").starts_with("Row([Scripts { base: BigOp"));
        assert!(tree("x_1^2").starts_with("Scripts"));
        assert!(tree("root 3 of x").starts_with("Root { index: Some"));
        assert!(tree("LEFT ( a RIGHT )").starts_with("Fence { left: '('"));
        assert!(tree("matrix{a & b # c & d}").contains("rows: [[Text"));
        assert!(tree("alpha").contains("'α'") || tree("alpha").contains("\"α\""));
        assert!(tree("Gamma").contains("Γ"));
        assert!(tree("prod from {i=1} to {n} a_i").starts_with("Row([Limits"));
        assert!(tree("a <= b").contains("≤"));
        for s in ["", "}", "{", "over", "x^", "sqrt", "left (", "matrix{", "root of", "a & b # c", "\"unterminated"] {
            let _ = tree(s);
        }
    }

    #[test]
    fn layout_gives_sensible_boxes() {
        let mut fonts = FontSystem::new();
        let one = layout_equation(&mut fonts, "x", 1000.0);
        assert!(one.width > 200.0 && one.width < 1000.0, "{}", one.width);
        let frac = layout_equation(&mut fonts, "{a+b} over {c+d}", 1000.0);
        assert!(frac.height() > 2.0 * one.height(), "분수 높이 {}", frac.height());
        let sup = layout_equation(&mut fonts, "x^2", 1000.0);
        assert!(sup.ascent > one.ascent && sup.width > one.width);
        let root = layout_equation(&mut fonts, "sqrt {x+1}", 1000.0);
        assert!(root.items.iter().any(|i| matches!(i, EqItem::Line { .. })));
        let big = layout_equation(&mut fonts, "sum _{k=1} ^{n} k", 1000.0);
        assert!(big.height() > 2.0 * one.height(), "합 높이 {}", big.height());
        let m = layout_equation(&mut fonts, "pmatrix{1 & 0 # 0 & 1}", 1000.0);
        assert!(m.height() > 1.8 * one.height());
    }
}
