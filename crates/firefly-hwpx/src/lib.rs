mod codes;
mod reader;
mod writer;
mod xml;
mod zip;

use std::collections::HashMap;
use std::fmt;
use std::ops::Range;
use std::path::Path;

use firefly_model::{Document, Drawing, Equation, ObjectKind, PageDef, ParaId, Paragraph, Picture, StoryId, Table};

pub use reader::read;
pub use writer::write;

#[doc(hidden)]
pub fn part_text(b: &[u8], name: &str) -> Option<String> {
    let files = zip::read(b).ok()?;
    files.into_iter().find(|e| e.name == name).map(|e| String::from_utf8_lossy(&e.data).into_owned())
}

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Format(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::Format(s) => f.write_str(s),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<xml::XmlError> for Error {
    fn from(e: xml::XmlError) -> Self {
        Error::Format(e.to_string())
    }
}

pub fn read_file(path: &Path) -> Result<Document, Error> {
    read(&std::fs::read(path)?)
}

pub fn write_file(path: &Path, doc: &Document) -> Result<(), Error> {
    let bytes = write(doc)?;
    let back = read(&bytes).map_err(|e| Error::Format(format!("저장할 파일을 검증하지 못했습니다: {e}")))?;
    if all_texts(&back) != all_texts(doc) {
        return Err(Error::Format("저장할 파일의 내용이 문서와 달라 저장을 멈췄습니다 (원래 파일은 그대로입니다)".into()));
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".firefly-tmp");
    let tmp = std::path::PathBuf::from(tmp);
    let result = (|| {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    Ok(result?)
}

fn writable(o: &firefly_model::Object) -> bool {
    o.raw.is::<XmlRaw>()
        || o.table.is_some()
        || o.picture.is_some()
        || o.drawing.is_some()
        || o.equation.is_some()
        || o.ole.is_some()
        || matches!(
            o.kind,
            ObjectKind::HeaderFooter { .. }
                | ObjectKind::Note { .. }
                | ObjectKind::PageNum(_)
                | ObjectKind::NewPageNum(_)
                | ObjectKind::Columns(_)
                | ObjectKind::AutoNum { .. }
        )
        || matches!(o.kind, ObjectKind::Field { end: true, .. })
        || o.field.as_ref().is_some_and(|f| f.ctrl == firefly_model::BOOKMARK || firefly_model::field_type(f.ctrl).is_some())
}

pub(crate) fn writable_at(p: &Paragraph, i: usize) -> bool {
    let o = &p.objects()[i];
    writable(o) && (o.raw.is::<XmlRaw>() || p.field_paired(i))
}

fn all_texts(doc: &Document) -> Vec<Vec<String>> {
    fn walk(doc: &Document, paras: &[Paragraph], depth: usize, out: &mut Vec<String>) {
        for p in paras {
            let mut objs = 0..p.objects().len();
            let text: String = p
                .text()
                .chars()
                .filter(|&c| c != firefly_model::OBJECT_CHAR || objs.next().is_some_and(|i| writable_at(p, i)))
                .collect();
            out.push(text);
            for id in p.objects().iter().flat_map(|o| o.stories()) {
                if depth < 8 && (id.0 as usize) < doc.stories.len() {
                    walk(doc, &doc.story(id).paras, depth + 1, out);
                }
            }
        }
    }
    doc.sections
        .iter()
        .map(|s| {
            let mut out = Vec::new();
            walk(doc, &s.paras, 0, &mut out);
            out
        })
        .collect()
}

pub(crate) struct XmlRaw {
    pub xml: String,
    pub in_text: bool,
    pub kind: ObjectKind,
    pub story: Option<(Range<usize>, Vec<ParaId>)>,
    pub table: Option<TableRaw>,
    pub picture: Option<Picture>,
    pub drawing: Option<DrawRaw>,
    pub equation: Option<Equation>,
    pub ole: Option<firefly_model::Ole>,
    pub caption: Option<CaptionRaw>,
}

pub(crate) struct CaptionRaw {
    pub caption: firefly_model::Caption,
    pub range: Range<usize>,
    pub content: Option<Range<usize>>,
    pub ids: Vec<ParaId>,
}

pub(crate) struct DrawRaw {
    pub drawing: Drawing,
    pub texts: Vec<(StoryId, Option<Range<usize>>, Vec<ParaId>)>,
}

pub(crate) struct TableRaw {
    pub table: Table,
    pub cells: Vec<(Range<usize>, Vec<ParaId>)>,
    pub rows: Range<usize>,
}

pub(crate) struct ListSpot {
    pub count: Option<Range<usize>>,
    pub insert_at: usize,
    pub orig: usize,
}

pub(crate) struct HeaderSource {
    pub path: String,
    pub text: String,
    pub fontfaces: [Option<ListSpot>; 7],
    pub char_props: Option<ListSpot>,
    pub para_props: Option<ListSpot>,
    pub border_props: Option<ListSpot>,
    pub border_fills: usize,
    pub tab_props: Option<ListSpot>,
    pub num_props: Option<ListSpot>,
    pub tab_count: usize,
    pub num_count: usize,
}

pub(crate) struct ParaSource {
    pub rev: u64,
    pub para_shape: u16,
    pub style: u16,
    pub page_break: bool,
    pub column_break: bool,
    pub raw: Range<usize>,
    pub lineseg: Option<Range<usize>>,
    pub has_head: bool,
    pub id_attr: String,
    pub extra: Vec<Range<usize>>,
}

pub(crate) struct SectionSource {
    pub path: String,
    pub text: String,
    pub col_pr: String,
    pub prefix: Range<usize>,
    pub suffix: Range<usize>,
    pub extra: Vec<Range<usize>>,
    pub head: String,
    pub sec_pr: String,
    pub page: PageDef,
    pub paras: HashMap<ParaId, ParaSource>,
}

pub(crate) struct HwpxSource {
    pub entries: Vec<zip::Entry>,
    pub header: HeaderSource,
    pub sections: Vec<SectionSource>,
}

#[cfg(test)]
mod tests;
