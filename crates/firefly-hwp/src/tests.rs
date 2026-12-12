use std::path::PathBuf;

use crate::record::{self, Rec};
use crate::{FileHeader, cfb, inflate};

fn samples() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../samples")
}

fn sample(name: &str) -> Option<Vec<u8>> {
    std::fs::read(samples().join(name)).ok()
}

fn dump_records(out: &mut String, b: &[u8], recs: &[Rec], max_body: usize) {
    use std::fmt::Write;
    for r in recs {
        let body = &b[r.body.clone()];
        let hex: Vec<String> = body.iter().take(max_body).map(|x| format!("{x:02x}")).collect();
        let name = if r.tag == record::CTRL_HEADER && body.len() >= 4 {
            format!(" '{}'", record::ctrl_name(u32::from_le_bytes(body[..4].try_into().unwrap())))
        } else {
            String::new()
        };
        let _ = writeln!(
            out,
            "{}{}{} [{}] {}",
            "  ".repeat(r.level as usize),
            r.tag,
            name,
            body.len(),
            hex.join(" ")
        );
    }
}

#[test]
#[ignore]
fn dump_samples() {
    let dir = std::env::var("FIREFLY_DUMP").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
    let src = std::env::var("FIREFLY_SCAN").map(PathBuf::from).unwrap_or_else(|_| samples());
    for entry in std::fs::read_dir(src).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("hwp") {
            continue;
        }
        let bytes = std::fs::read(&path).unwrap();
        let streams = cfb::read(&bytes).unwrap();
        let mut out = String::new();
        let head = streams.iter().find(|s| s.path == "FileHeader").map(|s| FileHeader::parse(&s.data).unwrap());
        out.push_str(&format!("{head:x?}\n"));
        for s in &streams {
            out.push_str(&format!("== {} ({} bytes)\n", s.path, s.data.len()));
            let is_rec = s.path == "DocInfo" || s.path.starts_with("BodyText/");
            if is_rec {
                let data = if head.is_some_and(|h| h.compressed()) { inflate(&s.data).unwrap() } else { s.data.clone() };
                let recs = record::parse(&data).unwrap();
                dump_records(&mut out, &data, &recs, 96);
            }
        }
        let name = path.file_stem().unwrap().to_string_lossy().to_string();
        std::fs::write(dir.join(format!("{name}.txt")), out).unwrap();
    }
}

#[test]
#[ignore]
fn dump_gso() {
    let src = std::env::var("FIREFLY_SCAN").map(PathBuf::from).unwrap_or_else(|_| samples());
    let dir = std::env::var("FIREFLY_DUMP").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
    let mut files = Vec::new();
    let mut stack = vec![src];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("hwp")) {
                files.push(p);
            }
        }
    }
    files.sort();
    let mut out = String::new();
    let mut seen = std::collections::BTreeMap::<String, usize>::new();
    for path in files {
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let Ok(streams) = cfb::read(&bytes) else { continue };
        let Some(head) = streams.iter().find(|s| s.path == "FileHeader").and_then(|s| FileHeader::parse(&s.data).ok()) else {
            continue;
        };
        let mut kinds_in_file = std::collections::BTreeMap::<String, usize>::new();
        if let Some(prv) = streams.iter().find(|s| s.path == "PrvImage") {
            let ext = if prv.data.starts_with(b"\x89PNG") { "png" } else if prv.data.starts_with(b"GIF") { "gif" } else { "bin" };
            let stem = path.file_stem().unwrap().to_string_lossy();
            let _ = std::fs::write(dir.join(format!("{stem}_prv.{ext}")), &prv.data);
        }
        for s in streams.iter().filter(|s| s.path.starts_with("BodyText/")) {
            let data = if head.compressed() { inflate(&s.data).unwrap_or_default() } else { s.data.clone() };
            let Ok(recs) = record::parse(&data) else { continue };
            let mut i = 0;
            while i < recs.len() {
                let r = &recs[i];
                let body = &data[r.body.clone()];
                if !(r.tag == record::CTRL_HEADER && body.len() >= 4 && body[..4] == *b" osg") {
                    i += 1;
                    continue;
                }
                let end = (i + 1..recs.len()).find(|&k| recs[k].level <= r.level).unwrap_or(recs.len());
                let mut key = String::new();
                for q in &recs[i + 1..end] {
                    if q.tag == record::SHAPE_COMPONENT && q.body.len() >= 4 {
                        let mut id = data[q.body.start..q.body.start + 4].to_vec();
                        id.reverse();
                        key.push_str(&String::from_utf8_lossy(&id));
                    }
                }
                *kinds_in_file.entry(key.clone()).or_default() += 1;
                let n = seen.entry(key.clone()).or_default();
                if *n < 3 && !key.starts_with("$pic") {
                    *n += 1;
                    out.push_str(&format!("### {} {key}\n", path.file_name().unwrap().to_string_lossy()));
                    dump_records(&mut out, &data, &recs[i..end], 600);
                    for q in recs[i + 1..end].iter().filter(|q| q.tag == record::SHAPE_COMPONENT) {
                        let b = &data[q.body.clone()];
                        let n = u16::from_le_bytes([b[50], b[51]]) as usize;
                        let from = 52 + 48 * (1 + 2 * n);
                        let cells: Vec<String> =
                            b.iter().enumerate().skip(from).map(|(k, x)| format!("{k}:{x:02x}")).collect();
                        out.push_str(&format!("    tail {}\n", cells.join(" ")));
                    }
                }
                i = end;
            }
        }
        if !kinds_in_file.is_empty() {
            println!("{}: {kinds_in_file:?}", path.display());
        }
    }
    std::fs::write(dir.join("gso.txt"), out).unwrap();
}

#[test]
#[ignore]
fn survey_header_cells() {
    let src = std::env::var("FIREFLY_SCAN").map(PathBuf::from).unwrap_or_else(|_| samples());
    let mut files = Vec::new();
    let mut stack = vec![src];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("hwp")) {
                files.push(p);
            }
        }
    }
    files.sort();
    for path in files {
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let Ok(streams) = cfb::read(&bytes) else { continue };
        let Some(head) = streams.iter().find(|s| s.path == "FileHeader").and_then(|s| FileHeader::parse(&s.data).ok()) else {
            continue;
        };
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        for s in streams.iter().filter(|s| s.path.starts_with("BodyText/")) {
            let data = if head.compressed() { inflate(&s.data).unwrap_or_default() } else { s.data.clone() };
            let Ok(recs) = record::parse(&data) else { continue };
            for (i, r) in recs.iter().enumerate() {
                if r.tag != record::TABLE {
                    continue;
                }
                let tb = &data[r.body.clone()];
                let props = u32::from_le_bytes(tb[..4].try_into().unwrap_or([0; 4]));
                let end = (i + 1..recs.len()).find(|&k| recs[k].level < r.level).unwrap_or(recs.len());
                let mut rows = std::collections::BTreeMap::<u16, std::collections::BTreeSet<String>>::new();
                for q in recs[i + 1..end].iter().filter(|q| q.tag == record::LIST_HEADER && q.level == r.level) {
                    let b = &data[q.body.clone()];
                    if b.len() < 12 {
                        continue;
                    }
                    let lp = u32::from_le_bytes(b[4..8].try_into().unwrap());
                    let row = u16::from_le_bytes([b[10], b[11]]);
                    rows.entry(row).or_default().insert(format!("{lp:08x}"));
                }
                if props & 4 != 0 || rows.values().take(1).any(|v| v.iter().any(|x| !rows.values().skip(1).any(|w| w.contains(x)))) {
                    let rs: Vec<String> = rows.iter().take(4).map(|(k, v)| format!("{k}:{v:?}")).collect();
                    println!("{name} 표 속성 {props:08x} 반복={} | {}", props & 4 != 0, rs.join(" "));
                }
            }
        }
    }
}

#[test]
#[ignore]
fn survey_fills() {
    let src = std::env::var("FIREFLY_SCAN").map(PathBuf::from).unwrap_or_else(|_| samples());
    let mut files = Vec::new();
    let mut stack = vec![src];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("hwp") || e.eq_ignore_ascii_case("hwt")) {
                files.push(p);
            }
        }
    }
    files.sort();
    let (mut grads, mut shadows) = (0, 0);
    for path in &files {
        let Ok(bytes) = std::fs::read(path) else { continue };
        let Ok(streams) = cfb::read(&bytes) else { continue };
        let Some(head) = streams.iter().find(|s| s.path == "FileHeader").and_then(|s| FileHeader::parse(&s.data).ok()) else {
            continue;
        };
        for s in streams.iter().filter(|s| s.path.starts_with("BodyText/")) {
            let data = if head.compressed() { inflate(&s.data).unwrap_or_default() } else { s.data.clone() };
            let Ok(recs) = record::parse(&data) else { continue };
            for r in recs.iter().filter(|r| r.tag == record::SHAPE_COMPONENT) {
                let b = &data[r.body.clone()];
                if b.len() < 60 || &b[0..4] == b"cip$" || &b[0..4] == b"noc$" {
                    continue;
                }
                let dup = usize::from(b[4..8] == b[0..4]);
                let at = 46 + 4 * dup;
                let n = u16::from_le_bytes([b[at], b[at + 1]]) as usize;
                let fill_at = at + 2 + 48 * (1 + 2 * n) + 13;
                if b.len() < fill_at + 4 {
                    continue;
                }
                let kind = u32::from_le_bytes(b[fill_at..fill_at + 4].try_into().unwrap());
                let rest: Vec<String> = b[fill_at..].iter().take(120).map(|x| format!("{x:02x}")).collect();
                let grad = kind & 4 != 0;
                let shadow_at = match kind {
                    0 => Some(fill_at + 8),
                    1 => Some(fill_at + 4 + 12 + 4 + 1),
                    _ => None,
                };
                let shadow = shadow_at
                    .filter(|&k| b.len() >= k + 4)
                    .map(|k| u32::from_le_bytes(b[k..k + 4].try_into().unwrap()))
                    .unwrap_or(0);
                if grad || shadow != 0 {
                    if grad {
                        grads += 1;
                    } else {
                        shadows += 1;
                    }
                    let id = String::from_utf8_lossy(&b[0..4]).chars().rev().collect::<String>();
                    println!("{} {id} kind={kind:#x} shadow={shadow} len={} fill@{fill_at}: {}", path.file_name().unwrap().to_string_lossy(), b.len(), rest.join(" "));
                }
            }
        }
    }
    println!("파일 {}개, 그러데이션 {grads}, 그림자 {shadows}", files.len());
}
#[test]
#[ignore]
fn survey_captions() {
    let src = std::env::var("FIREFLY_SCAN").map(PathBuf::from).unwrap_or_else(|_| samples());
    let mut files = Vec::new();
    let mut stack = vec![src];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("hwp") || e.eq_ignore_ascii_case("hwt")) {
                files.push(p);
            }
        }
    }
    files.sort();
    let mut shown = 0;
    let mut total = 0;
    let mut bit29 = std::collections::BTreeMap::new();
    for path in &files {
        let Ok(bytes) = std::fs::read(path) else { continue };
        let Ok(streams) = cfb::read(&bytes) else { continue };
        let Some(head) = streams.iter().find(|s| s.path == "FileHeader").and_then(|s| FileHeader::parse(&s.data).ok()) else { continue };
        if head.encrypted() || head.distribution() {
            continue;
        }
        for s in streams.iter().filter(|s| s.path.starts_with("BodyText/")) {
            let Ok(data) = (if head.compressed() { inflate(&s.data) } else { Ok(s.data.clone()) }) else { continue };
            let Ok(recs) = record::parse(&data) else { continue };
            for (i, r) in recs.iter().enumerate() {
                if r.tag != record::CTRL_HEADER || r.body.len() < 4 {
                    continue;
                }
                let name = record::ctrl_name(u32::from_le_bytes(data[r.body.start..r.body.start + 4].try_into().unwrap()));
                if name != "tbl " && name != "gso " && name != "eqed" {
                    continue;
                }
                let attr = u32::from_le_bytes(data.get(r.body.start + 4..r.body.start + 8).and_then(|b| b.try_into().ok()).unwrap_or([0; 4]));
                let has = recs.get(i + 1).is_some_and(|n| n.tag == record::LIST_HEADER && n.level == r.level + 1);
                *bit29.entry((has, attr >> 29 & 1)).or_insert(0usize) += 1;
                let Some(next) = recs.get(i + 1) else { continue };
                if next.tag != record::LIST_HEADER || next.level != r.level + 1 {
                    continue;
                }
                total += 1;
                if shown < 12 {
                    shown += 1;
                    let lh = &data[next.body.clone()];
                    let paras = recs[i + 2..].iter().take_while(|x| x.level > next.level).filter(|x| x.tag == record::PARA_HEADER && x.level == next.level).count();
                    let ctrl = &data[r.body.clone()];
                    println!("{} {name} 캡션 LIST_HEADER {}바이트 {:02X?} 문단 {paras} / CTRL {:02X?}", path.display(), lh.len(), lh, &ctrl[..ctrl.len().min(48)]);
                }
            }
        }
    }
    println!("캡션 {total}개 (파일 {}개), (캡션 있음, bit29) 개수 {bit29:?}", files.len());
}
#[test]
#[ignore]
fn survey_bins() {
    let src = std::env::var("FIREFLY_SCAN").map(PathBuf::from).unwrap_or_else(|_| samples());
    let mut files = Vec::new();
    let mut stack = vec![src];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("hwp") || e.eq_ignore_ascii_case("hwt")) {
                files.push(p);
            }
        }
    }
    files.sort();
    let mut exts = std::collections::BTreeMap::<String, usize>::new();
    let mut shown = 0;
    for path in &files {
        let Ok(doc) = crate::read_file(path) else { continue };
        let mut meta = false;
        for b in &doc.bin_data {
            let e = b.path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
            meta |= e == "wmf" || e == "emf";
            *exts.entry(e).or_default() += 1;
        }
        if meta && shown < 15 {
            shown += 1;
            println!("{}", path.display());
        }
    }
    println!("파일 {}개: {exts:?}", files.len());
}
#[test]
#[ignore]
fn survey_columns() {
    let src = std::env::var("FIREFLY_SCAN").map(PathBuf::from).unwrap_or_else(|_| samples());
    let mut files = Vec::new();
    let mut stack = vec![src];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("hwp") || e.eq_ignore_ascii_case("hwt")) {
                files.push(p);
            }
        }
    }
    files.sort();
    let (total, mut read) = (files.len(), 0);
    for path in files {
        let doc = match crate::read_file(&path) {
            Ok(d) => d,
            Err(e) => {
                println!("못 읽음 {}: {e:?}", path.display());
                continue;
            }
        };
        read += 1;
        let mut found = Vec::new();
        for (s, sec) in doc.sections.iter().enumerate() {
            if sec.page.columns.count > 1 {
                found.push(format!("구역 {s} 첫머리 {:?}", sec.page.columns));
            }
            for (k, p) in sec.paras.iter().enumerate() {
                for o in p.objects() {
                    if let firefly_model::ObjectKind::Columns(c) = o.kind {
                        found.push(format!("구역 {s} 문단 {k} {c:?}"));
                    }
                }
            }
        }
        if !found.is_empty() {
            println!("{}", path.display());
            for f in found {
                println!("    {f}");
            }
        }
    }
    println!("파일 {total}개 중 {read}개 읽음");
}

#[test]
#[ignore]
fn survey_para_heads() {
    let src = std::env::var("FIREFLY_SCAN").map(PathBuf::from).unwrap_or_else(|_| samples());
    let mut files = Vec::new();
    let mut stack = vec![src];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("hwp")) {
                files.push(p);
            }
        }
    }
    files.sort();
    for path in files {
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let Ok(streams) = cfb::read(&bytes) else { continue };
        let Some(head) = streams.iter().find(|s| s.path == "FileHeader").and_then(|s| FileHeader::parse(&s.data).ok()) else {
            continue;
        };
        let Some(info) = streams.iter().find(|s| s.path == "DocInfo") else { continue };
        let data = if head.compressed() { inflate(&info.data).unwrap_or_default() } else { info.data.clone() };
        let Ok(recs) = record::parse(&data) else { continue };
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let mut rows = std::collections::BTreeSet::new();
        for (k, r) in recs.iter().filter(|r| r.tag == record::PARA_SHAPE).enumerate() {
            let b = &data[r.body.clone()];
            let p1 = u32::from_le_bytes(b[..4].try_into().unwrap());
            let kind = (p1 >> 23) & 3;
            if kind == 0 {
                continue;
            }
            let level = (p1 >> 25) & 7;
            let id = u16::from_le_bytes([b[30], b[31]]);
            let tail = if b.len() >= 58 { format!("{:08x}", u32::from_le_bytes(b[54..58].try_into().unwrap())) } else { "-".into() };
            rows.insert(format!("종류 {kind} 수준비트 {level} 번호id {id} 길이 {} 꼬리 {tail} (모양 {k})", b.len()));
        }
        println!("{name} (판 {:?}): {}", head.version, rows.len());
        for r in rows {
            println!("    {r}");
        }
    }
}

#[test]
#[ignore]
fn survey_drawing_pages() {
    use firefly_layout::{FontSystem, LayoutEngine};
    let mut engine = LayoutEngine::new(FontSystem::new());
    let mut names: Vec<_> = std::fs::read_dir(samples()).into_iter().flatten().flatten().map(|e| e.path()).collect();
    names.sort();
    for path in names {
        if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("hwpx")) {
            continue;
        }
        let Ok(doc) = firefly_hwpx::read(&std::fs::read(&path).unwrap()) else { continue };
        let back = crate::read(&crate::write(&doc)).unwrap();
        let count = |engine: &mut LayoutEngine, d: &firefly_model::Document| {
            let lay = engine.layout(d, None);
            for (i, p) in lay.pages.iter().enumerate() {
                for dr in &p.drawings {
                    let mm = |v: f32| (v / 283.465).round();
                    println!(
                        "      쪽 {} 도형 자리(mm) x {} y {} 너비 {} 높이 {}",
                        i + 1,
                        mm(dr.rect.x),
                        mm(dr.rect.y),
                        mm(dr.rect.w),
                        mm(dr.rect.h)
                    );
                }
            }
            lay.pages.iter().map(|p| (p.drawings.len(), p.boxes.len())).collect::<Vec<_>>()
        };
        let (a, b) = (count(&mut engine, &doc), count(&mut engine, &back));
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        println!("{name}: 쪽 {} / HWP {}", a.len(), b.len());
        let kinds = |d: &firefly_model::Document| {
            let mut m = std::collections::BTreeMap::<String, usize>::new();
            let paras = d.sections.iter().flat_map(|s| &s.paras).chain(d.stories.iter().flat_map(|s| &s.paras));
            for p in paras {
                for o in p.objects() {
                    let k = format!("{:?}", o.kind);
                    let k = k.split([' ', '(', '{']).next().unwrap_or("").to_string();
                    *m.entry(k).or_default() += 1;
                }
            }
            m
        };
        let (ka, kb) = (kinds(&doc), kinds(&back));
        if ka != kb {
            println!("    개체 수 원본 {ka:?}");
            println!("    개체 수 HWP  {kb:?}");
        }
        for i in 0..a.len().max(b.len()) {
            let (x, y) = (a.get(i).copied().unwrap_or_default(), b.get(i).copied().unwrap_or_default());
            if x != (0, 0) || y != (0, 0) {
                println!("    쪽 {}: 도형 {} 글상자 {} | HWP 도형 {} 글상자 {}", i + 1, x.0, x.1, y.0, y.1);
            }
        }
    }
}

