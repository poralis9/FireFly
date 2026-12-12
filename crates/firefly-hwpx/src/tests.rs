use std::path::PathBuf;
use std::sync::Arc;

use firefly_model::{
    Align, Document, Editor, NumFormat, NumKind, NumStyle, OBJECT_CHAR, Object, ObjectKind, PageNumPos, PageNumber,
    PageSide, Paragraph, Pos, Selection, StoryId,
};

use super::*;

fn sample(name: &str) -> Option<Vec<u8>> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../samples").join(name);
    std::fs::read(p).ok()
}

fn source(doc: &Document) -> &HwpxSource {
    doc.source.as_ref().unwrap().0.downcast_ref::<HwpxSource>().unwrap()
}

#[test]
fn new_document_round_trip() {
    let mut ed = Editor::new(Document::new());
    ed.insert_text("첫 문단 <특수> & 기호\t탭\n둘째 문단");
    ed.set_selection(Selection { anchor: Pos::new(0, 0, 0), focus: Pos::new(0, 0, "첫".len()) });
    ed.apply_char_shape(|c| {
        c.bold = true;
        c.height = 1400;
    });
    ed.apply_para_shape(|p| {
        p.align = Align::Center;
        p.margin_left = 1500;
    });
    let bytes = write(&ed.doc).unwrap();
    let back = read(&bytes).unwrap();
    assert_eq!(back.plain_text(), ed.doc.plain_text());
    let p0 = &back.sections[0].paras[0];
    let cs = back.char_shape(p0.shape_at(0));
    assert!(cs.bold);
    assert_eq!(cs.height, 1400);
    assert!(!back.char_shape(p0.shape_at("첫".len())).bold);
    let ps = back.para_shape(p0.para_shape);
    assert_eq!((ps.align, ps.margin_left), (Align::Center, 1500));
    assert_eq!(back.sections[0].page, ed.doc.sections[0].page);
    assert_eq!(back.font_name(firefly_model::Lang::Hangul, cs.fonts[0]), "함초롬바탕");
}

fn numbered_document() -> Document {
    use firefly_model::{Bullet, Heading, HeadingKind, HeadGap, Numbering, ParaHead, ParaShape};
    let mut doc = Document::new();
    let mut list = Numbering::outline();
    list.levels[0].start = 3;
    list.levels[1].format = NumFormat::RomanUpper;
    list.levels[1].gap = HeadGap::Unit(400);
    list.levels[1].char_shape = Some(1);
    list.levels[2].align = Align::Right;
    list.levels[2].inst_width = false;
    list.levels[2].width_adjust = 1200;
    doc.numberings.push(list);
    let mut bullet = ParaHead::new(NumFormat::Symbol, "");
    bullet.char_shape = Some(0);
    bullet.text = "◆".into();
    doc.bullets.push(Bullet { head: bullet, checked: Some('☑') });
    doc.outline = 2;
    let mut paras = Vec::new();
    for (kind, id, level) in
        [(HeadingKind::Outline, 0, 0), (HeadingKind::Outline, 0, 1), (HeadingKind::Number, 2, 2), (HeadingKind::Bullet, 1, 0)]
    {
        let ps = doc.intern_para_shape(ParaShape { heading: Heading { kind, id, level }, ..ParaShape::default() });
        paras.push(Paragraph::from_text("내용", 0, ps, 0));
    }
    doc.sections[0].paras = paras;
    doc
}

fn label_texts(doc: &Document) -> Vec<String> {
    let map = doc.head_labels();
    doc.sections[0].paras.iter().map(|p| map.get(&p.id()).map(|l| l.text.clone()).unwrap_or_default()).collect()
}

#[test]
fn numbering_and_bullet_definitions_round_trip() {
    let doc = numbered_document();
    assert_eq!(label_texts(&doc), ["3.", "I.", "1)", "◆"]);
    let back = read(&write(&doc).unwrap()).unwrap();
    assert_eq!(back.numberings, doc.numberings);
    assert_eq!(back.bullets, doc.bullets);
    assert_eq!(back.outline, doc.outline);
    let headings = |d: &Document| d.para_shapes.iter().map(|p| p.heading).collect::<Vec<_>>();
    assert_eq!(headings(&back), headings(&doc));
    assert_eq!(label_texts(&back), label_texts(&doc));
}

#[test]
fn sample_numbering_definitions_are_read() {
    let Some(bytes) = sample("official_plan.hwpx") else { return };
    let doc = read(&bytes).unwrap();
    assert_eq!(doc.outline, 1);
    let n = doc.numbering(1).expect("개요 번호 정의");
    assert_eq!(n.levels.len(), 10);
    let texts: Vec<&str> = n.levels.iter().take(7).map(|l| l.text.as_str()).collect();
    assert_eq!(texts, ["^1.", "^2.", "^3)", "^4)", "(^5)", "(^6)", "^7"]);
    assert_eq!(n.levels[1].format, NumFormat::HangulSyllable);
    assert_eq!(n.levels[6].format, NumFormat::CircledDigit);
    assert!(n.levels[0].inst_width && n.levels[0].auto_indent);
    assert_eq!(n.levels[0].gap, firefly_model::HeadGap::Percent(50));
    assert_eq!(n.levels[0].char_shape, None);
}

#[test]
fn column_settings_round_trip_for_new_and_existing_documents() {
    use firefly_model::ColumnDef;
    let two = ColumnDef::even(2, 1700, true);
    let mut doc = Document::new();
    doc.sections[0].page.columns = two;
    let back = read(&write(&doc).unwrap()).unwrap();
    assert_eq!(back.sections[0].page.columns, two);
    for name in SAMPLES {
        let Some(bytes) = sample(name) else { continue };
        let mut doc = read(&bytes).unwrap();
        let before = doc.sections[0].page.columns;
        assert!(before.count >= 1, "{name}");
        doc.sections[0].page.columns = two;
        let out = write(&doc).unwrap();
        let back = read(&out).unwrap();
        assert_eq!(back.sections[0].page.columns, two, "{name}");
        assert_eq!(back.plain_text(), doc.plain_text(), "{name}");
        let mut again = back;
        again.sections[0].page.columns = ColumnDef::default();
        let back = read(&write(&again).unwrap()).unwrap();
        assert_eq!(back.sections[0].page.columns.count, 1, "{name}");
    }
}

#[test]
fn mid_section_column_changes_round_trip() {
    use firefly_model::{ColumnDef, Editor, Object, ObjectKind, Pos};
    let two = ColumnDef::even(2, 1700, true);
    let mut ed = Editor::new(Document::new());
    ed.insert_text("제목\n본문\n끝");
    ed.insert_object_at(Pos::new(0, 1, 0), std::sync::Arc::new(Object::new(ObjectKind::Columns(two))));
    ed.insert_object_at(Pos::new(0, 2, 0), std::sync::Arc::new(Object::new(ObjectKind::Columns(ColumnDef::default()))));
    let back = read(&write(&ed.doc).unwrap()).unwrap();
    let kinds: Vec<Option<ColumnDef>> = back.sections[0]
        .paras
        .iter()
        .map(|p| p.objects().iter().find_map(|o| if let ObjectKind::Columns(c) = o.kind { Some(c) } else { None }))
        .collect();
    assert_eq!(kinds, vec![None, Some(two), Some(ColumnDef::default())]);
    let again = read(&write(&back).unwrap()).unwrap();
    assert_eq!(again.sections[0].paras[1].objects().len(), 1);
}

const SAMPLES: [&str; 5] =
    ["report_form.hwpx", "official_plan.hwpx", "landscape.hwpx", "tabs_team.hwpx", "header_form.hwpx"];

