use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FontId(pub u32);

pub struct Face {
    pub rb: rustybuzz::Face<'static>,
    pub family: String,
    pub upem: f32,
    pub weight: u16,
    pub italic: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Resolved {
    pub id: FontId,
    pub synth_bold: bool,
    pub synth_italic: bool,
}

const SERIF: &[&str] = &[
    "함초롬바탕",
    "HCR Batang",
    "Noto Serif KR",
    "Noto Serif CJK KR",
    "나눔명조",
    "NanumMyeongjo",
    "바탕",
    "Batang",
    "UnBatang",
];

const SANS: &[&str] = &[
    "맑은 고딕",
    "Malgun Gothic",
    "함초롬돋움",
    "HCR Dotum",
    "Noto Sans KR",
    "Noto Sans CJK KR",
    "나눔고딕",
    "NanumGothic",
    "UnDotum",
    "DejaVu Sans",
];

const FALLBACK: &[&str] = &[
    "맑은 고딕",
    "Malgun Gothic",
    "함초롬바탕",
    "Noto Sans KR",
    "Noto Sans CJK KR",
    "Noto Serif KR",
    "NanumGothic",
    "Segoe UI",
    "Segoe UI Symbol",
    "Segoe UI Emoji",
    "Cambria Math",
    "SimSun",
    "MS Gothic",
    "Noto Sans CJK JP",
    "Noto Sans CJK SC",
    "DejaVu Sans",
    "Noto Sans Symbols",
    "Noto Sans Symbols 2",
    "Noto Color Emoji",
];

fn substitutes(name: &str) -> &'static [&'static str] {
    match name {
        "함초롬바탕" | "HCR Batang" | "한컴바탕" | "바탕" | "Batang" | "바탕체" | "BatangChe" | "신명조" => SERIF,
        "함초롬돋움" | "HCR Dotum" | "한컴돋움" | "맑은 고딕" | "Malgun Gothic" | "굴림" | "Gulim" | "돋움"
        | "Dotum" | "굴림체" | "돋움체" | "중고딕" => SANS,
        _ if ["명조", "바탕", "Myeongjo", "Batang", "Serif", "Times"].iter().any(|k| name.contains(k)) => SERIF,
        _ => SANS,
    }
}

pub struct FontSystem {
    db: fontdb::Database,
    faces: Vec<Face>,
    loaded: HashMap<fontdb::ID, FontId>,
    by_name: HashMap<String, [Option<Resolved>; 4]>,
    by_char: HashMap<(char, bool, bool), Option<Resolved>>,
    default: Option<FontId>,
}

impl Default for FontSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl FontSystem {
    pub fn new() -> Self {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        if let Some(dirs) = std::env::var_os("FIREFLY_FONT_DIR") {
            for d in std::env::split_paths(&dirs) {
                db.load_fonts_dir(d);
            }
        }
        Self::with_database(db)
    }

    pub fn load_font_data(&mut self, data: Vec<u8>) {
        self.db.load_font_data(data);
        self.by_name.clear();
        self.by_char.clear();
    }

    pub fn with_database(db: fontdb::Database) -> Self {
        FontSystem {
            db,
            faces: Vec::new(),
            loaded: HashMap::new(),
            by_name: HashMap::new(),
            by_char: HashMap::new(),
            default: None,
        }
    }

    pub fn face_count(&self) -> usize {
        self.db.len()
    }

    pub fn families(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .db
            .faces()
            .filter_map(|f| {
                let ko = f.families.iter().find(|(_, l)| *l == fontdb::Language::Korean_Korea);
                ko.or(f.families.first()).map(|(n, _)| n.clone())
            })
            .filter(|n| !n.starts_with('@') && !n.starts_with('.'))
            .collect();
        let hangul_first = |n: &String| !n.chars().next().is_some_and(|c| ('\u{AC00}'..='\u{D7A3}').contains(&c));
        names.sort_by(|a, b| hangul_first(a).cmp(&hangul_first(b)).then_with(|| a.cmp(b)));
        names.dedup();
        names
    }