#[test]
#[ignore]
fn survey_numbered_paragraphs() {
    use firefly_layout::{FontSystem, LayoutEngine};
    let mut engine = LayoutEngine::new(FontSystem::new());
    let mut names: Vec<_> = std::fs::read_dir(samples()).into_iter().flatten().flatten().map(|e| e.path()).collect();
    names.sort();
    for path in names {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let doc = match ext.as_str() {
            "hwp" => crate::read(&bytes).ok(),
            "hwpx" => firefly_hwpx::read(&bytes).ok(),
            _ => continue,
        };
        let Some(doc) = doc else { continue };
        let lay = engine.layout(&doc, None);
        let labels = doc.head_labels();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        println!("{name}: 쪽 {}, 번호 문단 {}", lay.pages.len(), labels.len());
        let row = |where_: String, page: usize, p: &firefly_model::Paragraph, lines: usize| {
            let Some(l) = labels.get(&p.id()) else { return };
            let ps = doc.para_shape(p.para_shape);
            println!(
                "    {where_} 쪽 {page}: {:?} {:?} id{} 수준 {} 글자 {:?} 줄 {lines} 왼여백 {} 첫줄 {} 번호너비고정 {} 너비보정 {} 간격 {:?} 정렬 {:?}",
                l.text,
                ps.heading.kind,
                ps.heading.id,
                ps.heading.level,
                p.len(),
                ps.margin_left,
                ps.indent,
                l.head.inst_width,
                l.head.width_adjust,
                l.head.gap,
                l.head.align,
            );
        };
        for (si, sec) in doc.sections.iter().enumerate() {
            for (pi, p) in sec.paras.iter().enumerate() {
                let place = lay.place(si, pi);
                let page = place.lines.first().map(|l| l.0 + 1).unwrap_or(0);
                row(format!("본문 {si}:{pi}"), page, p, place.lines.len());
                if let Some(h) = &place.layout.head {
                    let size = h.items.iter().map(|i| i.size).fold(0.0, f32::max);
                    let w = h.xs.last().unwrap_or(&0.0) - h.xs.first().unwrap_or(&0.0);
                    println!("        번호 x {:.0} 폭 {w:.0} 글자 크기 {size:.0} → 글 시작 {:.0} (HwpUnit)", h.xs[0], h.xs[0] + w + size * 0.5);
                }
            }
        }
        for (k, story) in doc.stories.iter().enumerate() {
            let id = firefly_model::StoryId(k as u32);
            let page = lay.story_blocks(id).next().map(|(i, _)| i + 1).unwrap_or(0);
            for (pi, p) in story.paras.iter().enumerate() {
                row(format!("글묶음 {k}:{pi}"), page, p, 0);
            }
        }
    }
}

#[test]
#[ignore]
fn compare_files() {
    let (Ok(a), Ok(b)) = (std::env::var("FIREFLY_A"), std::env::var("FIREFLY_B")) else { return };
    let load = |p: &str| {
        let streams = cfb::read(&std::fs::read(p).unwrap()).unwrap();
        let head = FileHeader::parse(&streams.iter().find(|s| s.path == "FileHeader").unwrap().data).unwrap();
        (streams, head)
    };
    let ((sa, ha), (sb, hb)) = (load(&a), load(&b));
    let norm = |d: &[u8]| -> Vec<(u16, u16, Vec<u8>)> {
        let recs = record::parse(d).unwrap();
        recs.iter()
            .filter(|r| r.tag != record::PARA_LINE_SEG)
            .map(|r| {
                let mut body = d[r.body.clone()].to_vec();
                if r.tag == record::PARA_HEADER && body.len() >= 18 {
                    body[16] = 0;
                    body[17] = 0;
                }
                (r.tag, r.level, body)
            })
            .collect()
    };
    for s in &sa {
        let Some(t) = sb.iter().find(|x| x.path == s.path) else {
            println!("B에 없음: {}", s.path);
            continue;
        };
        if s.path == "DocInfo" || s.path.starts_with("BodyText/") {
            let da = if ha.compressed() { inflate(&s.data).unwrap() } else { s.data.clone() };
            let db = if hb.compressed() { inflate(&t.data).unwrap() } else { t.data.clone() };
            let (ra, rb) = (norm(&da), norm(&db));
            println!("{}: 레코드 {} / {}", s.path, ra.len(), rb.len());
            let (mut i, mut j, mut shown) = (0, 0, 0);
            while i < ra.len() && j < rb.len() && shown < 40 {
                if ra[i] == rb[j] {
                    i += 1;
                    j += 1;
                    continue;
                }
                let ahead_b = (j..rb.len().min(j + 40)).find(|&k| rb[k] == ra[i]);
                let ahead_a = (i..ra.len().min(i + 40)).find(|&k| ra[k] == rb[j]);
                let hex = |v: &[u8]| v.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" ");
                match (ahead_a, ahead_b) {
                    (_, Some(k)) => {
                        for r in &rb[j..k] {
                            println!("  B에만 #{j}: tag {} lv {} [{}] {}", r.0, r.1, r.2.len(), hex(&r.2));
                        }
                        j = k;
                    }
                    (Some(k), None) => {
                        for r in &ra[i..k] {
                            println!("  A에만 #{i}: tag {} lv {} [{}] {}", r.0, r.1, r.2.len(), hex(&r.2));
                        }
                        i = k;
                    }
                    _ => {
                        println!("  다름 A#{i} tag {} lv {} [{}] {}", ra[i].0, ra[i].1, ra[i].2.len(), hex(&ra[i].2));
                        println!("       B#{j} tag {} lv {} [{}] {}", rb[j].0, rb[j].1, rb[j].2.len(), hex(&rb[j].2));
                        i += 1;
                        j += 1;
                    }
                }
                shown += 1;
            }
            for r in &ra[i..] {
                println!("  A 끝에 남음: tag {} lv {} [{}]", r.0, r.1, r.2.len());
            }
            for r in &rb[j..] {
                println!("  B 끝에 남음: tag {} lv {} [{}]", r.0, r.1, r.2.len());
            }
        } else if s.data != t.data {
            println!("{}: 다름 ({} / {} 바이트)", s.path, s.data.len(), t.data.len());
        }
    }
    for t in &sb {
        if !sa.iter().any(|s| s.path == t.path) {
            println!("A에 없음: {}", t.path);
        }
    }
}

#[test]
#[ignore]
fn make_variants() {
    let (Ok(a), Ok(b), Ok(dir)) = (std::env::var("FIREFLY_A"), std::env::var("FIREFLY_B"), std::env::var("FIREFLY_DUMP")) else {
        return;
    };
    let dir = PathBuf::from(dir);
    let tag = PathBuf::from(&a).file_stem().unwrap().to_string_lossy().chars().take(4).collect::<String>();
    let sa = cfb::read(&std::fs::read(&a).unwrap()).unwrap();
    let sb = cfb::read(&std::fs::read(&b).unwrap()).unwrap();
    let get = |ss: &[cfb::Stream], p: &str| ss.iter().find(|s| s.path == p).map(|s| s.data.clone()).unwrap();
    let with = |ss: &[cfb::Stream], p: &str, data: Vec<u8>| -> Vec<cfb::Stream> {
        ss.iter().map(|s| cfb::Stream { path: s.path.clone(), data: if s.path == p { data.clone() } else { s.data.clone() } }).collect()
    };
    let strip = |packed: &[u8], top_only: bool| -> Vec<u8> {
        let d = inflate(packed).unwrap();
        let recs = record::parse(&d).unwrap();
        let mut out = Vec::new();
        for r in &recs {
            if r.tag == record::PARA_LINE_SEG && (!top_only || r.level == 1) {
                continue;
            }
            let start = out.len();
            out.extend_from_slice(&d[r.all.clone()]);
            if r.tag == record::PARA_HEADER && (!top_only || r.level == 0) {
                let at = start + (r.body.start - r.all.start) + 16;
                out[at] = 0;
                out[at + 1] = 0;
            }
        }
        crate::deflate(&out)
    };
    let sec = "BodyText/Section0";
    let mut files: Vec<(&str, Vec<cfb::Stream>)> = vec![
        ("1_cfb", sa.clone()),
        ("2_deflate", {
            let s = with(&sa, "DocInfo", crate::deflate(&inflate(&get(&sa, "DocInfo")).unwrap()));
            with(&s, sec, crate::deflate(&inflate(&get(&sa, sec)).unwrap()))
        }),
        ("3_prvtext", with(&sa, "PrvText", get(&sb, "PrvText"))),
        ("4_noseg_top", with(&sa, sec, strip(&get(&sa, sec), true))),
        ("5_noseg_all", with(&sa, sec, strip(&get(&sa, sec), false))),
        ("6_saved_origprv", with(&sb, "PrvText", get(&sa, "PrvText"))),
    ];
    if sb.iter().all(|t| sa.iter().any(|s| s.path == t.path)) {
        files.push(("7_saved_section_only", with(&sa, sec, get(&sb, sec))));
    }
    for (name, streams) in files {
        std::fs::write(dir.join(format!("v_{tag}_{name}.hwp")), cfb::write(&streams)).unwrap();
    }
}

#[test]
#[ignore]
fn make_line_probe() {
    use firefly_model::{Border, BorderFill, Editor, LineShape, Object, Pos, Selection};
    use std::sync::Arc;
    let Ok(dir) = std::env::var("FIREFLY_DUMP") else { return };
    let shapes = [
        ("Solid 실선", LineShape::Solid),
        ("Dash", LineShape::Dash),
        ("Dot", LineShape::Dot),
        ("DashDot", LineShape::DashDot),
        ("DashDotDot", LineShape::DashDotDot),
        ("LongDash", LineShape::LongDash),
        ("Circle", LineShape::Circle),
        ("DoubleSlim", LineShape::DoubleSlim),
        ("SlimThick", LineShape::SlimThick),
        ("ThickSlim", LineShape::ThickSlim),
        ("SlimThickSlim", LineShape::SlimThickSlim),
        ("Wave", LineShape::Wave),
        ("DoubleWave", LineShape::DoubleWave),
    ];
    let mut ed = Editor::new(firefly_model::Document::new());
    ed.set_selection(Selection::caret(Pos::new(0, 0, 0)));
    ed.insert_text("테두리 선 종류 시험 (왼쪽 이름표, 오른쪽 칸의 네 변이 그 선)");
    let plain = ed.doc.intern_border_fill(BorderFill::grid());
    let mut table = firefly_model::Table::new(shapes.len() as u16, 2, 36000, plain, || ed.new_story(Vec::new()));
    for (k, (_, shape)) in shapes.iter().enumerate() {
        let b = Border { shape: Some(*shape), width: 57, color: firefly_model::Color::BLACK };
        let id = ed.doc.intern_border_fill(BorderFill { left: b, right: b, top: b, bottom: b, fill: None });
        for c in table.cells.iter_mut().filter(|c| c.row as usize == k && c.col == 1) {
            c.border_fill = id;
        }
    }
    let labels: Vec<_> = table.cells.iter().filter(|c| c.col == 0).map(|c| (c.row, c.story)).collect();
    ed.insert_block_object(Arc::new(Object::new_table(table)));
    for (row, story) in labels {
        ed.set_selection(Selection::caret(Pos::in_story(story, 0, 0)));
        ed.insert_text(shapes[row as usize].0);
    }
    let dir = PathBuf::from(dir);
    std::fs::write(dir.join("line_probe.hwp"), crate::write(&ed.doc)).unwrap();
    std::fs::write(dir.join("line_probe.hwpx"), firefly_hwpx::write(&ed.doc).unwrap()).unwrap();
}

#[test]
#[ignore]
fn make_break_probe() {
    use firefly_model::{Editor, NonLatinBreak, Pos, Selection};
    let Ok(dir) = std::env::var("FIREFLY_DUMP") else { return };
    let words = "초고속인터넷서비스 제공업체의 정보통신망법위반 사례연구보고서 작성지침안내 ";
    let long = words.repeat(4);
    let mut ed = Editor::new(firefly_model::Document::new());
    ed.set_selection(Selection::caret(Pos::new(0, 0, 0)));
    ed.insert_text("A(어절 단위)\n");
    ed.apply_para_shape(|p| p.non_latin_break = NonLatinBreak::Word);
    ed.insert_text(&long);
    ed.insert_text("\nB(글자 단위)\n");
    ed.apply_para_shape(|p| p.non_latin_break = NonLatinBreak::Char);
    ed.insert_text(&long);
    let dir = PathBuf::from(dir);
    std::fs::write(dir.join("break_probe.hwp"), crate::write(&ed.doc)).unwrap();
    std::fs::write(dir.join("break_probe.hwpx"), firefly_hwpx::write(&ed.doc).unwrap()).unwrap();
}

#[test]
#[ignore]
fn compare_raw() {
    let (Ok(a), Ok(b)) = (std::env::var("FIREFLY_A"), std::env::var("FIREFLY_B")) else { return };
    let load = |p: &str| {
        let streams = cfb::read(&std::fs::read(p).unwrap()).unwrap();
        let s = streams.iter().find(|s| s.path == "BodyText/Section0").unwrap().data.clone();
        inflate(&s).unwrap()
    };
    let (da, db) = (load(&a), load(&b));
    println!("구역 길이 {} / {}", da.len(), db.len());
    let (ra, rb) = (record::parse(&da).unwrap(), record::parse(&db).unwrap());
    println!("레코드 {} / {}", ra.len(), rb.len());
    let hex = |v: &[u8]| v.iter().take(60).map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" ");
    let mut shown = 0;
    for (i, (x, y)) in ra.iter().zip(&rb).enumerate() {
        if da[x.all.clone()] != db[y.all.clone()] {
            println!("#{i} tag {} lv {} / tag {} lv {}", x.tag, x.level, y.tag, y.level);
            println!("   A {}", hex(&da[x.all.clone()]));
            println!("   B {}", hex(&db[y.all.clone()]));
            shown += 1;
            if shown >= 12 {
                break;
            }
        }
    }
}

#[test]
#[ignore]
fn make_probe() {
    use firefly_model::{Editor, Object, Pos, Selection};
    use std::sync::Arc;
    let Ok(dir) = std::env::var("FIREFLY_DUMP") else { return };
    let bits: [[u32; 6]; 3] = [[17, 18, 19, 20, 21, 22], [23, 24, 25, 26, 27, 28], [29, 30, 31, 16, 7, 8]];
    let mut ed = Editor::new(firefly_model::Document::new());
    ed.set_selection(Selection::caret(Pos::new(0, 0, 0)));
    ed.insert_text("속성 비트 시험");
    let bf = ed.doc.intern_border_fill(firefly_model::BorderFill::grid());
    for (k, row) in bits.iter().enumerate() {
        let pi = ed.doc.sections[0].paras.len() - 1;
        let end = ed.doc.sections[0].paras[pi].len();
        ed.set_selection(Selection::caret(Pos::new(0, pi, end)));
        ed.insert_text(&format!("\n표{k}"));
        let t = firefly_model::Table::new(2, 6, 42000, bf, || ed.new_story(Vec::new()));
        let cells: Vec<_> = t.cells.iter().map(|c| (c.row, c.col, c.story)).collect();
        ed.insert_block_object(Arc::new(Object::new_table(t)));
        for (r, c, story) in cells {
            ed.set_selection(Selection::caret(Pos::in_story(story, 0, 0)));
            ed.insert_text(&if r == 0 { format!("b{}", row[c as usize]) } else { format!("{k}-{c}") });
        }
    }
    let mut streams = cfb::read(&crate::write(&ed.doc)).unwrap();
    let sec = streams.iter_mut().find(|s| s.path == "BodyText/Section0").unwrap();
    let mut d = inflate(&sec.data).unwrap();
    let recs = record::parse(&d).unwrap();
    let mut table: Option<(usize, u16)> = None;
    let mut count = 0;
    for r in &recs {
        let b = r.body.start;
        if r.tag == record::TABLE {
            let k = count;
            count += 1;
            let props = u32::from_le_bytes(d[b..b + 4].try_into().unwrap()) & !3 | k as u32 | 4;
            d[b..b + 4].copy_from_slice(&props.to_le_bytes());
            table = Some((k, r.level));
        } else if r.tag == record::LIST_HEADER && r.body.len() >= 47 {
            let Some((k, level)) = table else { continue };
            if r.level != level {
                continue;
            }
            let (col, row) = (u16::from_le_bytes([d[b + 8], d[b + 9]]), u16::from_le_bytes([d[b + 10], d[b + 11]]));
            if row == 0 {
                let props = u32::from_le_bytes(d[b + 4..b + 8].try_into().unwrap()) | 1 << bits[k][col as usize];
                d[b + 4..b + 8].copy_from_slice(&props.to_le_bytes());
            }
        }
    }
    assert_eq!(count, 3);
    sec.data = crate::deflate(&d);
    std::fs::write(PathBuf::from(dir).join("probe_bits.hwp"), cfb::write(&streams)).unwrap();
}

fn line_count_matches(mode: u8, only: Option<&str>) -> Vec<(String, usize, usize)> {
    use firefly_layout::{FontSystem, LayoutEngine};
    let mut out = Vec::new();
    let fixtures = ["wrap.hwp", "cols2.hwp", "cols3.hwp", "link.hwp", "eq.hwp", "eq2.hwp", "shapes.hwp"];
    let fixtures = fixtures.iter().filter_map(|n| fixture(n).map(|b| (n.to_string(), b)));
    for (name, bytes) in hwp_samples().into_iter().chain(fixtures) {
        if only.is_some_and(|o| o != name) {
            continue;
        }
        let mut doc = crate::read(&bytes).unwrap();
        use firefly_model::NonLatinBreak::{Char as BreakWord, Word as KeepWord};
        for ps in &mut doc.para_shapes {
            ps.non_latin_break = match (mode, ps.non_latin_break) {
                (1, BreakWord) | (2, _) => KeepWord,
                (1, KeepWord) | (3, _) => BreakWord,
                (_, v) => v,
            };
        }
        let mut fonts = FontSystem::new();
        let _ = LayoutEngine::new(FontSystem::new());
        let src = doc.source.as_ref().and_then(|s| s.0.downcast_ref::<crate::HwpSource>()).unwrap();
        let (mut total, mut same) = (0, 0);
        let all = doc.sections.iter().flat_map(|s| &s.paras).chain(doc.stories.iter().flat_map(|s| &s.paras));
        for para in all {
            let Some((ss, m)) = src.sections.iter().find_map(|ss| ss.paras.get(&para.id()).map(|m| (ss, m))) else {
                continue;
            };
            let Some(range) = m.line_seg.clone() else { continue };
            let piece = &ss.data[range];
            let recs = record::parse(piece).unwrap();
            let body = &piece[recs[0].body.clone()];
            let hangul = body.len() / 36;
            let width = i32::from_le_bytes(body[28..32].try_into().unwrap()) as f32;
            if hangul == 0 || width <= 0.0 || m.has_head || para.text().chars().any(|c| c == firefly_model::OBJECT_CHAR || c == '\t') {
                continue;
            }
            total += 1;
            let l = firefly_layout::ParaLayout::new(para, &doc, &mut fonts, width);
            let text = para.text();
            let ours: Vec<usize> = l.lines.iter().map(|ln| text[..ln.start].encode_utf16().count()).collect();
            let theirs: Vec<usize> = (0..hangul)
                .map(|k| u32::from_le_bytes(body[k * 36..k * 36 + 4].try_into().unwrap()) as usize)
                .collect();
            if ours == theirs {
                same += 1;
            } else if only.is_some() {
                println!("  다름 {:?}: 한글 {:?} / Firefly {:?}", text.chars().take(14).collect::<String>(), theirs, ours);
            }
        }
        out.push((name, same, total));
    }
    out
}