#[test]
fn unchanged_sample_is_preserved_exactly() {
    for name in SAMPLES {
        let Some(bytes) = sample(name) else {
            eprintln!("{name} 없음, 건너뜀");
            continue;
        };
        let doc = read(&bytes).unwrap();
        let out = write(&doc).unwrap();
        let back = read(&out).unwrap();
        assert_eq!(back.plain_text(), doc.plain_text(), "{name}");
        let (a, b) = (source(&doc), source(&back));
        assert_eq!(a.header.text, b.header.text, "{name} header");
        for (x, y) in a.sections.iter().zip(&b.sections) {
            assert_eq!(x.text, y.text, "{name} {}", x.path);
        }
        let names = |s: &HwpxSource| s.entries.iter().map(|e| e.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(a), names(b));
        for (x, y) in a.entries.iter().zip(&b.entries) {
            if x.name.starts_with("BinData/") {
                assert_eq!(x.data, y.data, "{}", x.name);
            }
        }
    }
}

#[test]
fn sample_reads_page_and_shapes() {
    let Some(bytes) = sample("report_form.hwpx") else { return };
    let doc = read(&bytes).unwrap();
    let page = doc.sections[0].page;
    assert_eq!((page.width, page.height, page.landscape), (59528, 84186, false));
    assert_eq!(page.margin.left, 2835);
    assert_eq!(doc.char_shapes.len(), 16);
    assert_eq!(doc.para_shapes.len(), 22);
    assert!(doc.char_shape(8).bold);
    assert_eq!(doc.font_name(firefly_model::Lang::Hangul, 1), "함초롬돋움");
    assert_eq!(doc.para_shapes[1].margin_left, 1500);
    let first = &doc.sections[0].paras[0];
    assert_eq!(first.text(), "<탐구 보고서>");
    let tbl = &doc.sections[0].paras[2];
    assert_eq!(tbl.text(), OBJECT_CHAR.to_string());
    assert_eq!(tbl.objects()[0].inline_size, Some((53294 + 566, 7570 + 566)));

    if let Some(bytes) = sample("landscape.hwpx") {
        let doc = read(&bytes).unwrap();
        assert!(doc.sections[0].page.landscape);
        let (w, h) = doc.sections[0].page.size();
        assert!(w > h);
    }
}

