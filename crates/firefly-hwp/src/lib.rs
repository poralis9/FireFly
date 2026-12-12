mod cfb;
mod codes;
mod reader;
mod record;
mod writer;

use std::collections::HashMap;
use std::fmt;
use std::ops::Range;
use std::path::Path;

use firefly_model::{Document, Drawing, NoteDef, OBJECT_CHAR, ObjectKind, PageDef, ParaId, Paragraph, Picture, StoryId, Table};

use record::Rec;

pub use reader::read;
pub use writer::write;

pub fn read_file(path: &Path) -> Result<Document, Error> {
    read(&std::fs::read(path)?)
}

pub fn write_file(path: &Path, doc: &Document) -> Result<(), Error> {
    let bytes = write(doc);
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

pub(crate) fn all_texts(doc: &Document) -> Vec<Vec<String>> {
    fn walk(doc: &Document, paras: &[Paragraph], depth: usize, out: &mut Vec<String>) {
        for p in paras {
            out.push(p.text().chars().filter(|&c| c != OBJECT_CHAR).collect());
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

impl From<String> for Error {
    fn from(e: String) -> Self {
        Error::Format(e)
    }
}

pub fn is_hwp(bytes: &[u8]) -> bool {
    cfb::is_cfb(bytes)
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct FileHeader {
    pub version: u32,
    pub flags: u32,
}

impl FileHeader {
    pub fn parse(b: &[u8]) -> Result<Self, Error> {
        if b.len() < 40 || !b.starts_with(b"HWP Document File") {
            return Err(Error::Format("HWP 문서 머리가 없습니다".into()));
        }
        let version = u32::from_le_bytes(b[32..36].try_into().unwrap());
        let flags = u32::from_le_bytes(b[36..40].try_into().unwrap());
        Ok(FileHeader { version, flags })
    }
    pub fn compressed(&self) -> bool {
        self.flags & 1 != 0
    }
    pub fn encrypted(&self) -> bool {
        self.flags & 2 != 0
    }
    pub fn distribution(&self) -> bool {
        self.flags & 4 != 0
    }
}

pub(crate) fn inflate(data: &[u8]) -> Result<Vec<u8>, Error> {
    miniz_oxide::inflate::decompress_to_vec_with_limit(data, 1 << 30)
        .map_err(|e| Error::Format(format!("압축을 풀지 못했습니다: {e:?}")))
}

pub(crate) fn deflate(data: &[u8]) -> Vec<u8> {
    miniz_oxide::deflate::compress_to_vec(data, 6)
}

pub(crate) struct HwpRaw {
    pub text: Vec<u16>,
    pub recs: Vec<u8>,
    pub kind: ObjectKind,
    pub story: Option<(Vec<u8>, Vec<ParaId>)>,
    pub table: Option<TableRaw>,
    pub picture: Option<Picture>,
    pub drawing: Option<(Drawing, Vec<(StoryId, Vec<ParaId>)>)>,
    pub equation: Option<firefly_model::Equation>,
    pub ole: Option<firefly_model::Ole>,
    pub caption: Option<(firefly_model::Caption, Vec<u8>, Vec<ParaId>)>,
}

pub(crate) struct TableRaw {
    pub table: Table,
    pub pre: Vec<u8>,
    pub table_rec: Vec<u8>,
    pub cells: Vec<(Vec<u8>, Vec<ParaId>)>,
}

pub(crate) struct ParaSource {
    pub rev: u64,
    pub para_shape: u16,
    pub style: u16,
    pub page_break: bool,
    pub column_break: bool,
    pub raw: Range<usize>,
    pub level: u16,
    pub header: Range<usize>,
    pub line_seg: Option<Range<usize>>,
    pub has_head: bool,
}

pub(crate) struct SectionSource {
    pub data: Vec<u8>,
    pub head: Vec<(Vec<u16>, Vec<u8>)>,
    pub page: PageDef,
    pub notes: NoteDef,
    pub start_page: u32,
    pub paras: HashMap<ParaId, ParaSource>,
}

pub(crate) struct InfoSource {
    pub data: Vec<u8>,
    pub recs: Vec<Rec>,
    pub fonts: [usize; 7],
    pub border_fills: usize,
    pub char_shapes: usize,
    pub para_shapes: usize,
    pub tab_defs: usize,
    pub numberings: usize,
    pub bins: Vec<(String, u16)>,
}

pub(crate) struct HwpSource {
    pub header: FileHeader,
    pub streams: Vec<cfb::Stream>,
    pub info: InfoSource,
    pub sections: Vec<SectionSource>,
}

#[cfg(test)]
mod tests;