fn break_rule_votes() -> Vec<(String, bool, bool, bool)> {
    use firefly_layout::FontSystem;
    use firefly_model::NonLatinBreak::{Char as BreakWord, Word as KeepWord};
    let mut out = Vec::new();
    for (name, bytes) in hwp_samples() {
        let mut doc = crate::read(&bytes).unwrap();
        let bit: Vec<bool> = doc.para_shapes.iter().map(|p| p.non_latin_break == BreakWord).collect();
        let mut fonts = FontSystem::new();
        let src_ptr = doc.source.clone();
        let src = src_ptr.as_ref().and_then(|s| s.0.downcast_ref::<crate::HwpSource>()).unwrap();
        let mut keys = Vec::new();
        let all = doc.sections.iter().flat_map(|s| &s.paras).chain(doc.stories.iter().flat_map(|s| &s.paras));
        for para in all {
            let Some((ss, m)) = src.sections.iter().find_map(|ss| ss.paras.get(&para.id()).map(|m| (ss, m))) else {
                continue;
            };
            let Some(range) = m.line_seg.clone() else { continue };
            let piece = &ss.data[range];
            let recs = record::parse(piece).unwrap();
            let body = &piece[recs[0].body.clone()];
            let width = i32::from_le_bytes(body[28..32].try_into().unwrap()) as f32;
            let n = body.len() / 36;
            if n == 0 || width <= 0.0 || m.has_head || para.text().chars().any(|c| c == firefly_model::OBJECT_CHAR || c == '\t') {
                continue;
            }
            let theirs: Vec<usize> =
                (0..n).map(|k| u32::from_le_bytes(body[k * 36..k * 36 + 4].try_into().unwrap()) as usize).collect();
            keys.push((para.clone(), width, theirs, bit[para.para_shape as usize]));
        }
        let mut results = [Vec::new(), Vec::new()];
        for (k, rule) in [KeepWord, BreakWord].into_iter().enumerate() {
            for ps in &mut doc.para_shapes {
                ps.non_latin_break = rule;
            }
            for (para, width, theirs, _) in &keys {
                let l = firefly_layout::ParaLayout::new(para, &doc, &mut fonts, *width);
                let text = para.text();
                let ours: Vec<usize> = l.lines.iter().map(|ln| text[..ln.start].encode_utf16().count()).collect();
                results[k].push(&ours == theirs);
            }
        }
        for (i, (para, width, theirs, b)) in keys.iter().enumerate() {
            if results[0][i] != results[1][i] && std::env::var("FIREFLY_SHOW").is_ok() {
                println!(
                    "  {name} 비트7={b} 어절식 {} 글자식 {}: 너비 {width} 한글 줄 시작 {theirs:?} {:?}",
                    results[0][i],
                    results[1][i],
                    para.text().chars().take(30).collect::<String>()
                );
            }
            out.push((name.clone(), *b, results[0][i], results[1][i]));
        }
    }
    out
}

#[test]
#[ignore]
fn break_rule_vote() {
    let votes = break_rule_votes();
    for bit in [false, true] {
        let differing: Vec<_> = votes.iter().filter(|v| v.1 == bit && v.2 != v.3).collect();
        let keep = differing.iter().filter(|v| v.2).count();
        let brk = differing.iter().filter(|v| v.3).count();
        println!("비트7={bit}: 두 규칙이 갈리는 문단 {} 중 한글이 어절식 {keep}, 글자식 {brk}", differing.len());
    }
}

#[test]
#[ignore]
fn line_breaks_vs_hangul() {
    if let Ok(one) = std::env::var("FIREFLY_ONE") {
        line_count_matches(0, Some(&one));
        return;
    }
    let runs: Vec<_> = (0..4).map(|m| line_count_matches(m, None)).collect();
    for k in 0..runs[0].len() {
        let (name, _, t) = &runs[0][k];
        println!(
            "{name}: 현재 해석 {} / 뒤집기 {} / 모두 어절 {} / 모두 글자 {}  (문단 {t})",
            runs[0][k].1, runs[1][k].1, runs[2][k].1, runs[3][k].1
        );
    }
}

#[test]
#[ignore]
fn count_gso() {
    for (name, bytes) in hwp_samples() {
        let doc = crate::read(&bytes).unwrap();
        let all = doc.sections.iter().flat_map(|s| &s.paras).chain(doc.stories.iter().flat_map(|s| &s.paras));
        let mut drawings = 0;
        let mut kinds = std::collections::BTreeMap::<String, usize>::new();
        for p in all {
            for o in p.objects() {
                if o.kind == firefly_model::ObjectKind::Drawing {
                    drawings += 1;
                    if let Some(raw) = o.raw.downcast_ref::<crate::HwpRaw>() {
                        let recs = record::parse(&raw.recs).unwrap_or_default();
                        for r in recs.iter().filter(|r| r.tag == record::SHAPE_COMPONENT) {
                            let id = &raw.recs[r.body.start..r.body.start + 4.min(r.body.len())];
                            let mut s: Vec<u8> = id.to_vec();
                            s.reverse();
                            *kinds.entry(String::from_utf8_lossy(&s).into_owned()).or_default() += 1;
                        }
                    }
                }
            }
        }
        println!("{name}: 그리기 개체 {drawings}개 {kinds:?}");
    }
}