#[test]
fn edited_sample_keeps_untouched_parts() {
    let Some(bytes) = sample("report_form.hwpx") else { return };
    let doc = read(&bytes).unwrap();
    let orig_chars = doc.char_shapes.len();
    let second = doc.sections[0].paras[1].text().to_string();
    let mut ed = Editor::new(doc);
    let end = ed.para(0, 1).len();
    ed.set_selection(Selection::caret(Pos::new(0, 1, end)));
    ed.apply_char_shape(|c| c.bold = !c.bold);
    ed.insert_text(" (수정)");
    ed.set_selection(Selection::caret(Pos::new(0, 0, 0)));
    ed.apply_para_shape(|p| p.align = Align::Center);

    let out = write(&ed.doc).unwrap();
    let back = read(&out).unwrap();
    assert_eq!(back.plain_text(), ed.doc.plain_text());
    assert!(!second.is_empty());
    assert_eq!(back.sections[0].paras[1].text(), format!("{second} (수정)"));
    assert_eq!(back.char_shapes.len(), orig_chars + 1);
    assert_eq!(back.para_shape(back.sections[0].paras[0].para_shape).align, Align::Center);
    let src = source(&back);
    assert!(src.header.text.contains(r#"<hh:charProperties itemCnt="17">"#));
    let sec = &src.sections[0].text;
    assert_eq!(sec.matches("<hp:secPr").count(), 1);
    assert!(sec.find("<hp:secPr").unwrap() < sec.find(second.as_str()).unwrap());
    assert_eq!(sec.matches("<hp:tbl ").count(), source(&ed.doc).sections[0].text.matches("<hp:tbl ").count());
    assert_eq!(back.sections[0].page, ed.doc.sections[0].page);
}

#[test]
#[ignore]
fn print_font_resolution() {
    let mut fonts = firefly_layout::FontSystem::new();
    for name in SAMPLES {
        let Some(bytes) = sample(name) else { continue };
        let doc = read(&bytes).unwrap();
        let mut names: Vec<String> = doc.fonts[0].iter().map(|f| f.name.clone()).collect();
        names.dedup();
        let res: Vec<String> = names
            .iter()
            .map(|n| match fonts.find(n, false, false) {
                Some(r) => format!("{n}=O({})", fonts.face(r.id).family),
                None => {
                    let id = fonts.resolve(n, false, false).id;
                    format!("{n}=X→{}", fonts.face(id).family)
                }
            })
            .collect();
        eprintln!("{name}: {}", res.join(", "));
    }
    let fams: Vec<String> = fonts
        .families()
        .into_iter()
        .filter(|n| ["HAN", "Han", "한컴", "휴먼", "HM", "Hum", "HY", "양재", "한양", "신명"].iter().any(|k| n.contains(k)))
        .collect();
    eprintln!("families: {}", fams.join(", "));
}

fn body_tables(doc: &Document) -> Vec<(Pos, firefly_model::Table)> {
    let mut out = Vec::new();
    for (si, s) in doc.sections.iter().enumerate() {
        for (pi, p) in s.paras.iter().enumerate() {
            for (off, o) in p.objects_with_offsets() {
                if let Some(t) = &o.table {
                    out.push((Pos::new(si, pi, off), (**t).clone()));
                }
            }
        }
    }
    out
}

#[test]
fn sample_tables_read_cells_as_stories() {
    let Some(bytes) = sample("report_form.hwpx") else { return };
    let doc = read(&bytes).unwrap();
    let tables = body_tables(&doc);
    assert_eq!(tables.len(), 6);
    let (_, t) = &tables[0];
    assert_eq!((t.rows, t.cols), (3, 6));
    assert!(t.place.inline);
    assert_eq!(t.width(), 53294);
    assert_eq!(story_text(&doc, t.cells[0].story), "학  번");
    assert_eq!(t.cell_margin(&t.cells[0]), t.in_margin);
    let bf = doc.border_fill(t.cells[0].border_fill).unwrap();
    assert!(bf.left.shape.is_some());
    let cb = t.col_bounds();
    for c in &t.cells {
        assert_eq!(cb[c.col as usize + c.col_span as usize] - cb[c.col as usize], c.width);
    }
    if let Some(bytes) = sample("tabs_team.hwpx") {
        let doc = read(&bytes).unwrap();
        let nested = doc.stories.iter().flat_map(|s| &s.paras).flat_map(|p| p.objects()).filter(|o| o.table.is_some());
        assert!(nested.count() > 0);
    }
}

#[test]
fn editing_a_cell_rewrites_only_that_cell() {
    let Some(bytes) = sample("report_form.hwpx") else { return };
    let doc = read(&bytes).unwrap();
    let orig = source(&doc).sections[0].text.clone();
    let (_, t) = body_tables(&doc).remove(0);
    let (first, second) = (t.cells[0].story, t.cells[1].story);
    let mut ed = Editor::new(doc);
    let end = ed.para_at(Pos::in_story(first, 0, 0)).len();
    ed.set_selection(Selection::caret(Pos::in_story(first, 0, end)));
    ed.insert_text("(Firefly)");
    let out = write(&ed.doc).unwrap();
    let back = read(&out).unwrap();
    let (_, t2) = body_tables(&back).remove(0);
    assert_eq!(story_text(&back, t2.cells[0].story), "학  번(Firefly)");
    assert_eq!(story_text(&back, t2.cells[1].story), story_text(&ed.doc, second));
    assert_eq!(t2, firefly_model::Table { cells: t2.cells.clone(), ..t.clone() });
    let sec = &source(&back).sections[0].text;
    let head = &orig[orig.find("<hp:tbl ").unwrap()..orig.find("<hp:tr>").unwrap()];
    assert!(sec.contains(head));
    let second_cell = &orig[orig.find("<hp:tc ").unwrap()..];
    let second_cell = &second_cell[second_cell.find("</hp:tc>").unwrap() + 8..];
    let second_cell = &second_cell[..second_cell.find("</hp:tc>").unwrap() + 8];
    assert!(sec.contains(second_cell));
}

#[test]
fn table_structure_change_and_new_table_round_trip() {
    let Some(bytes) = sample("report_form.hwpx") else { return };
    let doc = read(&bytes).unwrap();
    let mut ed = Editor::new(doc);
    let (at, t) = body_tables(&ed.doc).remove(0);
    let texts: Vec<String> = t.cells.iter().map(|c| story_text(&ed.doc, c.story)).collect();
    let t2 = t.insert_row(1, 0, || ed.new_story(Vec::new()));
    let obj = ed.para_at(at).object_at(at.offset).unwrap().with_table(t2);
    ed.replace_object(at, Arc::new(obj));
    let end = ed.para(0, 1).len();
    ed.set_selection(Selection::caret(Pos::new(0, 1, end)));
    let bf = ed.doc.intern_border_fill(firefly_model::BorderFill::grid());
    let mut ids = Vec::new();
    let nt = firefly_model::Table::new(2, 2, 20000, bf, || {
        let id = ed.new_story(Vec::new());
        ids.push(id);
        id
    });
    let cell0 = nt.cells[0].story;
    ed.insert_block_object(Arc::new(Object::new_table(nt)));
    ed.set_selection(Selection::caret(Pos::in_story(cell0, 0, 0)));
    ed.insert_text("새 칸");

    let out = write(&ed.doc).unwrap();
    let back = read(&out).unwrap();
    let tables = body_tables(&back);
    assert_eq!(tables.len(), 7);
    let (_, nb) = &tables[0];
    assert_eq!((nb.rows, nb.cols), (2, 2));
    assert_eq!(story_text(&back, nb.cells[0].story), "새 칸");
    assert!(back.border_fill(nb.cells[0].border_fill).unwrap().top.shape.is_some());
    let (_, ob) = &tables[1];
    assert_eq!((ob.rows, ob.cols), (4, 6));
    let back_texts: Vec<String> =
        ob.cells.iter().filter(|c| c.row != 1).map(|c| story_text(&back, c.story)).collect();
    assert_eq!(back_texts, texts);
    let src = source(&back);
    assert!(src.header.text.contains(&format!(r#"<hh:borderFill id="{bf}""#)));
}

fn all_pictures(doc: &Document) -> Vec<(Pos, firefly_model::Picture)> {
    let mut out = Vec::new();
    let mut scan = |p: &Paragraph, at: &dyn Fn(usize) -> Pos| {
        for (off, o) in p.objects_with_offsets() {
            if let Some(pic) = &o.picture {
                out.push((at(off), (**pic).clone()));
            }
        }
    };
    for (si, s) in doc.sections.iter().enumerate() {
        for (pi, p) in s.paras.iter().enumerate() {
            scan(p, &|off| Pos::new(si, pi, off));
        }
    }
    for (k, st) in doc.stories.iter().enumerate() {
        for (pi, p) in st.paras.iter().enumerate() {
            scan(p, &|off| Pos::in_story(StoryId(k as u32), pi, off));
        }
    }
    out
}

#[test]
fn picture_read_resize_and_write() {
    let Some(bytes) = sample("official_plan.hwpx") else { return };
    let doc = read(&bytes).unwrap();
    assert_eq!(doc.bin_data.len(), 3);
    let pics = all_pictures(&doc);
    assert_eq!(pics.len(), 3);
    let logo = &pics.iter().find(|(_, p)| p.bin == "image1").unwrap().1;
    assert!(!logo.place.inline);
    assert_eq!((logo.width, logo.height, logo.dim), (18087, 5175, (28260, 8100)));
    assert!(doc.bin("image2").unwrap().data.starts_with(b"BM"));

    let mut ed = Editor::new(doc);
    let (at, mut pic) = pics.iter().find(|(_, p)| p.bin == "image2").cloned().unwrap();
    pic.width /= 2;
    pic.height /= 2;
    let obj = ed.para_at(at).object_at(at.offset).unwrap().with_picture(pic.clone());
    ed.replace_object(at, Arc::new(obj));
    let out = write(&ed.doc).unwrap();
    let back = read(&out).unwrap();
    let after = all_pictures(&back);
    assert_eq!(after.len(), 3);
    assert_eq!(after.iter().find(|(_, p)| p.bin == "image2").unwrap().1, pic);
    assert_eq!(after.iter().find(|(_, p)| p.bin == "image1").unwrap().1, *logo);
    assert_eq!(back.bin_data.len(), 3);
    assert_eq!(back.bin("image3").unwrap().data, ed.doc.bin("image3").unwrap().data);
}

#[test]
fn new_picture_round_trips() {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    png.extend_from_slice(&[0, 0, 0, 40, 0, 0, 0, 20, 8, 2, 0, 0, 0, 0, 0, 0, 0]);
    let base = [Document::new()].into_iter().chain(sample("report_form.hwpx").map(|b| read(&b).unwrap()));
    for doc in base {
        let mut ed = Editor::new(doc);
        let bin = ed.doc.add_bin(Arc::from(png.as_slice()), "png", "image/png");
        let mut pic = firefly_model::Picture::new(bin.clone(), 3000, 1500, (3000, 1500));
        pic.crop_by([300.0, 100.0, 600.0, 0.0]);
        assert_eq!((pic.width, pic.height), (2100, 1400));
        ed.set_selection(Selection::caret(Pos::new(0, 0, 0)));
        ed.insert_object(Arc::new(Object::new_picture(pic.clone())));
        let out = write(&ed.doc).unwrap();
        let back = read(&out).unwrap();
        let item = back.bin(&bin).expect("그림 자료");
        assert_eq!(&*item.data, png.as_slice());
        assert_eq!(item.media_type, "image/png");
        let found = all_pictures(&back).into_iter().find(|(_, p)| p.bin == bin).unwrap().1;
        assert_eq!(found, pic);
        let again = read(&write(&back).unwrap()).unwrap();
        assert_eq!(again.bin_data.len(), back.bin_data.len());
    }
}

#[test]
fn cell_border_and_fill_change_round_trips() {
    let Some(bytes) = sample("report_form.hwpx") else { return };
    let doc = read(&bytes).unwrap();
    let mut ed = Editor::new(doc);
    let (at, mut t) = body_tables(&ed.doc).remove(0);
    let texts: Vec<String> = t.cells.iter().map(|c| story_text(&ed.doc, c.story)).collect();
    for (i, sides) in t.range_edges(0, 0, 0, 1) {
        let mut bf = ed.doc.border_fill(t.cells[i].border_fill).copied().unwrap_or(firefly_model::BorderFill::EMPTY);
        for (k, s) in sides.iter().enumerate() {
            if s.is_some() {
                *bf.side_mut(k) = firefly_model::Border::solid(113);
            }
        }
        if sides.iter().all(Option::is_some) {
            bf.fill = Some(firefly_model::Color(0xFFF2CC));
        }
        t.cells[i].border_fill = ed.doc.intern_border_fill(bf);
    }
    let obj = ed.para_at(at).object_at(at.offset).unwrap().with_table(t);
    ed.replace_object(at, Arc::new(obj));

    let back = read(&write(&ed.doc).unwrap()).unwrap();
    let (_, b) = body_tables(&back).remove(0);
    let first = back.border_fill(b.cells[0].border_fill).unwrap();
    assert_eq!(first.fill, Some(firefly_model::Color(0xFFF2CC)));
    assert_eq!(first.top.width, 113);
    assert_eq!(first.top.shape, Some(firefly_model::LineShape::Solid));
    let back_texts: Vec<String> = b.cells.iter().map(|c| story_text(&back, c.story)).collect();
    assert_eq!(back_texts, texts);
}

#[test]
fn table_heights_match_hangul() {
    use firefly_layout::{FontSystem, LayoutEngine};
    let mut engine = LayoutEngine::new(FontSystem::new());
    for name in SAMPLES {
        let Some(bytes) = sample(name) else { continue };
        let doc = read(&bytes).unwrap();
        let layout = engine.layout(&doc, None);
        let (mut n, mut ok) = (0, 0);
        let mut bad = Vec::new();
        for (si, sec) in doc.sections.iter().enumerate() {
            for (pi, p) in sec.paras.iter().enumerate() {
                for (off, o) in p.objects_with_offsets() {
                    let (Some(t), Some((_, h))) = (&o.table, o.inline_size) else { continue };
                    let lay = &layout.place(si, pi).layout;
                    let line = &lay.lines[lay.line_of(off, false)];
                    n += 1;
                    if (line.height - h as f32).abs() <= 40.0 {
                        ok += 1;
                    } else if bad.len() < 6 {
                        let first = story_text(&doc, t.cells[0].story);
                        bad.push(format!("  문단 {pi}: 한글 {h} / Firefly {:.0}  {:?}", line.height, first.chars().take(12).collect::<String>()));
                    }
                }
            }
        }
        eprintln!("{name}: 글자처럼 놓인 표 {n}개 중 높이 같음 {ok}");
        for b in &bad {
            eprintln!("{b}");
        }
        assert!(ok * 100 >= n * 70, "{name}: 표 높이가 맞지 않는 표가 많다");
    }
}

#[test]
fn layout_matches_hangul_line_segments() {
    use firefly_layout::{FontSystem, LayoutEngine};
    let mut engine = LayoutEngine::new(FontSystem::new());
    for name in SAMPLES {
        let Some(bytes) = sample(name) else { continue };
        let doc = read(&bytes).unwrap();
        let layout = engine.layout(&doc, None);
        let src = source(&doc);
        let (mut paras, mut same_lines, mut metric_ok, mut pos_ok) = (0, 0, 0, 0);
        let mut bad = Vec::new();
        let mut pos_bad = Vec::new();
        for (si, sec) in doc.sections.iter().enumerate() {
            let ss = &src.sections[si];
            for (pi, para) in sec.paras.iter().enumerate() {
                let Some(ls) = ss.paras[&para.id()].lineseg.clone() else { continue };
                let segs: Vec<[i64; 7]> = ss.text[ls]
                    .split("<hp:lineseg ")
                    .skip(1)
                    .map(|s| {
                        let v = |k: &str| {
                            let at = s.find(&format!("{k}=\"")).unwrap() + k.len() + 2;
                            s[at..at + s[at..].find('"').unwrap()].parse::<i64>().unwrap()
                        };
                        ["textpos", "vertpos", "vertsize", "baseline", "spacing", "horzpos", "horzsize"].map(v)
                    })
                    .collect();
                let place = layout.place(si, pi);
                let ours = &place.layout.lines;
                paras += 1;
                if segs.len() == ours.len() {
                    same_lines += 1;
                }
                let (h, ln) = (segs[0], &ours[0]);
                let close = |a: i64, b: f32| (a as f32 - b).abs() <= 2.0;
                if close(h[2], ln.height) && close(h[3], ln.baseline) && close(h[4], ln.advance - ln.height) {
                    metric_ok += 1;
                } else if bad.len() < 8 {
                    bad.push(format!(
                        "  문단 {pi}: 한글 높이 {} 기준선 {} 간격 {} / Firefly {:.0} {:.0} {:.0}  {:?}",
                        h[2],
                        h[3],
                        h[4],
                        ln.height,
                        ln.baseline,
                        ln.advance - ln.height,
                        para.text().chars().take(20).collect::<String>()
                    ));
                }
                let page = &layout.pages[place.lines[0].0];
                if close(h[1], place.lines[0].1 - page.body.y) {
                    pos_ok += 1;
                } else if pos_bad.len() < 4 {
                    pos_bad.push(format!(
                        "  문단 {pi}: 한글 세로 위치 {} / Firefly {:.0} (쪽 {})  {:?}",
                        h[1],
                        place.lines[0].1 - page.body.y,
                        place.lines[0].0 + 1,
                        para.text().chars().take(20).collect::<String>()
                    ));
                }
            }
        }
        eprintln!(
            "{name}: 문단 {paras}개, 줄 수 같음 {same_lines}, 첫 줄 높이·기준선·간격 같음 {metric_ok}, 세로 위치 같음 {pos_ok}"
        );
        for b in bad.iter().chain(&pos_bad) {
            eprintln!("{b}");
        }
        assert!(metric_ok * 100 >= paras * 90, "{name}: 줄 높이가 맞지 않는 문단이 많다");
    }
}

#[test]
#[ignore]
fn break_rule_vote() {
    use firefly_layout::{FontSystem, ParaLayout};
    use firefly_model::NonLatinBreak::{Char, Word};
    let mut fonts = FontSystem::new();
    let mut votes: Vec<(bool, bool, bool)> = Vec::new();
    for name in SAMPLES {
        let Some(bytes) = sample(name) else { continue };
        let mut doc = read(&bytes).unwrap();
        let named_keep: Vec<bool> = doc.para_shapes.iter().map(|p| p.non_latin_break == Char).collect();
        let src = doc.source.clone().unwrap();
        let src = src.0.downcast_ref::<HwpxSource>().unwrap();
        let mut keys = Vec::new();
        let all = doc.sections.iter().flat_map(|s| &s.paras).chain(doc.stories.iter().flat_map(|s| &s.paras));
        for para in all {
            let Some((ss, m)) = src.sections.iter().find_map(|ss| ss.paras.get(&para.id()).map(|m| (ss, m))) else {
                continue;
            };
            let Some(ls) = m.lineseg.clone() else { continue };
            let attr = |s: &str, k: &str| -> i64 {
                let at = s.find(&format!("{k}=\"")).unwrap() + k.len() + 2;
                s[at..at + s[at..].find('"').unwrap()].parse().unwrap()
            };
            let segs: Vec<(i64, i64)> = ss.text[ls]
                .split("<hp:lineseg ")
                .skip(1)
                .map(|s| (attr(s, "textpos"), attr(s, "horzsize")))
                .collect();
            if segs.is_empty() || segs[0].1 <= 0 || para.text().chars().any(|c| c == OBJECT_CHAR || c == '\t') {
                continue;
            }
            keys.push((para.clone(), segs[0].1 as f32, segs.iter().map(|s| s.0 as usize).collect::<Vec<_>>(), named_keep[para.para_shape as usize]));
        }
        let mut results = [Vec::new(), Vec::new()];
        for (k, rule) in [Word, Char].into_iter().enumerate() {
            for ps in &mut doc.para_shapes {
                ps.non_latin_break = rule;
            }
            for (para, width, theirs, _) in &keys {
                let l = ParaLayout::new(para, &doc, &mut fonts, *width);
                let text = para.text();
                let ours: Vec<usize> = l.lines.iter().map(|ln| text[..ln.start].encode_utf16().count()).collect();
                results[k].push(&ours == theirs);
            }
        }
        for (i, key) in keys.iter().enumerate() {
            votes.push((key.3, results[0][i], results[1][i]));
            if key.3 && results[0][i] != results[1][i] && std::env::var("FIREFLY_SHOW").is_ok() {
                let text = key.0.text();
                let units: Vec<u16> = text.encode_utf16().collect();
                let cuts: Vec<String> = key.2[1..]
                    .iter()
                    .map(|&p| {
                        let a = String::from_utf16_lossy(&units[p.saturating_sub(3)..p]);
                        let b = String::from_utf16_lossy(&units[p..(p + 3).min(units.len())]);
                        format!("{a}|{b}")
                    })
                    .collect();
                println!("  {name} KEEP_WORD 어절식={} 글자식={} 너비 {}: {cuts:?}", results[0][i], results[1][i], key.1);
            }
        }
    }
    for named_keep in [true, false] {
        let d: Vec<_> = votes.iter().filter(|v| v.0 == named_keep && v.1 != v.2).collect();
        println!(
            "읽은 이름이 {}인 문단 중 두 규칙이 갈리는 {}개: 한글 = 어절식 {}, 글자식 {}",
            if named_keep { "KEEP_WORD" } else { "BREAK_WORD" },
            d.len(),
            d.iter().filter(|v| v.1).count(),
            d.iter().filter(|v| v.2).count()
        );
    }
}

#[test]
fn drawings_are_read_with_transforms_applied() {
    let mut total = 0;
    let mut with_text = 0;
    for name in SAMPLES {
        let Some(bytes) = sample(name) else { continue };
        let doc = read(&bytes).unwrap();
        let all = doc.sections.iter().flat_map(|s| &s.paras).chain(doc.stories.iter().flat_map(|s| &s.paras));
        for para in all {
            for o in para.objects() {
                let Some(d) = o.drawing.as_deref() else { continue };
                total += 1;
                assert!(d.width > 0 && d.height > 0, "{name}: 크기 {}x{}", d.width, d.height);
                for s in &d.shapes {
                    let (x, y, w, h) = s.geom.bounds();
                    let slack = 20.0;
                    assert!(
                        x >= -slack && y >= -slack && x + w <= d.width as f32 + slack && y + h <= d.height as f32 + slack,
                        "{name}: 도형 ({x:.0},{y:.0},{w:.0},{h:.0})이 개체 {}x{}를 벗어남",
                        d.width,
                        d.height
                    );
                    with_text += usize::from(s.text.is_some());
                }
            }
        }
    }
    if sample("official_plan.hwpx").is_some() {
        assert!(total >= 5, "도형 개체 {total}개");
        assert!(with_text >= 1, "글상자 {with_text}개");
    }
}

#[test]
fn moving_a_drawing_patches_the_original_element() {
    let Some(bytes) = sample("tabs_team.hwpx") else { return };
    let doc = read(&bytes).unwrap();
    let section = |b: &[u8]| -> String {
        let e = zip::read(b).unwrap();
        String::from_utf8(e.into_iter().find(|e| e.name == "Contents/section0.xml").unwrap().data).unwrap()
    };
    let orig = section(&bytes);
    let mut ed = Editor::new(doc);
    let at = (0..ed.doc.sections[0].paras.len())
        .find_map(|pi| {
            let p = &ed.doc.sections[0].paras[pi];
            p.objects_with_offsets().find(|(_, o)| o.drawing.is_some()).map(|(off, _)| Pos::new(0, pi, off))
        })
        .expect("도형");
    let o = ed.para_at(at).object_at(at.offset).unwrap().clone();
    let x = o.raw.downcast_ref::<XmlRaw>().unwrap();
    let inst = x.xml[x.xml.find("instid=\"").unwrap()..].split('"').nth(1).unwrap().to_string();
    let mut d = (**o.drawing.as_ref().unwrap()).clone();
    d.place.inline = false;
    d.place.vert_offset = 1234;
    d.place.horz_offset = 5678;
    ed.replace_object(at, Arc::new(o.with_drawing(d.clone())));
    let out = write(&ed.doc).unwrap();
    let sec = section(&out);
    assert!(sec.contains(&format!("instid=\"{inst}\"")), "원본 요소를 고쳐 썼어야 한다");
    assert!(sec.contains(r#"vertOffset="1234""#) && sec.contains(r#"horzOffset="5678""#));
    let body = &x.xml[..x.xml.rfind("<hp:sz").unwrap()];
    assert!(orig.contains(body) && sec.contains(body));
    let back = read(&out).unwrap();
    let bd = back.sections[0].paras[at.para].object_at(at.offset).and_then(|o| o.drawing.as_deref()).cloned().unwrap();
    assert_eq!(bd.place, d.place);
    assert_eq!(bd.shapes.len(), d.shapes.len());

    let o = ed.para_at(at).object_at(at.offset).unwrap().clone();
    let big = d.resized(d.width / 2, d.height * 2);
    ed.replace_object(at, Arc::new(o.with_drawing(big.clone())));
    let sec = section(&write(&ed.doc).unwrap());
    assert!(!sec.contains(&format!("instid=\"{inst}\"")));
    let back = read(&write(&ed.doc).unwrap()).unwrap();
    let bd = back.sections[0].paras[at.para].object_at(at.offset).and_then(|o| o.drawing.as_deref()).cloned().unwrap();
    assert_eq!((bd.width, bd.height), (big.width, big.height));
    for (a, b) in bd.shapes.iter().zip(&big.shapes) {
        let (p, q) = (a.geom.bounds(), b.geom.bounds());
        assert!((p.0 - q.0).abs() < 1.5 && (p.1 - q.1).abs() < 1.5 && (p.2 - q.2).abs() < 1.5 && (p.3 - q.3).abs() < 1.5, "{p:?} {q:?}");
    }
}

#[test]
#[ignore]
fn dump_positions() {
    use firefly_layout::{FontSystem, LayoutEngine};
    let name = std::env::var("FIREFLY_ONE").unwrap_or_else(|_| "report_form.hwpx".into());
    let Some(bytes) = sample(&name) else { return };
    let doc = read(&bytes).unwrap();
    let mut engine = LayoutEngine::new(FontSystem::new());
    let layout = engine.layout(&doc, None);
    let src = doc.source.clone().unwrap();
    let src = src.0.downcast_ref::<HwpxSource>().unwrap();
    for (si, sec) in doc.sections.iter().enumerate() {
        for (pi, para) in sec.paras.iter().enumerate() {
            let Some(ls) = src.sections[si].paras[&para.id()].lineseg.clone() else { continue };
            let text = &src.sections[si].text[ls];
            let at = text.find("vertpos=\"").unwrap() + 9;
            let vert: i64 = text[at..at + text[at..].find('"').unwrap()].parse().unwrap();
            let place = layout.place(si, pi);
            let page = &layout.pages[place.lines[0].0];
            let ours = place.lines[0].1 - page.body.y;
            if std::env::var("FIREFLY_PARA").ok().and_then(|v| v.parse::<usize>().ok()) == Some(pi) {
                println!("문단 {pi} 줄 정보: {text}");
            }
            let objs = para.objects().iter().map(|o| format!("{:?}", o.kind)).collect::<Vec<_>>().join(",");
            println!("문단 {pi} 쪽{} 한글 {vert} Firefly {ours:.0} 차 {:.0} 줄{} 개체[{objs}] {:?}", place.lines[0].0 + 1, vert as f32 - ours, place.layout.lines.len(), para.text().chars().take(8).collect::<String>());
        }
    }
}

#[test]
fn tab_stops_with_leaders_are_read_and_laid_out() {
    use firefly_layout::{FontSystem, LayoutEngine};
    let Some(bytes) = sample("tabs_team.hwpx") else { return };
    let doc = read(&bytes).unwrap();
    let stops: Vec<_> = doc.tab_defs.iter().flat_map(|d| d.stops.iter()).collect();
    assert!(
        stops.iter().any(|s| s.kind == firefly_model::TabKind::Right && s.pos == 48100 && s.leader.is_some()),
        "{stops:?}"
    );
    let mut engine = LayoutEngine::new(FontSystem::new());
    let layout = engine.layout(&doc, None);
    let in_body = layout.sections.iter().flatten().any(|p| p.layout.lines.iter().any(|l| !l.leaders.is_empty()));
    let in_cells = layout
        .pages
        .iter()
        .flat_map(|p| p.cells.iter())
        .any(|b| b.layout.paras.iter().any(|p| p.lines.iter().any(|l| !l.leaders.is_empty())));
    assert!(in_body || in_cells, "끌줄이 있는 줄이 없다");
}

#[test]
#[ignore]
fn break_rule_fit() {
    use firefly_layout::{FontSystem, ParaLayout};
    use firefly_model::NonLatinBreak::Char;
    let mut fonts = FontSystem::new();
    let fixtures = ["wrap.hwpx", "cols2.hwpx", "cols3.hwpx", "link.hwpx", "eq.hwpx", "eq2.hwpx", "shapes.hwpx"];
    let docs = SAMPLES.iter().map(|n| (*n, sample(n))).chain(fixtures.iter().map(|n| (*n, fixture(n))));
    for (name, bytes) in docs {
        let Some(bytes) = bytes else { continue };
        let doc = read(&bytes).unwrap();
        let by_char: Vec<bool> = doc.para_shapes.iter().map(|p| p.non_latin_break == Char).collect();
        let src = doc.source.clone().unwrap();
        let src = src.0.downcast_ref::<HwpxSource>().unwrap();
        let all = doc.sections.iter().flat_map(|s| &s.paras).chain(doc.stories.iter().flat_map(|s| &s.paras));
        for para in all {
            if !by_char[para.para_shape as usize] {
                continue;
            }
            let Some((ss, m)) = src.sections.iter().find_map(|ss| ss.paras.get(&para.id()).map(|m| (ss, m))) else {
                continue;
            };
            let Some(ls) = m.lineseg.clone() else { continue };
            let attr = |s: &str, k: &str| -> i64 {
                let at = s.find(&format!("{k}=\"")).unwrap() + k.len() + 2;
                s[at..at + s[at..].find('"').unwrap()].parse().unwrap()
            };
            let segs: Vec<(i64, i64)> = ss.text[ls]
                .split("<hp:lineseg ")
                .skip(1)
                .map(|s| (attr(s, "textpos"), attr(s, "horzsize")))
                .collect();
            if segs.is_empty() || segs[0].1 <= 0 || para.text().chars().any(|c| c == OBJECT_CHAR || c == '\t') {
                continue;
            }
            let text = para.text();
            let units: Vec<u16> = text.encode_utf16().collect();
            let mut byte_of = vec![0usize; units.len() + 1];
            let mut u = 0;
            for (b, c) in text.char_indices() {
                for k in 0..c.len_utf16() {
                    byte_of[u + k] = b;
                }
                u += c.len_utf16();
            }
            byte_of[u] = text.len();
            let starts: Vec<usize> = segs.iter().map(|s| byte_of[(s.0 as usize).min(units.len())]).collect();
            let probes = ParaLayout::probe_lines(para, &doc, &mut fonts, segs[0].1 as f32, &starts);
            let ps = doc.para_shape(para.para_shape);
            for (k, p) in probes.iter().enumerate() {
                let Some((word_end, content, spaces, next)) = p.word else { continue };
                let cut_word: String = text[word_end..].chars().take_while(|c| *c != ' ').take(12).collect();
                let theirs = starts.get(k + 1).copied().unwrap_or(text.len());
                let class = if theirs == p.char_end {
                    "글자"
                } else if theirs == word_end {
                    "어절"
                } else {
                    "기타"
                };
                let slack = p.avail - content;
                let ch = |b: usize| text[..b.min(text.len())].chars().count();
                println!(
                    "FIT {class} {name} 한글 {} 글자규칙 {} 어절규칙 {} 시작 {}",
                    ch(theirs), ch(p.char_end), ch(word_end), ch(starts[k])
                );
                println!(
                    "FIT {class} {name} 낱말{cut_word} 낱말/폭 {:.2} 줄{} 정렬{:?} 빈자리/크기 {:.2} 빈자리/폭 {:.3} 공백 {spaces} 공백당/크기 {:.2} 폭/크기 {:.1} 줄 {}/{}",
                    next / p.avail,
                    k + 1,
                    ps.align,
                    slack / p.size,
                    slack / p.avail,
                    if spaces > 0 { slack / spaces as f32 / p.size } else { -1.0 },
                    p.avail / p.size,
                    k + 1,
                    probes.len()
                );
            }
        }
    }
}

#[test]
fn write_file_replaces_existing_file() {
    let dir = std::env::temp_dir().join(format!("firefly-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("문서.hwpx");
    let mut ed = Editor::new(Document::new());
    ed.insert_text("처음");
    write_file(&path, &ed.doc).unwrap();
    ed.insert_text(" 다음");
    write_file(&path, &ed.doc).unwrap();
    assert_eq!(read_file(&path).unwrap().plain_text(), "처음 다음");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

fn find_kind(doc: &Document, pred: impl Fn(&ObjectKind) -> bool) -> Option<ObjectKind> {
    doc.sections.iter().flat_map(|s| &s.paras).flat_map(|p| p.objects()).map(|o| o.kind).find(|k| pred(k))
}

fn story_text(doc: &Document, id: StoryId) -> String {
    doc.story(id).paras.iter().map(|p| p.text().replace(OBJECT_CHAR, "#")).collect::<Vec<_>>().join("\n")
}

fn raw_header_text(sec: &str) -> String {
    let start = sec.find("<hp:header ").expect("머리말 요소");
    let end = start + sec[start..].find("</hp:header>").expect("머리말 끝");
    let mut p = crate::xml::Parser::new(&sec[start..end]);
    let (mut out, mut in_t) = (String::new(), false);
    loop {
        match p.next() {
            Ok(crate::xml::Event::Start(t)) => in_t = t.local() == "t",
            Ok(crate::xml::Event::Text(s)) if in_t => out.push_str(&s),
            Ok(crate::xml::Event::End(_)) => in_t = false,
            Ok(crate::xml::Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out
}

#[test]
fn reads_headers_and_page_numbers() {
    if let Some(bytes) = sample("header_form.hwpx") {
        let doc = read(&bytes).unwrap();
        let Some(ObjectKind::HeaderFooter { footer: false, pages: PageSide::Both, story }) =
            find_kind(&doc, |k| matches!(k, ObjectKind::HeaderFooter { .. }))
        else {
            panic!("머리말이 없다");
        };
        let want = raw_header_text(&source(&doc).sections[0].text);
        assert!(!want.is_empty());
        assert_eq!(story_text(&doc, story), want);
        let mut engine = firefly_layout::LayoutEngine::new(firefly_layout::FontSystem::new());
        let layout = engine.layout(&doc, None);
        assert!(layout.pages.iter().all(|p| p.header.as_ref().is_some_and(|b| b.story == story)));
    }
    if let Some(bytes) = sample("official_plan.hwpx") {
        let doc = read(&bytes).unwrap();
        let pn = find_kind(&doc, |k| matches!(k, ObjectKind::PageNum(_)));
        let Some(ObjectKind::PageNum(pn)) = pn else { panic!("쪽 번호가 없다") };
        assert_eq!((pn.pos, pn.format, pn.side), (PageNumPos::BottomCenter, NumFormat::Digit, Some('-')));
        assert!(find_kind(&doc, |k| matches!(k, ObjectKind::NewPageNum(1))).is_some());
        assert_eq!(doc.sections[0].notes.style.suffix, Some(')'));
        assert_eq!(doc.sections[0].notes.above_line, 850);
    }
}

fn strip_tables(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("<hp:tbl ") {
        out.push_str(&rest[..i]);
        let mut depth = 0;
        let mut j = i;
        loop {
            let open = rest[j..].find("<hp:tbl ").map(|k| j + k);
            let close = rest[j..].find("</hp:tbl>").map(|k| j + k).expect("표가 닫히지 않았다");
            match open {
                Some(o) if o < close => {
                    depth += 1;
                    j = o + 1;
                }
                _ => {
                    depth -= 1;
                    j = close + "</hp:tbl>".len();
                    if depth == 0 {
                        break;
                    }
                }
            }
        }
        rest = &rest[j..];
    }
    out.push_str(rest);
    out
}

#[test]
fn page_setup_patches_only_the_page_definition() {
    let Some(bytes) = sample("report_form.hwpx") else { return };
    let doc = read(&bytes).unwrap();
    let orig_sec = source(&doc).sections[0].text.clone();
    let mut ed = Editor::new(doc);
    let mut page = ed.doc.sections[0].page;
    page.landscape = true;
    page.margin.left = 4252;
    page.margin.header = 1134;
    ed.set_page(0, page);
    let back = read(&write(&ed.doc).unwrap()).unwrap();
    assert_eq!(back.sections[0].page, page);
    assert_eq!(back.plain_text(), ed.doc.plain_text());
    let sec = &source(&back).sections[0].text;
    assert_eq!(sec.matches("<hp:secPr").count(), 1);
    assert!(sec.contains(r#"landscape="NARROWLY""#));
    let foot = |s: &str| s[s.find("<hp:footNotePr>").unwrap()..s.find("</hp:footNotePr>").unwrap()].to_string();
    assert_eq!(foot(sec), foot(&orig_sec));
    assert!(!strip_tables(sec).contains("<hp:linesegarray>"));
    assert!(strip_tables(&orig_sec).contains("<hp:linesegarray>"));
    assert_eq!(sec.matches("<hp:tbl ").count(), orig_sec.matches("<hp:tbl ").count());
}

#[test]
fn new_header_footnote_and_page_number_round_trip() {
    for base in [None, sample("report_form.hwpx")] {
        let doc = match &base {
            Some(b) => read(b).unwrap(),
            None => Document::new(),
        };
        let mut ed = Editor::new(doc);
        let header = ed.new_story(vec![Paragraph::from_text("머리말 <글>", 0, 0, 0)]);
        let mut note_para = Paragraph::new(0, 0, 0);
        let auto = ObjectKind::AutoNum { kind: NumKind::Footnote, style: NumStyle::NOTE, num: 1 };
        note_para.push_object(Arc::new(Object::new(auto)), 0);
        note_para.push_str(" 각주 & 내용", 0);
        let note = ed.new_story(vec![note_para]);
        ed.set_selection(Selection::caret(Pos::new(0, 0, 0)));
        ed.insert_object(Arc::new(Object::new(ObjectKind::HeaderFooter {
            footer: false,
            pages: PageSide::Odd,
            story: header,
        })));
        let pn = PageNumber { pos: PageNumPos::BottomRight, format: NumFormat::RomanLower, side: Some('-') };
        ed.insert_object(Arc::new(Object::new(ObjectKind::PageNum(pn))));
        ed.set_selection(Selection::caret(ed.doc_end()));
        ed.insert_text("본문 끝");
        ed.insert_object(Arc::new(Object::new(ObjectKind::Note { endnote: false, story: note })));

        let bytes = write(&ed.doc).unwrap();
        let back = read(&bytes).unwrap();
        let Some(ObjectKind::HeaderFooter { footer: false, pages: PageSide::Odd, story: h }) =
            find_kind(&back, |k| matches!(k, ObjectKind::HeaderFooter { .. }))
        else {
            panic!("머리말이 없다");
        };
        assert_eq!(story_text(&back, h), "머리말 <글>");
        let Some(ObjectKind::Note { endnote: false, story: n }) =
            find_kind(&back, |k| matches!(k, ObjectKind::Note { .. }))
        else {
            panic!("각주가 없다");
        };
        assert_eq!(story_text(&back, n), "# 각주 & 내용");
        assert!(matches!(
            back.story(n).paras[0].objects()[0].kind,
            ObjectKind::AutoNum { kind: NumKind::Footnote, style: NumStyle::NOTE, .. }
        ));
        assert_eq!(find_kind(&back, |k| matches!(k, ObjectKind::PageNum(_))), Some(ObjectKind::PageNum(pn)));
        assert_eq!(back.plain_text(), ed.doc.plain_text());

        let again = read(&write(&back).unwrap()).unwrap();
        assert_eq!(source(&back).sections[0].text, source(&again).sections[0].text);
    }
}

#[test]
fn editing_header_text_rewrites_only_the_header() {
    let Some(bytes) = sample("header_form.hwpx") else { return };
    let doc = read(&bytes).unwrap();
    let Some(ObjectKind::HeaderFooter { story, .. }) =
        find_kind(&doc, |k| matches!(k, ObjectKind::HeaderFooter { .. }))
    else {
        panic!("머리말이 없다");
    };
    let orig = source(&doc).sections[0].text.clone();
    let mut ed = Editor::new(doc);
    let end = ed.doc.story(story).paras[0].len();
    ed.set_selection(Selection::caret(Pos::in_story(story, 0, end)));
    ed.insert_text(" (고침)");
    let back = read(&write(&ed.doc).unwrap()).unwrap();
    let Some(ObjectKind::HeaderFooter { story: h, .. }) =
        find_kind(&back, |k| matches!(k, ObjectKind::HeaderFooter { .. }))
    else {
        panic!("머리말이 없다");
    };
    assert_eq!(story_text(&back, h), format!("{} (고침)", raw_header_text(&orig)));
    let sec = &source(&back).sections[0].text;
    let attrs = |s: &str| s[s.find("<hp:header ").unwrap()..].split('>').next().unwrap().to_string();
    assert_eq!(attrs(sec), attrs(&orig));
    assert_eq!(sec.matches("<hp:secPr").count(), 1);
}

#[test]
fn deleting_everything_keeps_section_definition() {
    let Some(bytes) = sample("report_form.hwpx") else { return };
    let mut ed = Editor::new(read(&bytes).unwrap());
    ed.select_all();
    ed.insert_text("새 내용");
    let back = read(&write(&ed.doc).unwrap()).unwrap();
    assert_eq!(back.plain_text(), "새 내용");
    assert_eq!(back.sections[0].page, ed.doc.sections[0].page);
    assert_eq!(source(&back).sections[0].text.matches("<hp:secPr").count(), 1);
}

fn mutate(data: &mut Vec<u8>, rnd: &mut impl FnMut() -> u64) {
    if data.len() < 2 {
        return;
    }
    let at = |r: u64, len: usize| (r as usize) % len;
    match rnd() % 5 {
        0 => {
            let i = at(rnd(), data.len());
            data[i] = rnd() as u8;
        }
        1 => {
            let i = at(rnd(), data.len());
            let n = (rnd() as usize % 24).min(data.len() - i);
            data.drain(i..i + n);
        }
        2 => {
            let i = at(rnd(), data.len());
            let n = (rnd() as usize % 24).min(data.len() - i);
            let chunk = data[i..i + n].to_vec();
            let j = at(rnd(), data.len());
            data.splice(j..j, chunk);
        }
        3 => {
            let n = at(rnd(), data.len()).max(1);
            data.truncate(n);
        }
        _ => {
            for _ in 0..8 {
                let i = at(rnd(), data.len());
                data[i] ^= 1 << (rnd() % 8);
            }
        }
    }
}

#[test]
fn mutated_hwpx_never_panics() {
    use firefly_layout::{FontSystem, LayoutEngine};
    let rounds: usize = std::env::var("FIREFLY_FUZZ").ok().and_then(|v| v.parse().ok()).unwrap_or(40);
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut engine = LayoutEngine::new(FontSystem::new());
    let mut failures = Vec::new();
    for name in SAMPLES {
        let Some(bytes) = sample(name) else { continue };
        let entries = zip::read(&bytes).unwrap();
        let xml: Vec<usize> = (0..entries.len()).filter(|&i| entries[i].name.ends_with(".xml")).collect();
        for round in 0..rounds {
            let mut data: Vec<Vec<u8>> = entries.iter().map(|e| e.data.clone()).collect();
            let victim = xml[(rnd() as usize) % xml.len()];
            for _ in 0..=(rnd() % 3) {
                mutate(&mut data[victim], &mut rnd);
            }
            let parts: Vec<(&str, &[u8], bool)> =
                entries.iter().zip(&data).map(|(e, d)| (e.name.as_str(), d.as_slice(), e.stored)).collect();
            let zipped = zip::write(&parts);
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if let Ok(doc) = read(&zipped) {
                    let _ = engine.layout(&doc, None);
                    let _ = crate::write(&doc);
                }
            }));
            if result.is_err() {
                failures.push(format!("{name} 변형 {round} ({})", entries[victim].name));
            }
        }
    }
    assert!(failures.is_empty(), "패닉이 난 변형: {failures:?}");
}
fn fixture(name: &str) -> Option<Vec<u8>> {
    std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/hangul").join(name)).ok()
}

#[test]
#[ignore]
fn space_width_probe() {
    use firefly_layout::{FontSystem, ParaLayout};
    let Some(bytes) = fixture("cols2.hwpx") else { return };
    let doc = read(&bytes).unwrap();
    let mut fonts = FontSystem::new();
    for (i, cs) in doc.char_shapes.iter().enumerate() {
        println!("글자 모양 {i}: 크기 {} 글꼴 {:?} use_font_space {} 자간 {:?} 장평 {:?}", cs.height, cs.fonts, cs.use_font_space, cs.spacing, cs.ratio);
    }
    let para = doc.sections[0].paras.iter().find(|p| p.text().contains(' ') && !p.text().contains(firefly_model::OBJECT_CHAR)).unwrap();
    let l = ParaLayout::new(para, &doc, &mut fonts, 1.0e6);
    let text = para.text();
    for c in l.clusters.iter().take(14) {
        println!("{:?} {:.1}", &text[c.start..c.end], c.width);
    }
}
#[test]
fn centered_square_picture_splits_lines_like_hangul() {
    use firefly_layout::{FontSystem, LayoutEngine};
    let Some(bytes) = fixture("wrap.hwpx") else { return };
    let doc = read(&bytes).unwrap();
    let ss = source(&doc);
    let mut engine = LayoutEngine::new(FontSystem::new());
    let l = engine.layout(&doc, None);
    let mut hangul_split = 0;
    let mut ours_split = 0;
    let mut same_break = (0, 0);
    for (pi, para) in doc.sections[0].paras.iter().enumerate() {
        let Some(ls) = ss.sections[0].paras[&para.id()].lineseg.clone() else { continue };
        let segs: Vec<(usize, i32, i32, u32)> = ss.sections[0].text[ls]
            .split("<hp:lineseg ")
            .skip(1)
            .map(|s| {
                let at = |k: &str| s.split(&format!("{k}=\"")).nth(1).and_then(|v| v.split('"').next()).and_then(|v| v.parse::<i64>().ok());
                (at("textpos").unwrap() as usize, at("horzpos").unwrap() as i32, at("horzsize").unwrap() as i32, at("flags").unwrap() as u32)
            })
            .collect();
        let starts: Vec<usize> = segs.iter().filter(|s| s.3 & 0x40000 != 0 && s.3 & 0x20000 == 0).map(|s| s.0).collect();
        hangul_split += starts.len();
        for (page, pl) in l.pages.iter().flat_map(|p| p.lines.iter().map(move |pl| (p, pl))).filter(|(_, pl)| pl.para == pi) {
            let lay = &l.place(0, pi).layout;
            let line = &lay.lines[pl.line];
            let col = pl.x - page.body.x;
            let beside = page.pictures.iter().any(|p| (p.rect.x - page.body.x - 10010.0).abs() < 1.0 && pl.y < p.rect.y + p.rect.h && pl.y + line.height > p.rect.y);
            if !beside {
                assert!(line.gap.is_none());
                continue;
            }
            ours_split += 1;
            let Some((g, end_a)) = line.gap else {
                assert!(pl.line + 1 == lay.lines.len() && col + lay.x_of(pl.line, line.end) <= 10010.0 + 1.0);
                continue;
            };
            assert!(col + end_a <= 10010.0 + 1.0, "왼쪽 토막 끝 {}", col + end_a);
            assert!((col + line.xs[g] - 32510.0).abs() < 1.0, "오른쪽 토막 시작 {}", col + line.xs[g]);
            let b = lay.clusters[line.clusters.start + g].start;
            let head = &para.text()[..b];
            let pos = head.encode_utf16().count() + 7 * head.matches(firefly_model::OBJECT_CHAR).count();
            same_break.1 += 1;
            if starts.iter().any(|&s| s.abs_diff(pos) <= 1) {
                same_break.0 += 1;
            }
        }
    }
    assert_eq!(hangul_split, 10, "한글 파일의 가른 줄 수");
    assert_eq!(ours_split, hangul_split, "Firefly에서 그림 옆을 지나는 줄 수");
    println!("오른쪽 토막 시작 글자가 한글과 같은 줄 {}/{}", same_break.0, same_break.1);
    assert!(same_break.0 >= 2);
}
fn equations(doc: &Document) -> Vec<firefly_model::Equation> {
    doc.sections
        .iter()
        .flat_map(|s| &s.paras)
        .flat_map(|p| p.objects())
        .filter_map(|o| o.equation.as_deref().cloned())
        .collect()
}

#[test]
fn equation_sizes_match_hangul() {
    let mut fonts = firefly_layout::FontSystem::new();
    let mut report = String::new();
    let (mut n, mut bad_h, mut bad_w) = (0, 0, 0);
    for name in ["eq.hwpx", "eq2.hwpx"] {
        let Some(bytes) = fixture(name) else { continue };
        let doc = read(&bytes).unwrap();
        let eqs = equations(&doc);
        assert!(eqs.len() >= 25, "{name}: 수식 {}개", eqs.len());
        for e in eqs {
            n += 1;
            let lay = firefly_layout::layout_equation(&mut fonts, &e.script, e.font_size as f32);
            let asc = e.height as f32 * e.baseline as f32 / 100.0;
            let desc = e.height as f32 - asc;
            let (dw, da, dd) = (lay.width - e.width as f32, lay.ascent - asc, lay.descent - desc);
            let tol = 60.0 + e.height as f32 * 0.006;
            let hb = da.abs() > tol || dd.abs() > tol;
            let wb = dw.abs() > 120.0 + e.width as f32 * 0.08;
            bad_h += hb as usize;
            bad_w += wb as usize;
            report.push_str(&format!(
                "{}{} w {:>6.0}/{:<6} asc {:>5.0}/{:<5.0} desc {:>5.0}/{:<5.0}  {}\n",
                if hb { 'H' } else { ' ' },
                if wb { 'W' } else { ' ' },
                lay.width,
                e.width,
                lay.ascent,
                asc,
                lay.descent,
                desc,
                e.script
            ));
        }
    }
    if n == 0 {
        return;
    }
    println!("{report}");
    assert!(bad_h * 10 <= n, "높이·기준선이 어긋난 수식 {bad_h}/{n}\n{report}");
    assert!(bad_w * 5 <= n, "너비가 어긋난 수식 {bad_w}/{n}\n{report}");
}
#[test]
fn field_params_are_derived_from_the_command_like_hangul() {
    use crate::writer::{date_format, formula_parts};
    assert_eq!(date_format(":1년 2월 3일").as_deref(), Some("YYYY년 M월 D일"));
    assert_eq!(date_format(":1년 2월 3일;만든 날짜").as_deref(), Some("YYYY년 M월 D일"));
    assert_eq!(date_format(":1-2-3 4"), None);
    assert_eq!(date_format("1년"), None);
    assert_eq!(formula_parts("=SUM(C?:I?)??%g,;;0"), Some(("=SUM(C?:I?)", "%g,", "0")));
    assert_eq!(formula_parts("=A1"), None);
}