    pub fn face(&self, id: FontId) -> &Face {
        &self.faces[id.0 as usize]
    }

    pub fn has_glyph(&self, id: FontId, c: char) -> bool {
        self.face(id).rb.glyph_index(c).is_some()
    }

    fn load(&mut self, id: fontdb::ID) -> Option<FontId> {
        if let Some(&f) = self.loaded.get(&id) {
            return Some(f);
        }
        let info = self.db.face(id)?;
        let family = info.families.first().map(|f| f.0.clone()).unwrap_or_default();
        let weight = info.weight.0;
        let italic = info.style != fontdb::Style::Normal;
        let (data, index) = unsafe { self.db.make_shared_face_data(id)? };
        let data: &'static Arc<dyn AsRef<[u8]> + Send + Sync> = Box::leak(Box::new(data));
        let bytes: &'static [u8] = (**data).as_ref();
        let rb = rustybuzz::Face::from_slice(bytes, index)?;
        let upem = rb.units_per_em() as f32;
        let fid = FontId(self.faces.len() as u32);
        self.faces.push(Face { rb, family, upem, weight, italic });
        self.loaded.insert(id, fid);
        Some(fid)
    }

    fn query(&mut self, name: &str, bold: bool, italic: bool) -> Option<Resolved> {
        let families = [fontdb::Family::Name(name)];
        let q = fontdb::Query {
            families: &families,
            weight: if bold { fontdb::Weight::BOLD } else { fontdb::Weight::NORMAL },
            stretch: fontdb::Stretch::Normal,
            style: if italic { fontdb::Style::Italic } else { fontdb::Style::Normal },
        };
        let id = self.db.query(&q)?;
        let fid = self.load(id)?;
        let f = self.face(fid);
        Some(Resolved { id: fid, synth_bold: bold && f.weight < 600, synth_italic: italic && !f.italic })
    }

    pub fn find(&mut self, name: &str, bold: bool, italic: bool) -> Option<Resolved> {
        if name.is_empty() {
            return None;
        }
        self.query(name, bold, italic)
    }

    pub fn resolve(&mut self, name: &str, bold: bool, italic: bool) -> Resolved {
        let slot = bold as usize | (italic as usize) << 1;
        if let Some(r) = self.by_name.get(name).and_then(|v| v[slot]) {
            return r;
        }
        let found = std::iter::once(name)
            .chain(substitutes(name).iter().copied())
            .find_map(|n| self.find(n, bold, italic));
        let r = found.unwrap_or_else(|| {
            let id = self.default_face();
            Resolved { id, synth_bold: bold, synth_italic: italic }
        });
        self.by_name.entry(name.to_string()).or_default()[slot] = Some(r);
        r
    }

    pub fn fallback_for(&mut self, c: char, bold: bool, italic: bool) -> Option<Resolved> {
        if let Some(r) = self.by_char.get(&(c, bold, italic)) {
            return *r;
        }
        let mut found = None;
        for name in FALLBACK {
            if let Some(r) = self.find(name, bold, italic) {
                if self.has_glyph(r.id, c) {
                    found = Some(r);
                    break;
                }
            }
        }
        self.by_char.insert((c, bold, italic), found);
        found
    }

    fn default_face(&mut self) -> FontId {
        if let Some(id) = self.default {
            return id;
        }
        let id = SANS
            .iter()
            .find_map(|n| self.find(n, false, false).map(|r| r.id))
            .or_else(|| {
                let ids: Vec<_> = self.db.faces().map(|f| f.id).collect();
                ids.into_iter().find_map(|id| self.load(id))
            })
            .expect("사용할 수 있는 글꼴이 하나도 없습니다");
        self.default = Some(id);
        id
    }
}