#[test]
#[ignore]
fn break_rule_fit() {
    use firefly_layout::{FontSystem, ParaLayout};
    use firefly_model::NonLatinBreak::Char;
    let mut fonts = FontSystem::new();
    for (name, bytes) in hwp_samples() {
        let doc = crate::read(&bytes).unwrap();
        let src = doc.source.clone();
        let src = src.as_ref().and_then(|s| s.0.downcast_ref::<crate::HwpSource>()).unwrap();
        let all = doc.sections.iter().flat_map(|s| &s.paras).chain(doc.stories.iter().flat_map(|s| &s.paras));
        for para in all {
            if doc.para_shape(para.para_shape).non_latin_break != Char {
                continue;
            }
            let Some((ss, m)) = src.sections.iter().find_map(|ss| ss.paras.get(&para.id()).map(|m| (ss, m))) else {
                continue;
            };
            let Some(range) = m.line_seg.clone() else { continue };
            let piece = &ss.data[range];
            let recs = record::parse(piece).unwrap();
            let body = &piece[recs[0].body.clone()];
            let width = i32::from_le_bytes(body[28..32].try_into().unwrap()) as f32;
            let n = body.len() / 36;
            if n == 0 || width <= 0.0 || m.has_head || para.text().chars().any(|c| c == firefly_model::OBJECT_CHAR || c == '\t') {
                continue;
            }
            let text = para.text();
            let theirs_u16: Vec<usize> =
                (0..n).map(|k| u32::from_le_bytes(body[k * 36..k * 36 + 4].try_into().unwrap()) as usize).collect();
            let mut byte_of = vec![0usize; text.encode_utf16().count() + 1];
            let mut u = 0;
            for (b, c) in text.char_indices() {
                for k in 0..c.len_utf16() {
                    byte_of[u + k] = b;
                }
                u += c.len_utf16();
            }
            byte_of[u] = text.len();
            let starts: Vec<usize> = theirs_u16.iter().map(|&p| byte_of[p.min(u)]).collect();
            let probes = ParaLayout::probe_lines(para, &doc, &mut fonts, width, &starts);
            let ps = doc.para_shape(para.para_shape);
            for (k, p) in probes.iter().enumerate() {
                let Some((word_end, content, spaces, next)) = p.word else { continue };
                let theirs = starts.get(k + 1).copied().unwrap_or(text.len());
                let class = if theirs == p.char_end {
                    "글자"
                } else if theirs == word_end {
                    "어절"
                } else {
                    "기타"
                };
                let cut_word: String = text[word_end..].chars().take_while(|c| *c != ' ').take(12).collect();
                let slack = p.avail - content;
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

fn check_paragraph_records(name: &str, bytes: &[u8]) {
    let streams = cfb::read(bytes).unwrap();
    let head = FileHeader::parse(&streams.iter().find(|s| s.path == "FileHeader").unwrap().data).unwrap();
    for s in streams.iter().filter(|s| s.path.starts_with("BodyText/")) {
        let data = if head.compressed() { inflate(&s.data).unwrap() } else { s.data.clone() };
        let recs = record::parse(&data).unwrap();
        for (i, r) in recs.iter().enumerate() {
            if r.tag != record::PARA_HEADER {
                continue;
            }
            let h = &data[r.body.clone()];
            let nchars = (u32::from_le_bytes(h[0..4].try_into().unwrap()) & 0x7FFF_FFFF) as usize;
            let shapes = u16::from_le_bytes([h[12], h[13]]) as usize;
            let segs = u16::from_le_bytes([h[16], h[17]]) as usize;
            let end = record::subtree_end(&recs, i);
            let own = |tag: u16| recs[i + 1..end].iter().filter(move |c| c.tag == tag && c.level == r.level + 1);
            let here = format!("{name} {} #{i}", s.path);
            let texts: Vec<_> = own(record::PARA_TEXT).collect();
            match texts.first() {
                Some(t) => assert_eq!(t.body.len(), nchars * 2, "{here}: 글자 수와 PARA_TEXT"),
                None => assert!(nchars <= 1, "{here}: 글이 없는데 글자 수 {nchars}"),
            }
            let cs: Vec<_> = own(record::PARA_CHAR_SHAPE).collect();
            assert_eq!(cs.iter().map(|c| c.body.len()).sum::<usize>(), shapes * 8, "{here}: 글자 모양 수");
            let ls: Vec<_> = own(record::PARA_LINE_SEG).collect();
            assert_eq!(ls.iter().map(|c| c.body.len()).sum::<usize>(), segs * 36, "{here}: 줄 수 {segs}와 PARA_LINE_SEG");
            assert!(ls.len() <= 1 && cs.len() <= 1 && texts.len() <= 1, "{here}: 같은 레코드가 둘 이상");
        }
    }
}

#[test]
fn paragraph_headers_match_records_after_edits() {
    use firefly_model::{Editor, Pos, Selection};
    for (name, bytes) in hwp_samples() {
        let doc = crate::read(&bytes).unwrap();
        check_paragraph_records(&format!("{name} 그대로"), &crate::write(&doc));
        let mut ed = Editor::new(doc);
        ed.set_selection(Selection::caret(Pos::new(0, 0, 0)));
        ed.insert_text("앞에 넣은 글 ");
        check_paragraph_records(&format!("{name} 첫 문단 수정"), &crate::write(&ed.doc));
    }
}

fn hwp_samples() -> Vec<(String, Vec<u8>)> {
    let Ok(dir) = std::fs::read_dir(samples()) else { return Vec::new() };
    let mut out: Vec<_> = dir
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("hwp"))
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read(&p).unwrap()))
        .collect();
    out.sort();
    out
}

#[test]
#[ignore]
fn scan_controls() {
    let Ok(dir) = std::env::var("FIREFLY_SCAN") else { return };
    let out_dir = std::env::var("FIREFLY_DUMP").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
    let mut seen = std::collections::BTreeMap::<String, String>::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let path = e.path();
        if !matches!(path.extension().and_then(|x| x.to_str()).map(|x| x.to_ascii_lowercase()).as_deref(), Some("hwp" | "hwt")) {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let Ok(streams) = cfb::read(&bytes) else { continue };
        let Some(head) = streams.iter().find(|s| s.path == "FileHeader").and_then(|s| FileHeader::parse(&s.data).ok()) else {
            continue;
        };
        if head.encrypted() || head.distribution() {
            continue;
        }
        for s in streams.iter().filter(|s| s.path.starts_with("BodyText/")) {
            let Ok(data) = (if head.compressed() { inflate(&s.data) } else { Ok(s.data.clone()) }) else { continue };
            let Ok(recs) = record::parse(&data) else { continue };
            for (i, r) in recs.iter().enumerate() {
                if r.tag != record::CTRL_HEADER || r.body.len() < 4 {
                    continue;
                }
                let name = record::ctrl_name(u32::from_le_bytes(data[r.body.start..r.body.start + 4].try_into().unwrap()));
                if seen.contains_key(&name) {
                    continue;
                }
                let end = record::subtree_end(&recs, i).min(i + 4);
                let mut txt = format!("{:x} {}\n", head.version, path.file_name().unwrap().to_string_lossy().len());
                dump_records(&mut txt, &data, &recs[i..end], 64);
                seen.insert(name, txt);
            }
        }
    }
    let mut out = String::new();
    for (k, v) in seen {
        out.push_str(&format!("==== '{k}'\n{v}"));
    }
    std::fs::write(out_dir.join("controls.txt"), out).unwrap();
}

#[test]
fn column_settings_round_trip_for_new_and_existing_documents() {
    use firefly_model::ColumnDef;
    let two = ColumnDef::even(2, 1700, true);
    let mut doc = firefly_model::Document::new();
    doc.sections[0].page.columns = two;
    let back = crate::read(&crate::write(&doc)).unwrap();
    assert_eq!(back.sections[0].page.columns, two);
    for (name, bytes) in hwp_samples() {
        let mut doc = crate::read(&bytes).unwrap();
        doc.sections[0].page.columns = two;
        let back = crate::read(&crate::write(&doc)).unwrap();
        assert_eq!(back.sections[0].page.columns, two, "{name}");
        assert_eq!(texts(&back), texts(&doc), "{name}");
        let mut again = back;
        again.sections[0].page.columns = ColumnDef::default();
        let back = crate::read(&crate::write(&again)).unwrap();
        assert_eq!(back.sections[0].page.columns.count, 1, "{name}");
    }
}

#[test]
fn mid_section_column_changes_round_trip() {
    use firefly_model::{ColumnDef, Editor, Object, ObjectKind, Pos};
    let two = ColumnDef::even(2, 1700, true);
    let mut ed = Editor::new(firefly_model::Document::new());
    ed.insert_text("제목\n본문\n끝");
    ed.insert_object_at(Pos::new(0, 1, 0), std::sync::Arc::new(Object::new(ObjectKind::Columns(two))));
    ed.insert_object_at(Pos::new(0, 2, 0), std::sync::Arc::new(Object::new(ObjectKind::Columns(ColumnDef::default()))));
    let back = crate::read(&crate::write(&ed.doc)).unwrap();
    let kinds: Vec<Option<ColumnDef>> = back.sections[0]
        .paras
        .iter()
        .map(|p| p.objects().iter().find_map(|o| if let ObjectKind::Columns(c) = o.kind { Some(c) } else { None }))
        .collect();
    assert_eq!(kinds, vec![None, Some(two), Some(ColumnDef::default())]);
}

#[test]
fn numbering_and_bullet_definitions_round_trip() {
    use firefly_model::{Align, Bullet, HeadGap, Heading, HeadingKind, NumFormat, Numbering, ParaHead, ParaShape, Paragraph};
    let mut doc = firefly_model::Document::new();
    let mut list = Numbering::outline();
    list.levels[0].start = 3;
    list.levels[1].format = NumFormat::RomanUpper;
    list.levels[1].gap = HeadGap::Unit(400);
    list.levels[1].char_shape = Some(1);
    list.levels[2].align = Align::Right;
    list.levels[2].inst_width = false;
    list.levels[2].width_adjust = 1200;
    doc.numberings.push(list);
    doc.outline = 2;
    let mut bullet = ParaHead::new(NumFormat::Symbol, "◆");
    bullet.char_shape = Some(0);
    doc.bullets.push(Bullet { head: bullet, checked: Some('☑') });
    let mut paras = Vec::new();
    for (kind, id, level) in
        [(HeadingKind::Outline, 0, 0), (HeadingKind::Outline, 0, 1), (HeadingKind::Number, 2, 2), (HeadingKind::Bullet, 1, 0)]
    {
        let ps = doc.intern_para_shape(ParaShape { heading: Heading { kind, id, level }, ..ParaShape::default() });
        paras.push(Paragraph::from_text("내용", 0, ps, 0));
    }
    doc.sections[0].paras = paras;
    let back = crate::read(&crate::write(&doc)).unwrap();
    assert_eq!(back.numberings, doc.numberings);
    assert_eq!(back.bullets, doc.bullets);
    assert_eq!(back.outline, 2);
    let labels = |d: &firefly_model::Document| {
        let m = d.head_labels();
        d.sections[0].paras.iter().map(|p| m.get(&p.id()).map(|l| l.text.clone()).unwrap_or_default()).collect::<Vec<_>>()
    };
    assert_eq!(labels(&back), ["3.", "I.", "1)", "◆"]);
}

#[test]
fn paragraph_level_is_written_in_the_para_shape_tail() {
    use firefly_model::{Heading, HeadingKind, ParaShape, Paragraph};
    let mut doc = firefly_model::Document::new();
    let mut paras = Vec::new();
    for level in [0u8, 1, 6, 8] {
        let ps = doc.intern_para_shape(ParaShape { heading: Heading { kind: HeadingKind::Outline, id: 0, level }, ..ParaShape::default() });
        paras.push(Paragraph::from_text("내용", 0, ps, 0));
    }
    doc.sections[0].paras = paras;
    let bytes = crate::write(&doc);
    let streams = cfb::read(&bytes).unwrap();
    let info = inflate(&streams.iter().find(|s| s.path == "DocInfo").unwrap().data).unwrap();
    let recs = record::parse(&info).unwrap();
    let mut seen = Vec::new();
    for r in recs.iter().filter(|r| r.tag == record::PARA_SHAPE) {
        let b = &info[r.body.clone()];
        assert_eq!(b.len(), 58);
        let p1 = u32::from_le_bytes(b[..4].try_into().unwrap());
        if (p1 >> 23) & 3 == 1 {
            let tail = u32::from_le_bytes(b[54..58].try_into().unwrap());
            assert_eq!((p1 >> 25) & 7, tail.min(6));
            seen.push(tail);
        }
    }
    for level in [0, 1, 6, 8] {
        assert!(seen.contains(&level), "{seen:?}");
    }
    let back = crate::read(&bytes).unwrap();
    let levels: Vec<u8> = back.sections[0].paras.iter().map(|p| back.para_shape(p.para_shape).heading.level).collect();
    assert_eq!(levels, [0, 1, 6, 8]);
    if let Ok(bytes) = std::fs::read(samples().join("math_activity.hwp")) {
        let doc = crate::read(&bytes).unwrap();
        let mut outline: Vec<u8> =
            doc.para_shapes.iter().filter(|p| p.heading.kind == HeadingKind::Outline).map(|p| p.heading.level).collect();
        outline.sort();
        outline.dedup();
        assert_eq!(outline, (0..10).collect::<Vec<u8>>());
    }
}

#[test]
fn hwpx_numbering_definitions_survive_conversion_to_hwp() {
    let Some(bytes) = std::fs::read(samples().join("official_plan.hwpx")).ok() else { return };
    let doc = firefly_hwpx::read(&bytes).unwrap();
    assert!(!doc.numberings.is_empty());
    let back = crate::read(&crate::write(&doc)).unwrap();
    assert_eq!(back.numberings.len(), doc.numberings.len());
    for (a, b) in back.numberings.iter().zip(&doc.numberings) {
        assert_eq!(a.levels[..7], b.levels[..7]);
    }
    assert_eq!(back.outline, doc.outline);
}

#[test]
#[ignore]
fn numbering_survey() {
    use firefly_model::HeadingKind;
    for (name, bytes) in hwp_samples() {
        let streams = cfb::read(&bytes).unwrap();
        let head = streams.iter().find(|s| s.path == "FileHeader").map(|s| FileHeader::parse(&s.data).unwrap());
        if let Some(s) = streams.iter().find(|s| s.path == "DocInfo") {
            let data = if head.is_some_and(|h| h.compressed()) { inflate(&s.data).unwrap() } else { s.data.clone() };
            for r in record::parse(&data).unwrap().iter().filter(|r| r.tag == record::NUMBERING) {
                let mut c = record::Cur::new(&data[r.body.clone()]);
                let mut attrs = Vec::new();
                for _ in 0..7 {
                    attrs.push(format!("{:#x}", c.u32()));
                    c.bytes(8);
                    let _ = c.wstr();
                }
                println!("  {name}: raw level attrs {}", attrs.join(" "));
            }
        }
        let doc = crate::read(&bytes).unwrap();
        println!("== {name}: outline={} numberings={} bullets={}", doc.outline, doc.numberings.len(), doc.bullets.len());
        for (i, n) in doc.numberings.iter().enumerate() {
            let lv: Vec<String> = n
                .levels
                .iter()
                .map(|l| format!("{:?}/{:?}/inst{}/auto{}/{:?}/adj{}/{:?}/'{}'@{}", l.format, l.align, l.inst_width as u8, l.auto_indent as u8, l.gap, l.width_adjust, l.char_shape, l.text, l.start))
                .collect();
            println!("  numbering {} start={}: {}", i + 1, n.start, lv.join(" | "));
        }
        for (i, b) in doc.bullets.iter().enumerate() {
            println!("  bullet {}: '{}' U+{:X} {:?}", i + 1, b.head.text, b.head.text.chars().next().map_or(0, |c| c as u32), b.head.gap);
        }
        let used: Vec<String> = doc
            .para_shapes
            .iter()
            .enumerate()
            .filter(|(_, p)| p.heading.kind != HeadingKind::None)
            .map(|(i, p)| format!("ps{i}:{:?}/id{}/lv{}/ml{}/ind{}", p.heading.kind, p.heading.id, p.heading.level, p.margin_left, p.indent))
            .collect();
        println!("  para shapes with heading: {}", used.join(" "));
        let labels = doc.head_labels();
        println!("  labelled paragraphs: {}", labels.len());
    }
}

#[test]
fn samples_read_into_model() {
    for (name, bytes) in hwp_samples() {
        let doc = crate::read(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(!doc.sections.is_empty(), "{name}");
        let mut pics = 0;
        let mut walk = |paras: &[firefly_model::Paragraph]| {
            for p in paras {
                for o in p.objects() {
                    if let Some(pic) = &o.picture {
                        pics += 1;
                        assert!(doc.bin(&pic.bin).is_some(), "{name}: bin {}", pic.bin);
                    }
                }
            }
        };
        for s in &doc.sections {
            walk(&s.paras);
        }
        for st in &doc.stories {
            walk(&st.paras);
        }
        if name == "math_activity.hwp" {
            assert_eq!(pics, 3);
        }
    }
}

#[test]
fn drawings_are_read_with_transforms_applied() {
    use firefly_model::{Color, Fill, Geom};
    for (name, bytes) in hwp_samples() {
        let doc = crate::read(&bytes).unwrap();
        let all: Vec<_> = doc
            .sections
            .iter()
            .flat_map(|s| &s.paras)
            .chain(doc.stories.iter().flat_map(|s| &s.paras))
            .flat_map(|p| p.objects().iter().filter_map(|o| o.drawing.as_deref()))
            .collect();
        for d in &all {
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
            }
        }
        if name != "welcome.hwp" {
            continue;
        }
        assert_eq!(all.len(), 4, "도형 개체 수");
        let shapes: Vec<_> = all.iter().flat_map(|d| &d.shapes).collect();
        assert_eq!(shapes.len(), 4);
        let page = all.iter().find(|d| d.width > 50000).expect("쪽 크기 사각형");
        let s = &page.shapes[0];
        assert!(matches!(s.geom, Geom::Rect { round: 0, .. }));
        assert_eq!(s.fill, Fill::Solid(Color(0x009AD7)));
        assert!(s.stroke.is_none());
        let (x, y, w, h) = s.geom.bounds();
        assert!(x.abs() < 2.0 && y.abs() < 2.0 && (w - page.width as f32).abs() < 2.0 && (h - page.height as f32).abs() < 2.0);
        let tb = shapes.iter().find(|s| s.text.is_some()).expect("글상자");
        let t = tb.text.as_ref().unwrap();
        assert_eq!(doc.story(t.story).paras.len(), 2);
        assert!(doc.story(t.story).paras.iter().any(|p| !p.is_empty()));
        assert_eq!(t.margin, [283; 4]);
        assert_eq!(t.valign, firefly_model::CellAlign::Center);
        assert!(tb.stroke.is_none() && tb.fill == Fill::None);
        let ellipses = shapes.iter().filter(|s| matches!(s.geom, Geom::Ellipse { .. })).count();
        assert_eq!(ellipses, 2);
    }
}

fn texts(doc: &firefly_model::Document) -> Vec<Vec<String>> {
    crate::all_texts(doc)
}

#[test]
fn unchanged_documents_write_back_identically() {
    for (name, bytes) in hwp_samples() {
        let doc = crate::read(&bytes).unwrap();
        let out = crate::write(&doc);
        let a = cfb::read(&bytes).unwrap();
        let b = cfb::read(&out).unwrap();
        let head = FileHeader::parse(&a.iter().find(|s| s.path == "FileHeader").unwrap().data).unwrap();
        let unpack = |d: &[u8]| if head.compressed() { inflate(d).unwrap() } else { d.to_vec() };
        for s in &a {
            if s.path == "PrvText" {
                continue;
            }
            let t = b.iter().find(|x| x.path == s.path).unwrap_or_else(|| panic!("{name}: {} 없음", s.path));
            if s.path == "DocInfo" || s.path.starts_with("BodyText/") {
                assert!(unpack(&s.data) == unpack(&t.data), "{name}: {} 다름", s.path);
            } else {
                assert!(s.data == t.data, "{name}: {} 다름", s.path);
            }
        }
        assert_eq!(texts(&crate::read(&out).unwrap()), texts(&doc), "{name}");
    }
}

#[test]
fn edited_paragraph_round_trips() {
    use firefly_model::{Editor, Pos, Selection};
    for (name, bytes) in hwp_samples() {
        let doc = crate::read(&bytes).unwrap();
        let mut ed = Editor::new(doc);
        let pi = ed.doc.sections[0].paras.len() - 1;
        let end = ed.doc.sections[0].paras[pi].len();
        ed.set_selection(Selection::caret(Pos::new(0, pi, end)));
        ed.insert_text("Firefly에서 덧붙인 글");
        ed.insert_text("\n");
        ed.insert_text("새 문단 Abc 123\t탭");
        let want = texts(&ed.doc);
        let out = crate::write(&ed.doc);
        let back = crate::read(&out).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(texts(&back), want, "{name}");
        assert_eq!(texts(&crate::read(&crate::write(&back)).unwrap()), want, "{name}");
    }
}

#[test]
fn generated_documents_round_trip() {
    use firefly_model::{Editor, Pos, Selection};
    let mut ed = Editor::new(firefly_model::Document::new());
    ed.set_selection(Selection::caret(Pos::new(0, 0, 0)));
    ed.insert_text("첫 줄\n둘째 문단");
    let out = crate::write(&ed.doc);
    let back = crate::read(&out).unwrap();
    assert_eq!(texts(&back), texts(&ed.doc));
    assert_eq!(back.sections[0].page, ed.doc.sections[0].page);
    assert_eq!(back.char_shapes[0], ed.doc.char_shapes[0]);
    assert_eq!(back.para_shapes[0], ed.doc.para_shapes[0]);

    let dir = samples();
    for name in ["official_plan.hwpx", "report_form.hwpx", "tabs_team.hwpx", "header_form.hwpx", "landscape.hwpx"] {
        let Ok(bytes) = std::fs::read(dir.join(name)) else { continue };
        let doc = firefly_hwpx::read(&bytes).unwrap();
        let out = crate::write(&doc);
        let back = crate::read(&out).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(texts(&back), texts(&doc), "{name}");
        for (a, b) in back.sections.iter().zip(&doc.sections) {
            assert_eq!(a.page, b.page, "{name}");
        }
        assert_eq!(back.para_shapes, doc.para_shapes, "{name}");
        assert_eq!(back.char_shapes, doc.char_shapes, "{name}");
        assert_eq!(back.border_fills, doc.border_fills, "{name}");
    }
}

fn body_tables(doc: &firefly_model::Document) -> Vec<(firefly_model::Pos, firefly_model::Table)> {
    let mut out = Vec::new();
    for (si, s) in doc.sections.iter().enumerate() {
        for (pi, p) in s.paras.iter().enumerate() {
            for (off, o) in p.objects_with_offsets() {
                if let Some(t) = &o.table {
                    out.push((firefly_model::Pos::new(si, pi, off), (**t).clone()));
                }
            }
        }
    }
    out
}

fn first_table_cell_props(doc: &firefly_model::Document) -> Vec<(u16, u16, u32)> {
    let o = doc.sections.iter().flat_map(|s| &s.paras).flat_map(|p| p.objects()).find(|o| o.table.is_some()).unwrap();
    let tr = o.raw.downcast_ref::<crate::HwpRaw>().and_then(|x| x.table.as_ref()).unwrap();
    tr.table.cells.iter().zip(&tr.cells).map(|(c, l)| (c.row, c.col, u32::from_le_bytes(l.0[4..8].try_into().unwrap()))).collect()
}

fn story_text(doc: &firefly_model::Document, id: firefly_model::StoryId) -> String {
    doc.story(id).paras.iter().map(|p| p.text()).collect::<Vec<_>>().join("\n")
}

#[test]
fn table_structure_change_and_new_table_round_trip() {
    use firefly_model::{Editor, Object, Pos, Selection};
    use std::sync::Arc;
    let Some(bytes) = sample("bio_form.hwp") else { return };
    let doc = crate::read(&bytes).unwrap();
    let mut ed = Editor::new(doc);
    let (at, t) = body_tables(&ed.doc).remove(0);
    let before: Vec<String> = t.cells.iter().map(|c| story_text(&ed.doc, c.story)).collect();
    let t2 = t.insert_row(1, 0, || ed.new_story(Vec::new()));
    let obj = ed.para_at(at).object_at(at.offset).unwrap().with_table(t2);
    ed.replace_object(at, Arc::new(obj));
    let first = body_tables(&ed.doc)[0].1.cells[0].story;
    let end = ed.para_at(Pos::in_story(first, 0, 0)).len();
    ed.set_selection(Selection::caret(Pos::in_story(first, 0, end)));
    ed.insert_text("(Firefly)");
    let pi = ed.doc.sections[0].paras.len() - 1;
    let end = ed.doc.sections[0].paras[pi].len();
    ed.set_selection(Selection::caret(Pos::new(0, pi, end)));
    let bf = ed.doc.intern_border_fill(firefly_model::BorderFill::grid());
    let nt = firefly_model::Table::new(2, 3, 30000, bf, || ed.new_story(Vec::new()));
    let cell0 = nt.cells[0].story;
    ed.insert_block_object(Arc::new(Object::new_table(nt)));
    ed.set_selection(Selection::caret(Pos::in_story(cell0, 0, 0)));
    ed.insert_text("새 칸");

    let out = crate::write(&ed.doc);
    let back = crate::read(&out).unwrap();
    assert_eq!(texts(&back), texts(&ed.doc));
    let tables = body_tables(&back);
    assert_eq!(tables.len(), 2);
    let (_, ob) = &tables[0];
    assert_eq!((ob.rows, ob.cols), (t.rows + 1, t.cols));
    assert_eq!(story_text(&back, ob.cells[0].story), format!("{}(Firefly)", before[0]));
    let rest: Vec<String> = ob.cells.iter().filter(|c| c.row != 1).skip(1).map(|c| story_text(&back, c.story)).collect();
    assert_eq!(rest, before[1..]);
    let orig = first_table_cell_props(&crate::read(&bytes).unwrap());
    assert!(orig.iter().any(|c| c.2 & !0x60 != 0), "견본 표에 모르는 비트가 있어야 시험이 뜻이 있다: {orig:x?}");
    let kept: Vec<(u16, u16, u32)> = first_table_cell_props(&back)
        .into_iter()
        .filter(|c| c.0 != 1)
        .map(|(r, c, p)| (if r > 1 { r - 1 } else { r }, c, p))
        .collect();
    assert_eq!(kept, orig);
    let (_, nb) = &tables[1];
    assert_eq!((nb.rows, nb.cols), (2, 3));
    assert_eq!(story_text(&back, nb.cells[0].story), "새 칸");
    assert!(back.border_fill(nb.cells[0].border_fill).unwrap().top.shape.is_some());
    let mut want = body_tables(&ed.doc)[1].1.clone();
    for (a, b) in want.cells.iter_mut().zip(&nb.cells) {
        a.story = b.story;
    }
    assert_eq!(nb, &want);
}

#[test]
fn header_cells_are_written_with_bit18_and_read_back() {
    use firefly_model::{Editor, Object, Pos, Selection};
    use std::sync::Arc;
    let mut ed = Editor::new(firefly_model::Document::new());
    ed.set_selection(Selection::caret(Pos::new(0, 0, 0)));
    ed.insert_text("제목 칸 시험");
    let bf = ed.doc.intern_border_fill(firefly_model::BorderFill::grid());
    let mut t = firefly_model::Table::new(3, 2, 30000, bf, || ed.new_story(Vec::new()));
    for c in t.cells.iter_mut().filter(|c| c.row == 0) {
        c.header = true;
    }
    t.repeat_header = true;
    ed.insert_block_object(Arc::new(Object::new_table(t)));
    let back = crate::read(&crate::write(&ed.doc)).unwrap();
    let (_, bt) = body_tables(&back).remove(0);
    assert!(bt.repeat_header);
    let heads: Vec<(u16, bool)> = bt.cells.iter().map(|c| (c.row, c.header)).collect();
    assert!(heads.iter().all(|&(r, h)| h == (r == 0)), "{heads:?}");
    for (r, _, props) in first_table_cell_props(&back) {
        assert_eq!(props & 1 << 18 != 0, r == 0, "줄 {r} 속성 {props:#x}");
    }
}

fn all_pictures(doc: &firefly_model::Document) -> Vec<firefly_model::Picture> {
    let mut out = Vec::new();
    for p in doc.sections.iter().flat_map(|s| &s.paras).chain(doc.stories.iter().flat_map(|s| &s.paras)) {
        out.extend(p.objects().iter().filter_map(|o| o.picture.as_deref().cloned()));
    }
    out
}

#[test]
fn picture_resize_and_new_picture_round_trip() {
    use firefly_model::{Editor, Object, Pos, Selection, StoryId};
    use std::sync::Arc;
    let Some(bytes) = sample("stats_report.hwp") else { return };
    let doc = crate::read(&bytes).unwrap();
    let mut ed = Editor::new(doc);
    let (at, pic) = {
        let mut found = None;
        'outer: for (k, st) in ed.doc.stories.iter().enumerate() {
            for (pi, p) in st.paras.iter().enumerate() {
                for (off, o) in p.objects_with_offsets() {
                    if let Some(pic) = &o.picture {
                        found = Some((Pos::in_story(StoryId(k as u32), pi, off), (**pic).clone()));
                        break 'outer;
                    }
                }
            }
        }
        found.expect("그림")
    };
    let mut small = pic.clone();
    small.width /= 2;
    small.height /= 2;
    let obj = ed.para_at(at).object_at(at.offset).unwrap().with_picture(small.clone());
    ed.replace_object(at, Arc::new(obj));
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    png.extend_from_slice(&[0, 0, 0, 40, 0, 0, 0, 20, 8, 2, 0, 0, 0, 0, 0, 0, 0]);
    let bin = ed.doc.add_bin(Arc::from(png.as_slice()), "png", "image/png");
    let mut newpic = firefly_model::Picture::new(bin, 3000, 1500, (3000, 1500));
    newpic.crop_by([300.0, 100.0, 600.0, 0.0]);
    ed.set_selection(Selection::caret(Pos::new(0, 0, 0)));
    ed.insert_object(Arc::new(Object::new_picture(newpic.clone())));

    let out = crate::write(&ed.doc);
    let back = crate::read(&out).unwrap();
    assert_eq!(texts(&back), texts(&ed.doc));
    let pics = all_pictures(&back);
    let resized = pics.iter().find(|p| p.width == small.width && p.height == small.height).expect("줄인 그림");
    assert_eq!(back.bin(&resized.bin).unwrap().data, ed.doc.bin(&pic.bin).unwrap().data);
    let added = pics.iter().find(|p| p.width == newpic.width && p.height == newpic.height).expect("새 그림");
    assert_eq!(&*back.bin(&added.bin).unwrap().data, png.as_slice());
    assert_eq!(added.dim, newpic.dim);
    assert_eq!(added.clip, newpic.clip);
    assert_eq!(added.place, newpic.place);
    let again = crate::read(&crate::write(&back)).unwrap();
    assert_eq!(again.bin_data.len(), back.bin_data.len());
}

fn all_drawings(doc: &firefly_model::Document) -> Vec<(firefly_model::Pos, firefly_model::Drawing)> {
    use firefly_model::{Pos, StoryId};
    let mut out = Vec::new();
    for (si, s) in doc.sections.iter().enumerate() {
        for (pi, p) in s.paras.iter().enumerate() {
            for (off, o) in p.objects_with_offsets() {
                if let Some(d) = &o.drawing {
                    out.push((Pos::new(si, pi, off), (**d).clone()));
                }
            }
        }
    }
    for (k, st) in doc.stories.iter().enumerate() {
        for (pi, p) in st.paras.iter().enumerate() {
            for (off, o) in p.objects_with_offsets() {
                if let Some(d) = &o.drawing {
                    out.push((Pos::in_story(StoryId(k as u32), pi, off), (**d).clone()));
                }
            }
        }
    }
    out
}

fn drawing_sig(doc: &firefly_model::Document, d: &firefly_model::Drawing, _solid: bool) -> String {
    use firefly_model::Geom;
    let r = |v: (f32, f32)| (v.0.round() as i32, v.1.round() as i32);
    let shadow = d.shadow.map(|s| (s.color, s.dx.round() as i32, s.dy.round() as i32));
    let mut s = format!("{:?} {}x{} {:?} z{} {shadow:?} |", d.place, d.width, d.height, d.out_margin, d.place.z_order);
    for sh in &d.shapes {
        let g = match &sh.geom {
            Geom::Rect { pts, round } => format!("rect{round}{:?}", pts.map(r)),
            Geom::Polygon(p) => format!("poly{:?}", p.iter().map(|&v| r(v)).collect::<Vec<_>>()),
            Geom::Line(p) => format!("line{:?}", p.iter().map(|&v| r(v)).collect::<Vec<_>>()),
            Geom::Curve { pts, curved } => format!("curve{:?}{curved:?}", pts.iter().map(|&v| r(v)).collect::<Vec<_>>()),
            Geom::Ellipse { center, ax1, ax2 } => format!("ell{:?}{:?}{:?}", r(*center), r(*ax1), r(*ax2)),
            Geom::Arc { center, ax1, ax2, close } => format!("arc{close}{:?}{:?}{:?}", r(*center), r(*ax1), r(*ax2)),
        };
        let fill = &sh.fill;
        let stroke = sh.stroke.map(|st| (st.color, st.width.round() as i32, st.shape, st.head, st.tail));
        let text = sh.text.map(|t| (story_text(doc, t.story), t.margin, t.valign));
        s.push_str(&format!(" {g} {fill:?} {stroke:?} {text:?};"));
    }
    s
}

fn drawing_sigs(doc: &firefly_model::Document, solid: bool) -> Vec<String> {
    all_drawings(doc).iter().map(|(_, d)| drawing_sig(doc, d, solid)).collect()
}

fn shape_probe_doc() -> firefly_model::Editor {
    use firefly_model::{
        Arrow, ArrowKind, Color, Drawing, Editor, Fill, Geom, LineShape, Object, Paragraph, Pos, RelTo, Selection, Shape, ShapeKind,
        Stroke,
    };
    use std::sync::Arc;
    let mut ed = Editor::new(firefly_model::Document::new());
    ed.set_selection(Selection::caret(Pos::new(0, 0, 0)));
    let kinds = [ShapeKind::Rect, ShapeKind::RoundRect, ShapeKind::Ellipse, ShapeKind::Line, ShapeKind::Arrow, ShapeKind::TextBox];
    for (k, kind) in kinds.into_iter().enumerate() {
        ed.insert_text(&format!("{k}: {kind:?} "));
        let story = (kind == ShapeKind::TextBox).then(|| ed.new_story(vec![Paragraph::from_text("글상자 안 글", 0, 0, 0)]));
        let mut d = Drawing::new_shape(kind, 6000, 3000, false, story);
        (d.place.vert_rel, d.place.horz_rel) = (RelTo::Para, RelTo::Column);
        d.place.horz_offset = 20000;
        if kind == ShapeKind::Rect {
            d.shadow = Some(firefly_model::DrawShadow { color: Color(0x808080), dx: 283.0, dy: 283.0 });
        }
        ed.insert_object(Arc::new(Object::new_drawing(d)));
        ed.split_paragraph();
        ed.insert_text("\n\n\n\n");
        ed.split_paragraph();
    }
    let stroke = Stroke::plain(Color(0x1C7FBF), 60.0, LineShape::Dash);
    let shapes = vec![
        Shape {
            geom: Geom::Polygon(vec![(0.0, 3000.0), (2000.0, 0.0), (4000.0, 3000.0)]),
            fill: Fill::Solid(Color(0xF2C200)),
            stroke: Some(stroke),
            text: None,
        },
        Shape {
            geom: Geom::Line(vec![(4500.0, 2800.0), (5500.0, 200.0), (6500.0, 2800.0)]),
            fill: Fill::None,
            stroke: Some(Stroke {
                head: Arrow { kind: ArrowKind::Diamond, size: 2, fill: false },
                tail: Arrow::ARROW,
                ..Stroke::plain(Color::BLACK, 40.0, LineShape::Solid)
            }),
            text: None,
        },
        Shape {
            geom: Geom::Arc { center: (7000.0, 3000.0), ax1: (2000.0, 0.0), ax2: (0.0, -2500.0), close: 1 },
            fill: Fill::Solid(Color(0xE03C31)),
            stroke: None,
            text: None,
        },
        Shape {
            geom: Geom::rect(9500.0, 500.0, 2500.0, 2000.0, 10),
            fill: Fill::Gradient { from: Color::WHITE, to: Color(0x2E9E4F), angle: 90.0 },
            stroke: Some(Stroke::plain(Color::BLACK, 33.0, LineShape::Solid)),
            text: None,
        },
    ];
    let mut group = Drawing::new_shape(ShapeKind::Rect, 12000, 3000, false, None);
    group.shapes = shapes;
    group.place.inline = true;
    ed.insert_text("묶음: ");
    ed.insert_object(Arc::new(Object::new_drawing(group)));
    ed
}

#[test]
fn new_drawings_round_trip_in_both_formats() {
    let ed = shape_probe_doc();
    let want = drawing_sigs(&ed.doc, false);
    assert_eq!(want.len(), 7);
    let hwpx = firefly_hwpx::read(&firefly_hwpx::write(&ed.doc).unwrap()).unwrap();
    assert_eq!(drawing_sigs(&hwpx, false), want, "HWPX");
    let hwp = crate::read(&crate::write(&ed.doc)).unwrap();
    assert_eq!(drawing_sigs(&hwp, true), drawing_sigs(&ed.doc, true), "HWP");
    assert_eq!(texts(&hwp), texts(&ed.doc));
    let again = firefly_hwpx::read(&firefly_hwpx::write(&hwp).unwrap()).unwrap();
    assert_eq!(drawing_sigs(&again, true), drawing_sigs(&ed.doc, true), "HWP → HWPX");
}

#[test]
fn tab_definitions_survive_conversion() {
    use firefly_model::{LineShape, TabDef, TabKind, TabStop};
    let mut doc = firefly_model::Document::new();
    let def = TabDef {
        auto_right: true,
        stops: vec![
            TabStop { pos: 4000, kind: TabKind::Center, leader: None },
            TabStop { pos: 30000, kind: TabKind::Right, leader: Some(LineShape::Dot) },
        ],
    };
    while doc.tab_defs.len() < 2 {
        doc.tab_defs.push(TabDef::default());
    }
    doc.tab_defs.push(def.clone());
    doc.para_shapes[0].tab_def = 2;
    let hwp = crate::read(&crate::write(&doc)).unwrap();
    assert_eq!(hwp.tab_defs.get(2), Some(&def), "HWP");
    let hwpx = firefly_hwpx::read(&firefly_hwpx::write(&hwp).unwrap()).unwrap();
    assert_eq!(hwpx.tab_defs.get(2), Some(&def), "HWP → HWPX");
    let back = crate::read(&crate::write(&hwpx)).unwrap();
    assert_eq!(back.tab_defs.get(2), Some(&def), "HWPX → HWP");
    assert_eq!(back.para_shapes[0].tab_def, 2);
}

#[test]
#[ignore]
fn make_shape_probe() {
    let dir = std::env::var("FIREFLY_DUMP").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
    let ed = shape_probe_doc();
    std::fs::write(dir.join("shape_probe.hwp"), crate::write(&ed.doc)).unwrap();
    std::fs::write(dir.join("shape_probe.hwpx"), firefly_hwpx::write(&ed.doc).unwrap()).unwrap();
    println!("{}", dir.display());
}

fn rewrite_section(bytes: &[u8], f: &dyn Fn(&record::Rec, &[u8]) -> Option<Vec<(u16, u16, Vec<u8>)>>) -> Vec<u8> {
    let mut streams = cfb::read(bytes).unwrap();
    let sec = streams.iter_mut().find(|s| s.path == "BodyText/Section0").unwrap();
    let d = inflate(&sec.data).unwrap();
    let recs = record::parse(&d).unwrap();
    let mut out = Vec::new();
    for r in &recs {
        match f(r, &d[r.body.clone()]) {
            Some(list) => {
                for (t, l, b) in list {
                    record::push(&mut out, t, l, &b);
                }
            }
            None => out.extend_from_slice(&d[r.all.clone()]),
        }
    }
    sec.data = crate::deflate(&out);
    cfb::write(&streams)
}

#[test]
#[ignore]
fn make_shape_bisect() {
    use firefly_model::{Color, Drawing, Editor, Fill, Geom, LineShape, Object, Paragraph, Pos, RelTo, Selection, Shape, ShapeKind, Stroke};
    use std::sync::Arc;
    let dir = std::env::var("FIREFLY_DUMP").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir()).join("shape_bisect");
    std::fs::create_dir_all(&dir).unwrap();
    let make = |label: &str, build: &dyn Fn(&mut Editor) -> Drawing| -> Vec<u8> {
        let mut ed = Editor::new(firefly_model::Document::new());
        ed.set_selection(Selection::caret(Pos::new(0, 0, 0)));
        ed.insert_text(&format!("{label} "));
        let d = build(&mut ed);
        ed.insert_object(Arc::new(Object::new_drawing(d)));
        crate::write(&ed.doc)
    };
    let float = |mut d: Drawing| {
        (d.place.vert_rel, d.place.horz_rel) = (RelTo::Para, RelTo::Column);
        d.place.horz_offset = 20000;
        d
    };
    let kind = |k: ShapeKind| move |ed: &mut Editor| {
        let story = (k == ShapeKind::TextBox).then(|| ed.new_story(vec![Paragraph::from_text("글상자 안 글", 0, 0, 0)]));
        float(Drawing::new_shape(k, 6000, 3000, false, story))
    };
    let black = Some(Stroke::plain(Color::BLACK, 33.0, LineShape::Solid));
    let custom = |shapes: Vec<Shape>, w: i32, h: i32| {
        let mut d = Drawing::new_shape(ShapeKind::Rect, w, h, false, None);
        d.shapes = shapes;
        float(d)
    };
    let poly = Shape {
        geom: Geom::Polygon(vec![(0.0, 3000.0), (2000.0, 0.0), (4000.0, 3000.0)]),
        fill: Fill::Solid(Color(0xF2C200)),
        stroke: black,
        text: None,
    };
    let curve = Shape { geom: Geom::Line(vec![(0.0, 2800.0), (1000.0, 200.0), (2000.0, 2800.0)]), fill: Fill::None, stroke: black, text: None };
    let arc = Shape {
        geom: Geom::Arc { center: (0.0, 3000.0), ax1: (2000.0, 0.0), ax2: (0.0, -2500.0), close: 1 },
        fill: Fill::Solid(Color(0xE03C31)),
        stroke: black,
        text: None,
    };
    let rect = |x: f32, col: u32| Shape { geom: Geom::rect(x, 0.0, 2000.0, 1500.0, 0), fill: Fill::Solid(Color(col)), stroke: black, text: None };

    let mut files: Vec<(&str, Vec<u8>)> = vec![
        ("b01_rect", make("b01 사각형(떠 있음)", &kind(ShapeKind::Rect))),
        ("b02_roundrect", make("b02 둥근 사각형", &kind(ShapeKind::RoundRect))),
        ("b03_ellipse", make("b03 타원", &kind(ShapeKind::Ellipse))),
        ("b04_textbox", make("b04 글상자", &kind(ShapeKind::TextBox))),
        ("b05_line", make("b05 선 18바이트", &kind(ShapeKind::Line))),
        ("b06_arrow", make("b06 화살표", &kind(ShapeKind::Arrow))),
        ("b07_arc", make("b07 부채꼴 28바이트", &|_: &mut Editor| custom(vec![arc.clone()], 2000, 3000))),
        ("b08a_poly", make("b08a 다각형 i32 쌍", &|_: &mut Editor| custom(vec![poly.clone()], 4000, 3000))),
        ("b09a_curve", make("b09a 곡선 i32 쌍 꼬리", &|_: &mut Editor| custom(vec![curve.clone()], 2000, 3000))),
        ("b10a_group", make("b10a 묶음 사각형 둘", &|_: &mut Editor| custom(vec![rect(0.0, 0x9AD7), rect(2500.0, 0x2E9E4F)], 4500, 1500))),
        ("b11_rect_inline", make("b11 사각형(글자처럼)", &|_: &mut Editor| {
            let mut d = Drawing::new_shape(ShapeKind::Rect, 6000, 3000, false, None);
            d.place.inline = true;
            d
        })),
    ];
    let by_name = |files: &[(&str, Vec<u8>)], n: &str| files.iter().find(|f| f.0 == n).unwrap().1.clone();
    let i32_at = |b: &[u8], k: usize| i32::from_le_bytes(b[k..k + 4].try_into().unwrap());
    let points_variant = |b: &[u8], wide: bool, split: bool, keep_tail: bool| -> Vec<u8> {
        let n = i32_at(b, 0) as usize;
        let v: Vec<i32> = (0..2 * n).map(|k| i32_at(b, 4 + 4 * k)).collect();
        let rest = &b[4 + 8 * n..];
        let mut o = Vec::new();
        if wide {
            o.extend_from_slice(&(n as i32).to_le_bytes());
        } else {
            o.extend_from_slice(&(n as i16).to_le_bytes());
        }
        let order: Vec<i32> = if split { (0..n).map(|k| v[2 * k]).chain((0..n).map(|k| v[2 * k + 1])).collect() } else { v };
        for x in order {
            o.extend_from_slice(&x.to_le_bytes());
        }
        let seg = rest.len().min(n.saturating_sub(1));
        o.extend_from_slice(if keep_tail { rest } else { &rest[..seg] });
        o
    };
    fn swap<'a>(tag: u16, f: &'a dyn Fn(&[u8]) -> Vec<u8>) -> impl Fn(&record::Rec, &[u8]) -> Option<Vec<(u16, u16, Vec<u8>)>> + 'a {
        move |r, b| (r.tag == tag).then(|| vec![(r.tag, r.level, f(b))])
    }
    let line_doc = |label: &str| make(label, &kind(ShapeKind::Line));
    let arc_doc = |label: &str| make(label, &|_: &mut Editor| custom(vec![arc.clone()], 2000, 3000));
    let poly_doc = |label: &str| make(label, &|_: &mut Editor| custom(vec![poly.clone()], 4000, 3000));
    let curve_doc = |label: &str| make(label, &|_: &mut Editor| custom(vec![curve.clone()], 2000, 3000));
    let group_doc = |label: &str| make(label, &|_: &mut Editor| custom(vec![rect(0.0, 0x9AD7), rect(2500.0, 0x2E9E4F)], 4500, 1500));
    let _ = by_name;
    let variants: Vec<(&str, Vec<u8>)> = vec![
        ("b05b_line20", rewrite_section(&line_doc("b05b 선 20바이트"), &swap(record::SHAPE_LINE, &|b| [b, &[0, 0][..]].concat()))),
        ("b07b_arc_u8", rewrite_section(&arc_doc("b07b 부채꼴 25바이트"), &swap(record::SHAPE_ARC, &|b| [&b[..1], &b[4..]].concat()))),
        (
            "b08b_poly_i16",
            rewrite_section(&poly_doc("b08b 다각형 i16 쌍"), &swap(record::SHAPE_POLYGON, &|b| points_variant(b, false, false, true))),
        ),
        (
            "b08c_poly_i16_split",
            rewrite_section(&poly_doc("b08c 다각형 i16 x·y 배열"), &swap(record::SHAPE_POLYGON, &|b| points_variant(b, false, true, true))),
        ),
        (
            "b08d_poly_i32_split",
            rewrite_section(&poly_doc("b08d 다각형 i32 x·y 배열"), &swap(record::SHAPE_POLYGON, &|b| points_variant(b, true, true, true))),
        ),
        (
            "b09b_curve_notail",
            rewrite_section(&curve_doc("b09b 곡선 i32 쌍"), &swap(record::SHAPE_CURVE, &|b| points_variant(b, true, false, false))),
        ),
        (
            "b09c_curve_i16_split",
            rewrite_section(&curve_doc("b09c 곡선 i16 x·y 배열"), &swap(record::SHAPE_CURVE, &|b| points_variant(b, false, true, false))),
        ),
        (
            "b09d_curve_i16",
            rewrite_section(&curve_doc("b09d 곡선 i16 쌍"), &swap(record::SHAPE_CURVE, &|b| points_variant(b, false, false, false))),
        ),
        ("b10b_group_tag86", rewrite_section(&group_doc("b10b 묶음 86 레코드"), &|r: &record::Rec, b: &[u8]| {
            (r.tag == record::SHAPE_COMPONENT && b.len() > 196 && b[..4] == crate::reader::CON.to_le_bytes())
                .then(|| vec![(r.tag, r.level, b[..196].to_vec()), (record::BEGIN + 70, r.level + 1, b[196..].to_vec())])
        })),
        ("b10c_group_tail", rewrite_section(&group_doc("b10c 묶음 꼬리"), &|r: &record::Rec, b: &[u8]| {
            (r.tag == record::SHAPE_COMPONENT && b.len() > 196 && b[..4] == crate::reader::CON.to_le_bytes())
                .then(|| vec![(r.tag, r.level, [b, &0x3130_0001u32.to_le_bytes()[..], &[0, 0][..]].concat())])
        })),
    ];
    files.extend(variants);
    for (name, bytes) in &files {
        let doc = crate::read(bytes).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(all_drawings(&doc).len(), 1, "{name}");
        std::fs::write(dir.join(format!("{name}.hwp")), bytes).unwrap();
    }
    let ed = shape_probe_doc();
    std::fs::write(dir.join("shape_probe_v2.hwp"), crate::write(&ed.doc)).unwrap();
    println!("{} ({} + 1)", dir.display(), files.len());
}

fn text_box_records(bytes: &[u8]) -> Vec<(bool, Vec<usize>)> {
    let streams = cfb::read(bytes).unwrap();
    let sec = streams.iter().find(|s| s.path == "BodyText/Section0").unwrap();
    let d = inflate(&sec.data).unwrap();
    let recs = record::parse(&d).unwrap();
    let mut out = Vec::new();
    for (i, r) in recs.iter().enumerate() {
        if r.tag != record::SHAPE_COMPONENT {
            continue;
        }
        let end = record::subtree_end(&recs, i);
        let kids = || recs[i + 1..end].iter().filter(|c| c.level == r.level + 1);
        if !kids().any(|c| c.tag == record::LIST_HEADER) {
            continue;
        }
        let b = &d[r.body.clone()];
        let at = if b[4..8] == b[0..4] { 36 } else { 32 };
        let flag = u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) & 1 << 24 != 0;
        let segs = kids()
            .filter(|c| c.tag == record::PARA_HEADER)
            .map(|h| u16::from_le_bytes([d[h.body.start + 16], d[h.body.start + 17]]) as usize)
            .collect();
        out.push((flag, segs));
    }
    out
}

#[test]
fn text_boxes_are_written_like_hangul() {
    use firefly_model::{Drawing, Editor, Object, Paragraph, Pos, Selection, ShapeKind};
    use std::sync::Arc;
    let mut ed = Editor::new(firefly_model::Document::new());
    ed.set_selection(Selection::caret(Pos::new(0, 0, 0)));
    ed.insert_text("상자 ");
    let story = ed.new_story(vec![Paragraph::from_text("첫 줄\n둘째 줄", 0, 0, 0), Paragraph::from_text("둘째 문단", 0, 0, 0)]);
    ed.insert_object(Arc::new(Object::new_drawing(Drawing::new_shape(ShapeKind::TextBox, 8000, 4000, false, Some(story)))));
    let inner = ed.new_story(vec![Paragraph::from_text("묶음 안 글", 0, 0, 0)]);
    let mut group = Drawing::new_shape(ShapeKind::Rect, 9000, 3000, false, None);
    let tb = Drawing::new_shape(ShapeKind::TextBox, 4000, 3000, false, Some(inner)).shapes;
    let mut boxed = tb[0].clone();
    boxed.geom = firefly_model::Geom::rect(5000.0, 0.0, 4000.0, 3000.0, 0);
    group.shapes.push(boxed);
    ed.insert_object(Arc::new(Object::new_drawing(group)));
    let bytes = crate::write(&ed.doc);
    check_paragraph_records("새 글상자", &bytes);
    assert_eq!(text_box_records(&bytes), vec![(true, vec![2, 1]), (true, vec![1])]);
    let back = crate::read(&bytes).unwrap();
    assert_eq!(texts(&back), texts(&ed.doc));
    assert_eq!(drawing_sigs(&back, true), drawing_sigs(&ed.doc, true));

    let Some(bytes) = sample("welcome.hwp") else { return };
    let mut ed = Editor::new(crate::read(&bytes).unwrap());
    let story = all_drawings(&ed.doc).iter().find_map(|(_, d)| d.shapes.iter().find_map(|s| s.text)).unwrap().story;
    ed.set_selection(Selection::caret(Pos::in_story(story, 0, 0)));
    ed.insert_text("(Firefly)");
    let out = crate::write(&ed.doc);
    check_paragraph_records("welcome 글상자 고침", &out);
    let boxes = text_box_records(&out);
    assert!(!boxes.is_empty() && boxes.iter().all(|(flag, segs)| *flag && segs.iter().all(|&n| n >= 1)), "{boxes:?}");
}

#[test]
#[ignore]
fn make_textbox_bisect() {
    use firefly_model::{Color, Drawing, Editor, Fill, Geom, LineShape, Object, Paragraph, Pos, RelTo, Selection, Shape, ShapeKind, Stroke};
    use std::sync::Arc;
    let dir = std::env::var("FIREFLY_DUMP").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir()).join("textbox_bisect");
    std::fs::create_dir_all(&dir).unwrap();
    let float = |mut d: Drawing| {
        (d.place.vert_rel, d.place.horz_rel) = (RelTo::Para, RelTo::Column);
        d.place.horz_offset = 20000;
        d
    };
    let make = |label: &str, build: &dyn Fn(&mut Editor) -> Drawing| -> Vec<u8> {
        let mut ed = Editor::new(firefly_model::Document::new());
        ed.set_selection(Selection::caret(Pos::new(0, 0, 0)));
        ed.insert_text(&format!("{label} "));
        let d = build(&mut ed);
        ed.insert_object(Arc::new(Object::new_drawing(float(d))));
        crate::write(&ed.doc)
    };
    let text_box = |paras: Vec<&'static str>, w: i32, h: i32| {
        move |ed: &mut Editor| {
            let story = ed.new_story(paras.iter().map(|t| Paragraph::from_text(t, 0, 0, 0)).collect());
            Drawing::new_shape(ShapeKind::TextBox, w, h, false, Some(story))
        }
    };
    let no_seg = |r: &record::Rec, b: &[u8]| -> Option<Vec<(u16, u16, Vec<u8>)>> {
        match r.tag {
            record::PARA_LINE_SEG => Some(Vec::new()),
            record::PARA_HEADER => {
                let mut b = b.to_vec();
                b[16..18].copy_from_slice(&[0, 0]);
                Some(vec![(r.tag, r.level, b)])
            }
            _ => None,
        }
    };
    let no_flag = |r: &record::Rec, b: &[u8]| -> Option<Vec<(u16, u16, Vec<u8>)>> {
        (r.tag == record::SHAPE_COMPONENT && b.len() > 40).then(|| {
            let mut b = b.to_vec();
            let at = if b[4..8] == b[0..4] { 36 } else { 32 };
            b[at + 3] &= !1;
            vec![(r.tag, r.level, b)]
        })
    };
    let black = Some(Stroke::plain(Color::BLACK, 33.0, LineShape::Solid));
    let files: Vec<(&str, Vec<u8>)> = vec![
        ("c01_textbox", make("c01 글상자(비트+줄 정보)", &text_box(vec!["글상자 안 글"], 6000, 3000))),
        ("c02_textbox_flag", rewrite_section(&make("c02 글상자(비트만)", &text_box(vec!["글상자 안 글"], 6000, 3000)), &no_seg)),
        ("c03_textbox_seg", rewrite_section(&make("c03 글상자(줄 정보만)", &text_box(vec!["글상자 안 글"], 6000, 3000)), &no_flag)),
        ("c04_textbox_lines", make("c04 글상자 여러 줄", &text_box(vec!["첫 문단 첫 줄\n첫 문단 둘째 줄", "둘째 문단"], 9000, 4500))),
        ("c05_group_textbox", make("c05 묶음 안 글상자", &|ed: &mut Editor| {
            let story = ed.new_story(vec![Paragraph::from_text("묶음 안 글", 0, 0, 0)]);
            let mut d = Drawing::new_shape(ShapeKind::Rect, 9000, 3000, false, None);
            let mut tb = Drawing::new_shape(ShapeKind::TextBox, 5000, 3000, false, Some(story)).shapes.remove(0);
            tb.geom = Geom::rect(4000.0, 0.0, 5000.0, 3000.0, 0);
            d.shapes = vec![
                Shape { geom: Geom::rect(0.0, 0.0, 3000.0, 3000.0, 0), fill: Fill::Solid(Color(0x9AD7)), stroke: black, text: None },
                tb,
            ];
            d
        })),
        ("c06_arc", make("c06 부채꼴 25바이트", &|_: &mut Editor| {
            let mut d = Drawing::new_shape(ShapeKind::Rect, 2000, 3000, false, None);
            d.shapes = vec![Shape {
                geom: Geom::Arc { center: (0.0, 3000.0), ax1: (2000.0, 0.0), ax2: (0.0, -2500.0), close: 1 },
                fill: Fill::Solid(Color(0xE03C31)),
                stroke: black,
                text: None,
            }];
            d
        })),
    ];
    let mut files = files;
    if let Some(bytes) = sample("welcome.hwp") {
        let mut ed = Editor::new(crate::read(&bytes).unwrap());
        let story = all_drawings(&ed.doc).iter().find_map(|(_, d)| d.shapes.iter().find_map(|s| s.text)).unwrap().story;
        ed.set_selection(Selection::caret(Pos::in_story(story, 0, 0)));
        ed.insert_text("(Firefly)");
        files.push(("c07_welcome_box_edit", crate::write(&ed.doc)));
    }
    for (name, bytes) in &files {
        let doc = crate::read(bytes).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert!(!all_drawings(&doc).is_empty(), "{name}");
        std::fs::write(dir.join(format!("{name}.hwp")), bytes).unwrap();
    }
    std::fs::write(dir.join("shape_probe_v3.hwp"), crate::write(&shape_probe_doc().doc)).unwrap();
    println!("{} ({} + 1)", dir.display(), files.len());
}

#[test]
fn sample_drawings_survive_conversion() {
    let dir = samples();
    let mut checked = 0;
    for name in ["welcome.hwp", "official_plan.hwpx", "tabs_team.hwpx"] {
        let Ok(bytes) = std::fs::read(dir.join(name)) else { continue };
        let doc = if name.ends_with(".hwp") { crate::read(&bytes).unwrap() } else { firefly_hwpx::read(&bytes).unwrap() };
        let want = drawing_sigs(&doc, true);
        assert!(!want.is_empty(), "{name}: 도형이 있어야 시험이 뜻이 있다");
        let to_hwp = crate::read(&crate::write(&doc)).unwrap();
        assert_eq!(drawing_sigs(&to_hwp, true), want, "{name} → HWP");
        let to_hwpx = firefly_hwpx::read(&firefly_hwpx::write(&doc).unwrap()).unwrap();
        assert_eq!(drawing_sigs(&to_hwpx, true), want, "{name} → HWPX");
        assert_eq!(texts(&to_hwp), texts(&doc), "{name}");
        let dir = std::env::temp_dir().join(format!("firefly-conv-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        firefly_hwpx::write_file(&dir.join("a.hwpx"), &doc).unwrap_or_else(|e| panic!("{name} → HWPX 저장: {e}"));
        crate::write_file(&dir.join("a.hwp"), &doc).unwrap_or_else(|e| panic!("{name} → HWP 저장: {e}"));
        let _ = std::fs::remove_dir_all(&dir);
        checked += 1;
    }
    let _ = checked;
}

#[test]
#[ignore]
fn hwp_to_hwpx_object_loss() {
    for (name, bytes) in hwp_samples() {
        let doc = crate::read(&bytes).unwrap();
        let back = firefly_hwpx::read(&firefly_hwpx::write(&doc).unwrap()).unwrap();
        for (si, (a, b)) in doc.sections.iter().zip(&back.sections).enumerate() {
            for (pi, (p, q)) in a.paras.iter().zip(&b.paras).enumerate() {
                if p.objects().len() != q.objects().len() {
                    let ka: Vec<_> = p.objects().iter().map(|o| o.kind).collect();
                    let kb: Vec<_> = q.objects().iter().map(|o| o.kind).collect();
                    println!("{name} 구역 {si} 문단 {pi}: {ka:?} → {kb:?}");
                }
            }
        }
    }
}

#[test]
fn drawing_edits_round_trip_in_the_same_format() {
    use firefly_model::{Editor, Pos, Selection};
    use std::sync::Arc;
    type Rw = (fn(&[u8]) -> firefly_model::Document, fn(&firefly_model::Document) -> Vec<u8>);
    let hwp: Rw = (|b| crate::read(b).unwrap(), crate::write);
    let hwpx: Rw = (|b| firefly_hwpx::read(b).unwrap(), |d| firefly_hwpx::write(d).unwrap());
    for (name, (read, write)) in [("welcome.hwp", hwp), ("official_plan.hwpx", hwpx)] {
        let Some(bytes) = sample(name) else { continue };
        let mut ed = Editor::new(read(&bytes));
        let all = all_drawings(&ed.doc);
        let (at, d) = all.iter().find(|(_, d)| d.shapes.iter().any(|s| s.text.is_some())).cloned().expect("글상자");
        let story = d.shapes.iter().find_map(|s| s.text).unwrap().story;
        let mut moved = d.clone();
        moved.place.vert_offset += 500;
        moved.place.horz_offset += 700;
        moved.place.z_order += 3;
        let obj = ed.para_at(at).object_at(at.offset).unwrap().with_drawing(moved.clone());
        ed.replace_object(at, Arc::new(obj));
        ed.set_selection(Selection::caret(Pos::in_story(story, 0, 0)));
        ed.insert_text("(Firefly)");
        let (at2, d2) = all.iter().find(|(p, _)| *p != at).cloned().expect("둘째 도형");
        let big = d2.resized(d2.width * 3 / 2, d2.height / 2);
        let obj = ed.para_at(at2).object_at(at2.offset).unwrap().with_drawing(big.clone());
        ed.replace_object(at2, Arc::new(obj));

        let back = read(&write(&ed.doc));
        assert_eq!(texts(&back), texts(&ed.doc), "{name}");
        assert_eq!(drawing_sigs(&back, false), drawing_sigs(&ed.doc, false), "{name}");
        let (bat, bd) = all_drawings(&back).into_iter().find(|(_, x)| x.place == moved.place).expect("옮긴 도형");
        let t = bd.shapes.iter().find_map(|s| s.text).unwrap();
        assert!(story_text(&back, t.story).starts_with("(Firefly)"), "{name}");
        if name.ends_with(".hwp") {
            let comps = |doc: &firefly_model::Document, at: Pos| -> Vec<Vec<u8>> {
                let x = Editor::new(doc.clone()).para_at(at).object_at(at.offset).unwrap().raw.clone();
                let x = x.downcast_ref::<crate::HwpRaw>().unwrap();
                let rs = record::parse(&x.recs).unwrap();
                rs.iter().filter(|r| r.tag == record::SHAPE_COMPONENT).map(|r| x.recs[r.body.clone()].to_vec()).collect()
            };
            let orig = read(&bytes);
            assert_eq!(comps(&back, bat), comps(&orig, at), "{name}");
        }
    }
}

#[test]
fn sample_streams_read() {
    let Some(bytes) = sample("template_report.hwp") else { return };
    let streams = cfb::read(&bytes).unwrap();
    let names: Vec<&str> = streams.iter().map(|s| s.path.as_str()).collect();
    assert!(names.contains(&"FileHeader"), "{names:?}");
    assert!(names.contains(&"DocInfo"));
    assert!(names.contains(&"BodyText/Section0"));
    let back = cfb::read(&cfb::write(&streams)).unwrap();
    assert_eq!(back.len(), streams.len());
    for s in &streams {
        assert_eq!(back.iter().find(|b| b.path == s.path).map(|b| &b.data), Some(&s.data), "{}", s.path);
    }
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
fn mutated_hwp_never_panics() {
    use firefly_layout::{FontSystem, LayoutEngine};
    let rounds: usize = std::env::var("FIREFLY_FUZZ").ok().and_then(|v| v.parse().ok()).unwrap_or(40);
    let mut seed = 0xD1B5_4A32_D192_ED03u64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut engine = LayoutEngine::new(FontSystem::new());
    let mut failures = Vec::new();
    for (name, bytes) in hwp_samples() {
        let streams = cfb::read(&bytes).unwrap();
        let head = FileHeader::parse(&streams.iter().find(|s| s.path == "FileHeader").unwrap().data).unwrap();
        let victims: Vec<usize> = (0..streams.len())
            .filter(|&i| streams[i].path == "DocInfo" || streams[i].path.starts_with("BodyText/"))
            .collect();
        if victims.is_empty() {
            continue;
        }
        for round in 0..rounds {
            let mut copy = streams.clone();
            let v = victims[(rnd() as usize) % victims.len()];
            let mut data = if head.compressed() { inflate(&copy[v].data).unwrap() } else { copy[v].data.clone() };
            for _ in 0..=(rnd() % 3) {
                mutate(&mut data, &mut rnd);
            }
            copy[v].data = if head.compressed() { crate::deflate(&data) } else { data };
            let file = cfb::write(&copy);
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if let Ok(doc) = crate::read(&file) {
                    let _ = engine.layout(&doc, None);
                    let _ = crate::write(&doc);
                }
            }));
            if result.is_err() {
                failures.push(format!("{name} 변형 {round} ({})", streams[v].path));
            }
        }
    }
    assert!(failures.is_empty(), "패닉이 난 변형: {failures:?}");
}

fn fixture(name: &str) -> Option<Vec<u8>> {
    std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/hangul").join(name)).ok()
}

fn link_list(doc: &firefly_model::Document) -> Vec<(u32, String, String)> {
    use firefly_model::ObjectKind;
    let mut out = Vec::new();
    for p in doc.sections.iter().flat_map(|s| &s.paras) {
        let objs: Vec<_> = p.objects_with_offsets().collect();
        for (k, &(at, o)) in objs.iter().enumerate() {
            let ObjectKind::Field { end: false, id } = o.kind else { continue };
            let end = objs[k + 1..].iter().find(|(_, e)| e.kind == ObjectKind::Field { end: true, id }).map(|(i, _)| *i);
            let text = end.map_or("?".to_string(), |e| p.text()[at..e].replace(firefly_model::OBJECT_CHAR, ""));
            out.push((id, o.field.as_ref().map_or(String::new(), |l| l.command.clone()), text));
        }
    }
    out
}

#[test]
fn hangul_shapes_read_alike_and_keep_curve_segments() {
    use firefly_model::Geom;
    let (Some(hwp), Some(hwpx)) = (fixture("shapes.hwp"), fixture("shapes.hwpx")) else { return };
    let a = crate::read(&hwp).unwrap();
    let b = firefly_hwpx::read(&hwpx).unwrap();
    let sigs = drawing_sigs(&a, false);
    assert_eq!(sigs, drawing_sigs(&b, false), "두 형식의 도형이 같아야 한다");
    let geoms: Vec<Geom> = all_drawings(&a).into_iter().flat_map(|(_, d)| d.shapes.into_iter().map(|s| s.geom)).collect();
    let kinds: Vec<&str> = geoms
        .iter()
        .map(|g| match g {
            Geom::Line(p) if p.len() == 2 => "line",
            Geom::Line(_) => "polyline",
            Geom::Curve { .. } => "curve",
            Geom::Polygon(_) => "polygon",
            Geom::Arc { .. } => "arc",
            Geom::Rect { .. } => "rect",
            Geom::Ellipse { .. } => "ellipse",
        })
        .collect();
    assert_eq!(kinds, ["rect", "ellipse", "line", "line", "polygon", "curve", "arc"], "{kinds:?}");
    let Some(Geom::Curve { pts, curved }) = geoms.iter().find(|g| matches!(g, Geom::Curve { .. })) else { unreachable!() };
    assert_eq!((pts.len(), curved.as_slice()), (5, &[true; 4][..]));
    let Some(Geom::Polygon(poly)) = geoms.iter().find(|g| matches!(g, Geom::Polygon(_))) else { unreachable!() };
    assert_eq!(poly.len(), 5, "다각형은 닫는 점 없이 다섯 점");
    assert_eq!(drawing_sigs(&crate::read(&crate::write(&b)).unwrap(), false), sigs, "HWPX → HWP");
    assert_eq!(drawing_sigs(&firefly_hwpx::read(&firefly_hwpx::write(&a).unwrap()).unwrap(), false), sigs, "HWP → HWPX");
}

#[test]
fn columns_from_hangul_survive_conversion() {
    use firefly_model::Document;
    let want = [15291u16, 873, 7864, 873, 7867];
    let cols = |d: &Document| d.sections[0].page.columns;
    for name in ["cols2", "cols3"] {
        let (Some(hwp), Some(hwpx)) = (fixture(&format!("{name}.hwp")), fixture(&format!("{name}.hwpx"))) else { return };
        let a = crate::read(&hwp).unwrap();
        let b = firefly_hwpx::read(&hwpx).unwrap();
        assert_eq!(cols(&a), cols(&b), "{name}: 두 형식의 단 설정이 같아야 한다");
        let c = cols(&a);
        let body_w = a.sections[0].page.body().2 as f32;
        if name == "cols2" {
            assert_eq!((c.count, c.gap, c.line, c.size_ratios()), (2, 2834, true, None));
        } else {
            assert_eq!((c.count, c.line, c.size_ratios()), (3, false, Some(&want[..])));
            const MM: f32 = 7200.0 / 25.4;
            let mm = |k| c.width_of(body_w, k) / MM;
            assert!((mm(0) - 70.0).abs() < 0.1 && (mm(1) - 36.0).abs() < 0.1 && (mm(2) - 36.0).abs() < 0.1, "{} {} {}", mm(0), mm(1), mm(2));
            let gap = (c.column(body_w, 1).0 - c.width_of(body_w, 0)) / MM;
            assert!((gap - 4.0).abs() < 0.1, "간격 {gap}");
        }
        let to_hwp = crate::read(&crate::write(&b)).unwrap();
        let to_hwpx = firefly_hwpx::read(&firefly_hwpx::write(&a).unwrap()).unwrap();
        assert_eq!(cols(&to_hwp), c, "{name}: HWPX → HWP");
        assert_eq!(cols(&to_hwpx), c, "{name}: HWP → HWPX");
        assert_eq!(cols(&firefly_hwpx::read(&firefly_hwpx::write(&to_hwp).unwrap()).unwrap()), c);
        assert_eq!(cols(&crate::read(&crate::write(&to_hwpx)).unwrap()), c);
    }
}

#[test]
fn text_flow_survives_both_formats() {
    use firefly_model::{Document, Picture, RelTo, TextFlow, Wrap};
    let flows = [TextFlow::BothSides, TextFlow::LeftOnly, TextFlow::RightOnly, TextFlow::Largest];
    let mut ed = firefly_model::Editor::new(Document::new());
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    png.extend_from_slice(&[0, 0, 0, 40, 0, 0, 0, 20, 8, 2, 0, 0, 0, 0, 0, 0, 0]);
    let bin = ed.doc.add_bin(std::sync::Arc::from(png.as_slice()), "png", "image/png");
    for flow in flows {
        let mut p = Picture::new(bin.clone(), 4000, 3000, (4000, 3000));
        p.place.inline = false;
        p.place.wrap = Wrap::Square;
        p.place.flow = flow;
        p.place.vert_rel = RelTo::Para;
        p.place.horz_rel = RelTo::Column;
        ed.insert_object(std::sync::Arc::new(firefly_model::Object::new_picture(p)));
        ed.insert_text("글 ");
    }
    let doc = ed.doc;
    let got = |d: &Document| -> Vec<TextFlow> {
        d.sections[0].paras.iter().flat_map(|p| p.objects()).filter_map(|o| o.picture.as_ref().map(|p| p.place.flow)).collect()
    };
    let hwp = crate::read(&crate::write(&doc)).unwrap();
    assert_eq!(got(&hwp), flows);
    let hwpx = firefly_hwpx::read(&firefly_hwpx::write(&doc).unwrap()).unwrap();
    assert_eq!(got(&hwpx), flows);
    assert_eq!(got(&crate::read(&crate::write(&hwpx)).unwrap()), flows);
    assert_eq!(got(&firefly_hwpx::read(&firefly_hwpx::write(&hwp).unwrap()).unwrap()), flows);
    for name in ["wrap.hwp", "wrap.hwpx"] {
        let Some(bytes) = fixture(name) else { continue };
        let d = if name.ends_with('x') { firefly_hwpx::read(&bytes).unwrap() } else { crate::read(&bytes).unwrap() };
        assert_eq!(got(&d), [TextFlow::BothSides; 3], "{name}");
    }
}
#[test]
fn hyperlinks_survive_conversion_both_ways() {
    let (Some(hwp), Some(hwpx)) = (fixture("link.hwp"), fixture("link.hwpx")) else { return };
    let a = crate::read(&hwp).unwrap();
    let b = firefly_hwpx::read(&hwpx).unwrap();
    let la = link_list(&a);
    assert_eq!(la.len(), 3, "{la:?}");
    assert_eq!(la, link_list(&b), "두 형식의 링크가 같아야 한다");
    assert_eq!(la[0].1, r"https\://example.com/gyeol;1;0;0;");
    assert_eq!(la[0].2, "예시 누리집");
    assert_eq!(la[1].1, r"mailto\:tester@example.com;2;0;0;");
    assert_eq!(la[2].1, r"https\://example.org/page\?id=7;1;0;0;");
    let to_hwp = crate::read(&crate::write(&b)).unwrap();
    assert_eq!(link_list(&to_hwp), la);
    let to_hwpx = firefly_hwpx::read(&firefly_hwpx::write(&a).unwrap()).unwrap();
    assert_eq!(link_list(&to_hwpx), la);
    assert_eq!(link_list(&firefly_hwpx::read(&firefly_hwpx::write(&to_hwp).unwrap()).unwrap()), la);
    assert_eq!(link_list(&crate::read(&crate::write(&to_hwpx)).unwrap()), la);
    let streams = |bytes: &[u8]| -> Vec<u8> {
        let s = cfb::read(bytes).unwrap();
        let sec = s.iter().find(|s| s.path == "BodyText/Section0").unwrap();
        inflate(&sec.data).unwrap()
    };
    let (orig, ours) = (streams(&hwp), streams(&crate::write(&b)));
    let hlk_headers = |data: &[u8]| -> Vec<Vec<u8>> {
        record::parse(data).unwrap().iter().filter(|r| r.tag == record::CTRL_HEADER && data[r.body.clone()].starts_with(b"klh%")).map(|r| data[r.body.clone()].to_vec()).collect()
    };
    assert_eq!(hlk_headers(&ours), hlk_headers(&orig));
}

#[allow(clippy::type_complexity)]
fn field_list(doc: &firefly_model::Document) -> (Vec<(String, u32, String, String, u32, u8, String)>, Vec<(String, usize)>) {
    use firefly_model::ObjectKind;
    let (mut fields, mut marks) = (Vec::new(), Vec::new());
    for p in doc.sections.iter().flat_map(|s| &s.paras) {
        let objs: Vec<_> = p.objects_with_offsets().collect();
        let plain = |a: usize, b: usize| p.text()[a..b].replace(firefly_model::OBJECT_CHAR, "");
        for (k, &(at, o)) in objs.iter().enumerate() {
            match (o.kind, o.field.as_deref()) {
                (ObjectKind::Field { end: false, id }, Some(f)) => {
                    let end = objs[k + 1..].iter().find(|(_, e)| e.kind == ObjectKind::Field { end: true, id }).map(|(i, _)| *i);
                    let text = end.map_or("?".to_string(), |e| plain(at, e));
                    let ctrl = String::from_utf8_lossy(&f.ctrl).into_owned();
                    fields.push((ctrl, id, f.name.clone(), f.command.clone(), f.props, f.extra, text));
                }
                (ObjectKind::Bookmark, Some(f)) => marks.push((f.name.clone(), plain(0, at).chars().count())),
                _ => {}
            }
        }
    }
    (fields, marks)
}

fn field_codes(sec: &[u8]) -> Vec<Vec<u16>> {
    let mut out = Vec::new();
    for r in record::parse(sec).unwrap().iter().filter(|r| r.tag == record::PARA_TEXT) {
        let u: Vec<u16> = sec[r.body.clone()].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let mut i = 0;
        while i < u.len() {
            if u[i] >= 32 || matches!(u[i], 0 | 10 | 13 | 24..=31) {
                i += 1;
                continue;
            }
            if matches!(u[i], 3 | 4 | 22) {
                out.push(u[i..(i + 8).min(u.len())].to_vec());
            }
            i += 8;
        }
    }
    out
}

#[test]
fn fields_and_bookmarks_survive_conversion_both_ways() {
    let (Some(hwp), Some(hwpx)) = (fixture("field.hwp"), fixture("field.hwpx")) else { return };
    let a = crate::read(&hwp).unwrap();
    let b = firefly_hwpx::read(&hwpx).unwrap();
    let (fa, ma) = field_list(&a);
    let (fb, mb) = field_list(&b);
    let kinds: Vec<&str> = fa.iter().map(|f| f.0.as_str()).collect();
    assert_eq!(kinds, ["%dte", "%clk", "%pat", "%xrf"], "{fa:?}");
    assert_eq!(ma, vec![("bm1".to_string(), "Bookmark here: ".chars().count())]);
    assert_eq!(mb, ma);
    let strip = |v: &[(String, u32, String, String, u32, u8, String)]| -> Vec<_> {
        v.iter().map(|f| (f.0.clone(), f.1, f.2.clone(), f.3.clone(), f.4, f.5)).collect()
    };
    assert_eq!(strip(&fa), strip(&fb), "두 형식의 필드가 같아야 한다");
    assert_eq!((fa[1].2.as_str(), fa[1].4, fa[1].5, fa[1].6.as_str()), ("fld1", 1, 9, "type here"));
    let sec = |bytes: &[u8]| -> Vec<u8> {
        let s = cfb::read(bytes).unwrap();
        inflate(&s.iter().find(|s| s.path == "BodyText/Section0").unwrap().data).unwrap()
    };
    let ours = crate::write(&b);
    let (orig, mine) = (sec(&hwp), sec(&ours));
    let ctrl_recs = |data: &[u8]| -> Vec<Vec<u8>> {
        let recs = record::parse(data).unwrap();
        let mut v = Vec::new();
        for (i, r) in recs.iter().enumerate() {
            let body = &data[r.body.clone()];
            let field = r.tag == record::CTRL_HEADER && (body.get(3) == Some(&b'%') || body.starts_with(b"mkob"));
            if field {
                v.push(body.to_vec());
                if let Some(d) = recs.get(i + 1).filter(|d| d.tag == record::CTRL_DATA && d.level == r.level + 1) {
                    v.push(data[d.body.clone()].to_vec());
                }
            }
        }
        v
    };
    assert_eq!(ctrl_recs(&mine), ctrl_recs(&orig));
    assert_eq!(field_codes(&mine), field_codes(&orig));
    let back = crate::read(&ours).unwrap();
    assert_eq!(strip(&field_list(&back).0), strip(&fa));
    assert_eq!(field_list(&back).1, ma);
    let x = firefly_hwpx::write(&a).unwrap();
    let to_hwpx = firefly_hwpx::read(&x).unwrap();
    assert_eq!(strip(&field_list(&to_hwpx).0), strip(&fa));
    assert_eq!(field_list(&to_hwpx).1, ma);
    let param = |doc: &firefly_model::Document, ctrl: &[u8; 4], name: &str| -> Option<String> {
        doc.sections.iter().flat_map(|s| &s.paras).flat_map(|p| p.objects()).filter_map(|o| o.field.as_deref()).find(|f| &f.ctrl == ctrl)?.params.iter().find(|p| p.name == name).map(|p| p.value.clone())
    };
    for (ctrl, name) in [(b"%clk", "Direction"), (b"%clk", "HelpState"), (b"%pat", "Format"), (b"%dte", "DateNation"), (b"%dte", "DateFormat")] {
        assert_eq!(param(&to_hwpx, ctrl, name), param(&b, ctrl, name), "{name}");
        assert!(param(&b, ctrl, name).is_some());
    }
    assert_eq!(strip(&field_list(&crate::read(&crate::write(&to_hwpx)).unwrap()).0), strip(&fa));
    assert_eq!(field_codes(&sec(&crate::write(&to_hwpx))), field_codes(&orig));
}
#[test]
fn drawing_shadows_use_hangul_spelling_in_hwpx() {
    let (Some(hx), Some(hh)) = (fixture("probe_h2x.hwpx"), fixture("probe_x2h.hwp")) else { return };
    let shadows = |doc: &firefly_model::Document| -> Vec<(f32, f32)> {
        doc.sections.iter().flat_map(|s| &s.paras).flat_map(|p| p.objects()).filter_map(|o| o.drawing.as_ref()?.shadow).map(|s| (s.dx, s.dy)).collect()
    };
    let a = firefly_hwpx::read(&hx).unwrap();
    assert_eq!(shadows(&a), vec![(283.0, 283.0)]);
    assert!(shadows(&crate::read(&hh).unwrap()).is_empty());
    let b = crate::read(&crate::write(&a)).unwrap();
    assert_eq!(shadows(&b), shadows(&a));
    let x = firefly_hwpx::write(&b).unwrap();
    let sec = firefly_hwpx::part_text(&x, "Contents/section0.xml").unwrap();
    assert!(sec.contains(r##"<hp:shadow type="PARELLEL_RIGHTBOTTOM" color="#808080" offsetX="283" offsetY="283""##), "그림자 요소");
    assert_eq!(shadows(&firefly_hwpx::read(&x).unwrap()), shadows(&a));
}
#[test]
fn footnotes_written_to_hwpx_match_hangul() {
    let (Some(hwp), Some(hwpx)) = (fixture("fn.hwp"), fixture("fn.hwpx")) else { return };
    let notes = |doc: &firefly_model::Document| -> Vec<(bool, String)> {
        doc.sections.iter().flat_map(|s| &s.paras).flat_map(|p| p.objects()).filter_map(|o| match o.kind {
            firefly_model::ObjectKind::Note { endnote, story } => {
                Some((endnote, doc.story(story).paras.iter().map(|p| p.text().replace(firefly_model::OBJECT_CHAR, "")).collect::<String>()))
            }
            _ => None,
        }).collect()
    };
    let a = crate::read(&hwp).unwrap();
    let want = vec![(false, " note body A".to_string()), (false, " note body B".to_string()), (true, " endnote body C".to_string())];
    assert_eq!(notes(&a), want);
    assert_eq!(notes(&firefly_hwpx::read(&hwpx).unwrap()), want);
    let elems = |sec: &str| -> Vec<String> {
        let mut out = Vec::new();
        for tag in ["footNote", "endNote"] {
            let mut rest = sec;
            while let Some(i) = rest.find(&format!("<hp:ctrl><hp:{tag} ")) {
                let end = rest[i..].find(&format!("</hp:{tag}></hp:ctrl>")).unwrap() + i;
                let mut e = rest[i..end].to_string();
                if let Some(j) = e.find("instId=\"") {
                    let k = e[j + 8..].find('"').unwrap() + j + 8;
                    e.replace_range(j..k, "instId=\"N");
                }
                while let Some(j) = e.find("<hp:linesegarray>") {
                    let k = e[j..].find("</hp:linesegarray>").unwrap() + j + "</hp:linesegarray>".len();
                    e.replace_range(j..k, "");
                }
                out.push(e);
                rest = &rest[end..];
            }
        }
        out
    };
    let theirs = elems(&firefly_hwpx::part_text(&hwpx, "Contents/section0.xml").unwrap());
    let ours = elems(&firefly_hwpx::part_text(&firefly_hwpx::write(&a).unwrap(), "Contents/section0.xml").unwrap());
    assert_eq!(theirs.len(), 3);
    assert_eq!(ours, theirs);
}
#[test]
fn section_view_and_outline_id_survive_conversion() {
    let Some(hwp) = fixture("cols2.hwp") else { return };
    let mut doc = crate::read(&hwp).unwrap();
    doc.sections[0].view.hide_empty_line = true;
    doc.sections[0].view.hide_first_page_num = true;
    doc.numberings.clear();
    doc.outline = 0;
    let x = firefly_hwpx::write(&doc).unwrap();
    let sec = firefly_hwpx::part_text(&x, "Contents/section0.xml").unwrap();
    assert!(sec.contains(r#"hideFirstPageNum="1" hideFirstEmptyLine="1""#), "HWPX 감추기");
    assert!(sec.contains(r#"outlineShapeIDRef="0""#), "개요 번호 0");
    let a = firefly_hwpx::read(&x).unwrap();
    assert_eq!(a.sections[0].view, doc.sections[0].view);
    assert_eq!(a.outline, 0);
    let b = crate::read(&crate::write(&a)).unwrap();
    assert_eq!(b.sections[0].view, doc.sections[0].view);
    assert_eq!(b.outline, 0);
    let same = crate::read(&crate::write(&crate::read(&hwp).unwrap())).unwrap();
    assert_eq!(same.sections[0].view, crate::read(&hwp).unwrap().sections[0].view);
}
#[test]
fn object_placements_survive_conversion_both_ways() {
    fn places(doc: &firefly_model::Document) -> Vec<firefly_model::Placement> {
        let mut out = Vec::new();
        let mut visit = |o: &firefly_model::Object| {
            let p = o.table.as_ref().map(|t| t.place).or(o.picture.as_ref().map(|p| p.place)).or(o.equation.as_ref().map(|e| e.place)).or(o.drawing.as_ref().map(|d| d.place));
            out.extend(p);
        };
        for p in doc.sections.iter().flat_map(|s| &s.paras) {
            p.objects().iter().for_each(|o| visit(o));
        }
        for s in &doc.stories {
            s.paras.iter().flat_map(|p| p.objects()).for_each(|o| visit(o));
        }
        out
    }
    let mut seen = 0;
    for name in ["wrap", "shapes", "eq", "eq2", "cols2", "probe_x2h", "field", "fn"] {
        let Some(hwp) = fixture(&format!("{name}.hwp")) else { continue };
        let a = crate::read(&hwp).unwrap();
        let want = places(&a);
        seen += want.iter().filter(|p| p.z_order != 0 || p.allow_overlap || !p.flow_with_text).count();
        let x = firefly_hwpx::read(&firefly_hwpx::write(&a).unwrap()).unwrap();
        assert_eq!(places(&x), want, "{name} HWP→HWPX");
        assert_eq!(places(&crate::read(&crate::write(&x)).unwrap()), want, "{name} HWP→HWPX→HWP");
        if let Some(hx) = fixture(&format!("{name}.hwpx")) {
            let b = firefly_hwpx::read(&hx).unwrap();
            assert_eq!(places(&crate::read(&crate::write(&b)).unwrap()), places(&b), "{name} HWPX→HWP");
        }
    }
    if fixture("wrap.hwp").is_some() {
        assert!(seen > 0, "기본값이 아닌 자리 값이 하나도 없으면 시험이 무의미");
    }
}
#[test]
fn an_unpaired_link_is_dropped_when_converting() {
    use firefly_model::{Editor, Field, LINK_WEB, Object, ObjectKind, Pos, Selection};
    let mut ed = Editor::new(firefly_model::Document::new());
    ed.set_selection(Selection::caret(Pos::new(0, 0, 0)));
    ed.insert_text("앞 ");
    ed.insert_object(Object::new_field_start(7, Field::hyperlink("https://example.com/", LINK_WEB)).into());
    ed.insert_text("링크");
    ed.insert_object(Object::new(ObjectKind::Field { end: true, id: 7 }).into());
    ed.insert_text(" 뒤 ");
    ed.insert_object(Object::new_field_start(8, Field::hyperlink("https://example.net/", LINK_WEB)).into());
    ed.insert_text("끝 없음");
    let hwp = crate::read(&crate::write(&ed.doc)).unwrap();
    let hwpx = firefly_hwpx::read(&firefly_hwpx::write(&ed.doc).unwrap()).unwrap();
    for doc in [&hwp, &hwpx] {
        let l = link_list(doc);
        assert_eq!(l, vec![(7, r"https\://example.com/;1;0;0;".to_string(), "링크".to_string())]);
        assert_eq!(doc.sections[0].paras[0].text().replace(firefly_model::OBJECT_CHAR, ""), "앞 링크 뒤 끝 없음");
    }
    let dir = std::env::temp_dir().join(format!("firefly_link_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    firefly_hwpx::write_file(&dir.join("a.hwpx"), &ed.doc).unwrap();
    crate::write_file(&dir.join("a.hwp"), &ed.doc).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}
fn equation_list(doc: &firefly_model::Document) -> Vec<(String, i32, i32, i32, i32)> {
    doc.sections
        .iter()
        .flat_map(|s| &s.paras)
        .flat_map(|p| p.objects())
        .filter_map(|o| o.equation.as_deref())
        .map(|e| (e.script.clone(), e.width, e.height, e.baseline, e.font_size))
        .collect()
}

#[test]
fn equations_survive_conversion_both_ways() {
    let (Some(hwp), Some(hwpx)) = (fixture("eq.hwp"), fixture("eq.hwpx")) else { return };
    let a = crate::read(&hwp).unwrap();
    let b = firefly_hwpx::read(&hwpx).unwrap();
    let ea = equation_list(&a);
    assert_eq!(ea.len(), 25, "{ea:?}");
    assert_eq!(ea, equation_list(&b), "두 형식의 수식이 같아야 한다");
    let to_hwp = crate::read(&crate::write(&b)).unwrap();
    assert_eq!(equation_list(&to_hwp), ea);
    let to_hwpx = firefly_hwpx::read(&firefly_hwpx::write(&a).unwrap()).unwrap();
    assert_eq!(equation_list(&to_hwpx), ea);
    assert_eq!(equation_list(&firefly_hwpx::read(&firefly_hwpx::write(&to_hwp).unwrap()).unwrap()), ea);
    assert_eq!(equation_list(&crate::read(&crate::write(&to_hwpx)).unwrap()), ea);
    let streams = |bytes: &[u8]| -> Vec<u8> {
        let s = cfb::read(bytes).unwrap();
        let sec = s.iter().find(|s| s.path == "BodyText/Section0").unwrap();
        inflate(&sec.data).unwrap()
    };
    let eqedit = |data: &[u8]| -> Vec<Vec<u8>> {
        record::parse(data).unwrap().iter().filter(|r| r.tag == crate::reader::EQEDIT).map(|r| data[r.body.clone()].to_vec()).collect()
    };
    let (orig, ours) = (streams(&hwp), streams(&crate::write(&b)));
    assert_eq!(eqedit(&ours), eqedit(&orig));
    let heads = |data: &[u8]| -> Vec<Vec<u8>> {
        record::parse(data)
            .unwrap()
            .iter()
            .filter(|r| r.tag == record::CTRL_HEADER && data[r.body.clone()].starts_with(b"deqe"))
            .map(|r| {
                let mut v = data[r.body.clone()].to_vec();
                v[24..28].fill(0);
                v[36..40].fill(0);
                v
            })
            .collect()
    };
    assert_eq!(heads(&ours), heads(&orig));
}

#[test]
fn edited_equation_is_written_in_both_formats() {
    let Some(hwpx) = fixture("eq.hwpx") else { return };
    for hwp_first in [false, true] {
        let mut doc = if hwp_first { crate::read(&fixture("eq.hwp").unwrap()).unwrap() } else { firefly_hwpx::read(&hwpx).unwrap() };
        let (pi, oi) = doc.sections[0]
            .paras
            .iter()
            .enumerate()
            .find_map(|(i, p)| p.objects().iter().position(|o| o.equation.is_some()).map(|j| (i, j)))
            .unwrap();
        let old = doc.sections[0].paras[pi].objects()[oi].clone();
        let mut eq = (*old.equation.clone().unwrap()).clone();
        eq.script = "x over {y+1}".into();
        eq.width = 1700;
        let new = std::sync::Arc::new(old.with_equation(eq.clone()));
        doc.sections[0].paras[pi].replace_object(oi, new);
        let back_hwp = crate::read(&crate::write(&doc)).unwrap();
        let back_hwpx = firefly_hwpx::read(&firefly_hwpx::write(&doc).unwrap()).unwrap();
        for back in [&back_hwp, &back_hwpx] {
            let l = equation_list(back);
            assert_eq!(l.len(), 25);
            assert_eq!(l[0], (eq.script.clone(), 1700, eq.height, eq.baseline, eq.font_size));
            assert_eq!(l[1..], equation_list(&doc)[1..]);
        }
    }
}
#[test]
fn deleting_a_section_break_saves_in_both_formats() {
    use firefly_model::{Editor, PageDef, Paragraph, Pos, Section, Selection};
    let mut doc = firefly_model::Document::new();
    let p = |s: &str| Paragraph::from_text(s, 0, 0, 0);
    doc.sections = (0..3).map(|k| Section::new(PageDef::a4(), vec![p(&format!("구역{k} 첫")), p(&format!("구역{k} 끝"))])).collect();
    let texts = |d: &firefly_model::Document| -> Vec<Vec<String>> {
        d.sections.iter().map(|s| s.paras.iter().map(|p| p.text().to_string()).collect()).collect()
    };
    for hwp in [false, true] {
        let bytes = if hwp { crate::write(&doc) } else { firefly_hwpx::write(&doc).unwrap() };
        let read = |b: &[u8]| if hwp { crate::read(b).unwrap() } else { firefly_hwpx::read(b).unwrap() };
        let mut ed = Editor::new(read(&bytes));
        assert_eq!(ed.doc.sections.len(), 3);
        ed.set_selection(Selection { anchor: Pos::new(1, 1, "구역1".len()), focus: Pos::new(2, 0, "구역2 첫".len()) });
        ed.delete_selection();
        let want = vec![vec!["구역0 첫", "구역0 끝"], vec!["구역1 첫", "구역1", "구역2 끝"]];
        assert_eq!(texts(&ed.doc), want);
        let saved = if hwp { crate::write(&ed.doc) } else { firefly_hwpx::write(&ed.doc).unwrap() };
        let back = read(&saved);
        assert_eq!(texts(&back), want, "hwp={hwp}");
        if hwp {
            let streams = cfb::read(&saved).unwrap();
            let head = FileHeader::parse(&streams.iter().find(|s| s.path == "FileHeader").unwrap().data).unwrap();
            let info = &streams.iter().find(|s| s.path == "DocInfo").unwrap().data;
            let s = if head.compressed() { inflate(info).unwrap() } else { info.clone() };
            assert_eq!(u16::from_le_bytes([s[4], s[5]]), 2);
            assert_eq!(streams.iter().filter(|s| s.path.starts_with("BodyText/")).count(), 2);
        } else {
            let text = String::from_utf8_lossy(&saved).to_string();
            assert!(!text.contains("Contents/section2.xml"), "지운 구역 파일이 남음");
        }
        let other = if hwp { firefly_hwpx::read(&firefly_hwpx::write(&ed.doc).unwrap()).unwrap() } else { crate::read(&crate::write(&ed.doc)).unwrap() };
        assert_eq!(texts(&other), want);
    }
}

#[test]
fn picture_look_survives_both_formats() {
    use firefly_model::{Editor, Object, PicEffect, PicLook, Picture};
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    png.extend_from_slice(&[0, 0, 0, 40, 0, 0, 0, 20, 8, 2, 0, 0, 0, 0, 0, 0, 0]);
    let mut ed = Editor::new(firefly_model::Document::new());
    ed.insert_text("그림: ");
    let bin = ed.doc.add_bin(std::sync::Arc::from(png.as_slice()), "png", "image/png");
    let mut pic = Picture::new(bin, 4000, 2000, (400, 200));
    pic.place.inline = true;
    let obj = Object::new(firefly_model::ObjectKind::Picture).with_picture(pic.clone());
    ed.insert_object(std::sync::Arc::new(obj));
    let look = PicLook { rotation: 90, flip_h: true, flip_v: false, bright: 20, contrast: -10, effect: PicEffect::Gray };
    let find = |d: &firefly_model::Document| {
        d.sections[0].paras[0].objects().iter().find_map(|o| o.picture.as_deref().cloned()).expect("그림")
    };
    for hwp in [false, true] {
        let write = |d: &firefly_model::Document| if hwp { crate::write(d) } else { firefly_hwpx::write(d).unwrap() };
        let read = |b: &[u8]| if hwp { crate::read(b).unwrap() } else { firefly_hwpx::read(b).unwrap() };
        let mut e2 = Editor::new(ed.doc.clone());
        let at = e2.find_objects(|k| matches!(k, firefly_model::ObjectKind::Picture))[0];
        let mut np = find(&e2.doc);
        np.look = look;
        let o = e2.para_at(at).object_at(at.offset).unwrap().with_picture(np);
        e2.replace_object(at, std::sync::Arc::new(o));
        let back = read(&write(&e2.doc));
        assert_eq!(find(&back).look, look, "새로 쓴 그림 hwp={hwp}");
        let mut e3 = Editor::new(read(&write(&ed.doc)));
        let at = e3.find_objects(|k| matches!(k, firefly_model::ObjectKind::Picture))[0];
        let mut np = find(&e3.doc);
        assert!(np.look.is_plain());
        np.look = look;
        let o = e3.para_at(at).object_at(at.offset).unwrap().with_picture(np);
        e3.replace_object(at, std::sync::Arc::new(o));
        let back = read(&write(&e3.doc));
        assert_eq!(find(&back).look, look, "고쳐 쓴 그림 hwp={hwp}");
    }
}

#[test]
fn new_tab_and_numbering_definitions_survive_source_preserving_saves() {
    use firefly_model::{HeadingKind, LineShape, NumFormat, TabDef, TabKind, TabStop};
    let mut cases: Vec<(&str, firefly_model::Document)> = Vec::new();
    if let Some(b) = sample("welcome.hwp") {
        cases.push(("welcome.hwp", crate::read(&b).unwrap()));
    }
    if let Some(b) = fixture("link.hwpx") {
        cases.push(("link.hwpx", firefly_hwpx::read(&b).unwrap()));
    }
    if cases.is_empty() {
        return;
    }
    for (name, mut doc) in cases {
        let tab = TabDef { auto_right: false, stops: vec![TabStop { pos: 11111, kind: TabKind::Right, leader: Some(LineShape::Dot) }] };
        doc.tab_defs.push(tab.clone());
        let tab_id = (doc.tab_defs.len() - 1) as u16;
        let mut def = doc.numberings.first().cloned().unwrap_or_else(firefly_model::Numbering::outline);
        def.levels[0].format = NumFormat::CircledDigit;
        def.levels[0].text = "^1)".into();
        doc.numberings.push(def.clone());
        let num_id = doc.numberings.len() as u16;
        let mut ps = doc.para_shape(doc.sections[0].paras[0].para_shape).clone();
        ps.tab_def = tab_id;
        ps.heading = firefly_model::Heading { kind: HeadingKind::Number, id: num_id, level: 0 };
        let ps_id = doc.intern_para_shape(ps);
        let mut p = doc.sections[0].paras[0].clone();
        p.para_shape = ps_id;
        doc.sections[0].paras[0] = p;
        let back = if name.ends_with(".hwp") {
            crate::read(&crate::write(&doc)).unwrap()
        } else {
            firefly_hwpx::read(&firefly_hwpx::write(&doc).unwrap()).unwrap()
        };
        let bps = back.para_shape(back.sections[0].paras[0].para_shape);
        assert_eq!(back.tab_defs.get(bps.tab_def as usize), Some(&tab), "{name} 탭");
        assert_eq!(bps.heading.kind, HeadingKind::Number, "{name}");
        let got = &back.numberings[bps.heading.id as usize - 1].levels[0];
        assert_eq!((got.format, got.text.as_str()), (NumFormat::CircledDigit, "^1)"), "{name} 번호");
        assert_eq!(back.sections[0].paras.len(), doc.sections[0].paras.len());
    }
}

#[test]
fn hangul_captions_are_read_and_kept() {
    use firefly_model::CaptionSide;
    let dir = PathBuf::from(r"C:\Program Files (x86)\Hnc\Office 2020\HOffice110\Bin\Hwp\DAISY");
    for (name, side) in [("DaisyStyle1.hwp", CaptionSide::Bottom), ("DaisyStyle2.hwp", CaptionSide::Top)] {
        let Ok(bytes) = std::fs::read(dir.join(name)) else { continue };
        let doc = crate::read(&bytes).unwrap();
        let caps: Vec<_> = doc
            .sections
            .iter()
            .flat_map(|s| &s.paras)
            .flat_map(|p| p.objects())
            .chain(doc.stories.iter().flat_map(|s| &s.paras).flat_map(|p| p.objects()))
            .filter_map(|o| o.caption.as_deref().copied())
            .collect();
        assert_eq!(caps.len(), 1, "{name}");
        let c = caps[0];
        assert_eq!(c.side, side, "{name}");
        assert!(c.gap > 0 && c.last_width > 0, "{name} {c:?}");
        let text: String = doc.story(c.story).paras.iter().map(|p| p.text()).collect();
        assert!(!text.trim().is_empty(), "{name} 캡션 글");
        let again = crate::read(&crate::write(&doc)).unwrap();
        let c2 = again.sections.iter().flat_map(|s| &s.paras).flat_map(|p| p.objects()).chain(again.stories.iter().flat_map(|s| &s.paras).flat_map(|p| p.objects())).find_map(|o| o.caption.as_deref().copied()).unwrap();
        assert_eq!((c2.side, c2.gap, c2.width, c2.last_width), (c.side, c.gap, c.width, c.last_width), "{name}");
        let x = firefly_hwpx::read(&firefly_hwpx::write(&doc).unwrap()).unwrap();
        let back = crate::read(&crate::write(&x)).unwrap();
        for d in [&x, &back] {
            let c3 = d.sections.iter().flat_map(|s| &s.paras).flat_map(|p| p.objects()).chain(d.stories.iter().flat_map(|s| &s.paras).flat_map(|p| p.objects())).find_map(|o| o.caption.as_deref().copied()).unwrap_or_else(|| panic!("{name} 변환 뒤 캡션"));
            assert_eq!((c3.side, c3.gap, c3.width, c3.last_width), (c.side, c.gap, c.width, c.last_width), "{name}");
            let t3: String = d.story(c3.story).paras.iter().map(|p| p.text()).collect();
            assert_eq!(t3, text, "{name}");
        }
    }
}

fn object_counts(doc: &firefly_model::Document) -> [usize; 6] {
    use firefly_model::ObjectKind;
    let mut n = [0; 6];
    for o in doc.sections.iter().flat_map(|s| &s.paras).flat_map(|p| p.objects()) {
        let k = match o.kind {
            ObjectKind::Table if o.table.is_some() => 0,
            ObjectKind::Picture if o.picture.is_some() => 1,
            ObjectKind::Drawing if o.drawing.is_some() => 2,
            ObjectKind::Equation if o.equation.is_some() => 3,
            ObjectKind::Note { .. } => 4,
            ObjectKind::Field { end: false, .. } if o.field.is_some() => 5,
            _ => continue,
        };
        n[k] += 1;
    }
    n
}

#[test]
fn pasted_objects_survive_saving_in_both_formats() {
    use firefly_model::{Editor, Selection};
    let mut docs: Vec<(String, firefly_model::Document)> = Vec::new();
    for name in ["shapes.hwp", "shapes.hwpx", "wrap.hwp", "wrap.hwpx", "link.hwpx", "link.hwp", "cols3.hwp"] {
        if let Some(b) = fixture(name) {
            let doc = if name.ends_with(".hwp") { crate::read(&b).unwrap() } else { firefly_hwpx::read(&b).unwrap() };
            docs.push((name.into(), doc));
        }
    }
    if let Some(b) = sample("welcome.hwp") {
        docs.push(("welcome.hwp".into(), crate::read(&b).unwrap()));
    }
    let daisy = PathBuf::from(r"C:\Program Files (x86)\Hnc\Office 2020\HOffice110\Bin\Hwp\DAISY\DaisyStyle1.hwp");
    if let Ok(b) = std::fs::read(daisy) {
        docs.push(("DaisyStyle1.hwp".into(), crate::read(&b).unwrap()));
    }
    let mut total = [0; 6];
    let have_fixtures = fixture("shapes.hwp").is_some();
    for (name, doc) in docs {
        let before = object_counts(&doc);
        for (t, b) in total.iter_mut().zip(before) {
            *t += b;
        }
        let mut ed = Editor::new(doc);
        ed.select_all();
        let clip = ed.copy_rich().unwrap();
        let end = ed.selection().ordered().1;
        ed.set_selection(Selection::caret(end));
        ed.paste_rich(&clip);
        let after = object_counts(&ed.doc);
        assert_eq!(after, before.map(|n| n * 2), "{name}");
        let want = texts(&ed.doc);
        let hwp = crate::read(&crate::write(&ed.doc)).unwrap();
        assert_eq!(object_counts(&hwp), after, "{name} → HWP");
        assert_eq!(texts(&hwp), want, "{name} → HWP 글");
        let hwpx = firefly_hwpx::read(&firefly_hwpx::write(&ed.doc).unwrap()).unwrap();
        assert_eq!(object_counts(&hwpx), after, "{name} → HWPX");
        assert_eq!(texts(&hwpx), want, "{name} → HWPX 글");
    }
    if have_fixtures {
        assert!(total[1] > 0 && total[2] > 0 && total[5] > 0, "그림·도형·링크가 든 자료로 시험해야 한다: {total:?}");
    }
}
#[test]
#[ignore]
fn bin_data_probe() {
    let (Ok(a), Ok(b)) = (std::env::var("FIREFLY_ONE"), std::env::var("FIREFLY_TWO")) else { return };
    let x = crate::read(&std::fs::read(a).unwrap()).unwrap();
    let y = firefly_hwpx::read(&std::fs::read(b).unwrap()).unwrap();
    for (tag, d) in [("hwp", &x), ("hwpx", &y)] {
        for it in &d.bin_data {
            let head: Vec<String> = it.data.iter().take(12).map(|b| format!("{b:02x}")).collect();
            println!("{tag} {} {} {} {} [{}]", it.id, it.path, it.media_type, it.data.len(), head.join(" "));
        }
    }
    for it in &x.bin_data {
        if let Some(o) = y.bin_data.iter().find(|o| o.data.len() == it.data.len()) {
            let diff: Vec<usize> = it.data.iter().zip(o.data.iter()).enumerate().filter(|(_, (a, b))| a != b).map(|(i, _)| i).collect();
            println!("same length {} ~ {}: equal = {} diffs {} first {:?}", it.path, o.path, o.data == it.data, diff.len(), &diff[..diff.len().min(12)]);
        }
    }
}

#[test]
fn ole_objects_survive_conversion_both_ways() {
    use firefly_model::{Editor, Object, ObjectKind, Ole, OleBorder, Placement, RelTo, ShapeHead, Wrap};
    use std::sync::Arc;
    let mut doc = firefly_model::Document::new();
    let data: Arc<[u8]> = Arc::from([&8u32.to_le_bytes()[..], &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]].concat());
    let bin = doc.add_bin(data.clone(), "ole", "application/ole");
    let mut head = ShapeHead::new(14250, 14250);
    head.offset = (-672, 496);
    head.cur = (14842, 4688);
    head.center = (7421, 2344);
    head.matrices = vec![[1.0, 0.0, -672.0, 0.0, 1.0, 496.0], [1.041544, 0.0, 672.0, 0.0, 0.329045, -495.813232], [1.0, 0.0, 0.0, 0.0, 1.0, 0.0]];
    let ole = Ole {
        bin,
        width: 14842,
        height: 4689,
        head,
        extent: (14842, 4689),
        aspect: 1,
        kind: 1,
        moniker: false,
        baseline: 0,
        border: OleBorder { color: firefly_model::Color::BLACK, width: 0, shape: None, rest: 0 },
        inst: 512_324_491,
        out_margin: Default::default(),
        place: Placement {
            inline: false,
            wrap: Wrap::InFront,
            vert_rel: RelTo::Para,
            horz_rel: RelTo::Column,
            vert_offset: 112,
            horz_offset: 498,
            flow_with_text: true,
            z_order: 6,
            ..Default::default()
        },
    };
    let mut ed = Editor::new(doc);
    ed.insert_text("앞");
    ed.insert_object(Arc::new(Object { ole: Some(Box::new(ole.clone())), ..Object::new(ObjectKind::Drawing) }));
    ed.insert_text("뒤");
    let doc = ed.doc;
    let find = |d: &firefly_model::Document| -> (Ole, Arc<[u8]>) {
        let o = d.sections[0].paras.iter().flat_map(|p| p.objects()).find_map(|o| o.ole.as_deref().cloned()).expect("OLE");
        let b = d.bin(&o.bin).expect("OLE 자료");
        assert_eq!(b.media_type, "application/ole");
        (o, b.data.clone())
    };
    let same = |got: (Ole, Arc<[u8]>), what: &str| {
        assert_eq!(got.1, data, "{what}: 자료");
        assert_eq!(Ole { bin: ole.bin.clone(), ..got.0 }, ole, "{what}");
    };
    let x = firefly_hwpx::write(&doc).unwrap();
    let xml = firefly_hwpx::part_text(&x, "Contents/section0.xml").unwrap();
    assert!(xml.contains(r#"instid="512324491" objectType="EMBEDDED""#), "{xml}");
    assert!(xml.contains(r#"hasMoniker="0" drawAspect="CONTENT" eqBaseLine="0"><hp:offset x="4294966624" y="496"/>"#), "{xml}");
    assert!(xml.contains(r##"<hc:extent x="14842" y="4689"/><hp:lineShape color="#000000" width="0" style="NONE""##), "{xml}");
    assert!(firefly_hwpx::part_text(&x, "Contents/content.hpf").unwrap().contains(r#"media-type="application/ole" isEmbeded="0""#));
    let hwpx = firefly_hwpx::read(&x).unwrap();
    same(find(&hwpx), "HWPX");
    let hwp = crate::read(&crate::write(&hwpx)).unwrap();
    let (o, _) = find(&hwp);
    assert!(hwp.bin(&o.bin).unwrap().path.ends_with(".OLE"), "HWP 자료 이름");
    same(find(&hwp), "HWPX → HWP");
    let again = firefly_hwpx::read(&firefly_hwpx::write(&hwp).unwrap()).unwrap();
    same(find(&again), "HWPX → HWP → HWPX");
    assert_eq!(texts(&again), texts(&doc));
    let back = crate::read(&crate::write(&hwp)).unwrap();
    same(find(&back), "HWP → HWP");
}

#[test]
#[ignore]
fn make_empty_line_probe() {
    use firefly_layout::{FontSystem, LayoutEngine};
    use firefly_model::{Editor, LineSpacing};
    let dir = std::env::var("FIREFLY_DUMP").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
    let natural: String = (1..=32).map(|i| format!("N{i:02}\n")).collect();
    let cases = [
        ("start", "\n\nFIRST TEXT\nSECOND".to_string(), None),
        ("forced", "PAGE ONE\n\n\nPAGE TWO TEXT\nEND".to_string(), Some(1)),
        ("natural", format!("{natural}\n\nPAGE TWO TEXT\nEND"), None),
    ];
    let mut engine = LayoutEngine::new(FontSystem::new());
    for (name, text, brk) in cases {
        for on in [true, false] {
            let mut doc = firefly_model::Document::new();
            doc.para_shapes[0].line_spacing = LineSpacing::Fixed(2050);
            let mut ed = Editor::new(doc);
            ed.insert_text(&text);
            let mut doc = ed.doc;
            if let Some(i) = brk {
                doc.sections[0].paras[i].page_break = true;
            }
            doc.sections[0].view.hide_empty_line = on;
            let lay = engine.layout(&doc, None);
            let at: Vec<String> = lay.sections[0]
                .iter()
                .map(|p| p.lines.first().map_or("-".into(), |&(pg, y)| format!("{}:{}", pg + 1, y.round())))
                .collect();
            println!("{name} {on}: 쪽 {} / 문단 자리 {}", lay.pages.len(), at.join(" "));
            let file = dir.join(format!("el_{name}_{}.hwpx", if on { "on" } else { "off" }));
            std::fs::write(&file, firefly_hwpx::write(&doc).unwrap()).unwrap();
        }
    }
}
